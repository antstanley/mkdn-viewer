use anyhow::{Result, anyhow};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_av_foundation::{
    AVAsset, AVAssetImageGenerator, AVMediaTypeVideo, AVPlayer, AVPlayerActionAtItemEnd,
    AVPlayerItem, AVPlayerItemVideoOutput, AVURLAsset,
};
use objc2_core_foundation::{CFRetained, CFString, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_core_media::{CMTime, kCMTimeZero};
use objc2_core_video::{
    CVPixelBuffer, kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use smallvec::SmallVec;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    fn CACurrentMediaTime() -> f64;
}

/// Local file path or remote HTTPS URL for video playback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoSource {
    Local(PathBuf),
    Remote(String),
}

impl VideoSource {
    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::Local(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.display().to_string()),
            Self::Remote(url) => {
                let without_q = url.split(['?', '#']).next().unwrap_or(url);
                without_q
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| url.clone())
            }
        }
    }

    pub fn open_url_string(&self) -> Option<String> {
        match self {
            Self::Local(p) => url::Url::from_file_path(p).ok().map(|u| u.to_string()),
            Self::Remote(u) => Some(u.clone()),
        }
    }

    pub fn is_native_avfoundation(&self) -> bool {
        match self {
            Self::Local(p) => is_native_video_path(p),
            Self::Remote(u) => is_native_video_src(u) || !is_fallback_video_src(u),
        }
    }
}

fn extension_of_src(src: &str) -> Option<String> {
    let clean = src.split(['?', '#']).next().unwrap_or(src);
    Path::new(clean)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// Video extensions natively decoded on Apple Silicon via AVFoundation + VideoToolbox.
pub fn is_native_video_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("mp4" | "mov" | "m4v")
    )
}

/// True for native AVFoundation local files OR remote HTTPS MP4/MOV/M4V/HLS streams.
pub fn is_native_video_src(src: &str) -> bool {
    matches!(
        extension_of_src(src).as_deref(),
        Some("mp4" | "mov" | "m4v" | "m3u8")
    )
}

/// Video extensions rendered as clean fallback media cards (open in external player).
pub fn is_fallback_video_src(src: &str) -> bool {
    matches!(
        extension_of_src(src).as_deref(),
        Some("webm" | "mkv" | "avi" | "ogv" | "flv" | "wmv")
    )
}

/// True for any video file path or URL (native AVFoundation or fallback container).
pub fn is_any_video_src(src: &str) -> bool {
    is_native_video_src(src) || is_fallback_video_src(src)
}

/// Formats seconds as `m:ss` (or `h:mm:ss` when >= 1 hour).
pub fn format_timestamp(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Cached video metadata and auto-generated first-frame preview thumbnail.
#[derive(Clone)]
pub struct VideoPreview {
    pub thumbnail: Option<Arc<RenderImage>>,
    pub width: f32,
    pub height: f32,
    pub duration_secs: f64,
}

static PREVIEW_CACHE: OnceLock<Mutex<HashMap<(PathBuf, u64), Arc<VideoPreview>>>> =
    OnceLock::new();

fn preview_cache() -> &'static Mutex<HashMap<(PathBuf, u64), Arc<VideoPreview>>> {
    PREVIEW_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn file_mtime_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Bridges a static Apple CoreFoundation string key to `&NSString` via toll-free bridging.
#[inline]
unsafe fn cfstring_as_nsstring(cf: &'static CFString) -> &'static NSString {
    unsafe { &*(cf as *const CFString).cast::<NSString>() }
}

/// Converts a CoreGraphics `CGImage` into a premultiplied BGRA GPUI `RenderImage`.
fn cgimage_to_render_image(cg_img: &CGImage) -> Result<Arc<RenderImage>> {
    let w = CGImage::width(Some(cg_img));
    let h = CGImage::height(Some(cg_img));
    if w == 0 || h == 0 {
        return Err(anyhow!("empty video thumbnail frame"));
    }

    let bytes_per_row = w * 4;
    let mut pixels = vec![0u8; bytes_per_row * h];
    let color_space =
        CGColorSpace::new_device_rgb().ok_or_else(|| anyhow!("failed to create RGB color space"))?;

    // Little-endian premultiplied ARGB = [B, G, R, A] in memory, matching GPUI Metal RenderImage!
    let bitmap_info =
        CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;

    let ctx = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast::<c_void>(),
            w,
            h,
            8,
            bytes_per_row,
            Some(&color_space),
            bitmap_info,
        )
    }
    .ok_or_else(|| anyhow!("failed to allocate CGBitmapContext for video thumbnail"))?;

    let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64));
    CGContext::draw_image(Some(&ctx), rect, Some(cg_img));

    let buffer = RgbaImage::from_raw(w as u32, h as u32, pixels)
        .ok_or_else(|| anyhow!("failed to construct thumbnail image buffer"))?;
    Ok(Arc::new(RenderImage::new(SmallVec::from_const([
        Frame::new(buffer),
    ]))))
}

#[allow(deprecated)]
fn probe_asset_metadata(asset: &AVAsset) -> (f32, f32, f64) {
    let raw_dur = unsafe { asset.duration().seconds() };
    let duration_secs = if raw_dur.is_finite() && raw_dur > 0.0 {
        raw_dur
    } else {
        0.0
    };

    let mut width = 1280.0_f32;
    let mut height = 720.0_f32;

    unsafe {
        if let Some(video_type) = AVMediaTypeVideo {
            let tracks = asset.tracksWithMediaType(video_type);
            if let Some(track) = tracks.firstObject() {
                let nat = track.naturalSize();
                let xform = track.preferredTransform();
                // Apply linear part of preferredTransform so rotated portrait videos report true display aspect
                let w = (nat.width * xform.a + nat.height * xform.c).abs();
                let h = (nat.width * xform.b + nat.height * xform.d).abs();
                if w > 1.0 && h > 1.0 {
                    width = w as f32;
                    height = h as f32;
                } else if nat.width > 1.0 && nat.height > 1.0 {
                    width = nat.width as f32;
                    height = nat.height as f32;
                }
            }
        }
    }

    (width, height, duration_secs)
}

#[allow(deprecated)]
fn generate_first_frame_thumbnail(asset: &AVAsset) -> Option<Arc<RenderImage>> {
    unsafe {
        let generator = AVAssetImageGenerator::assetImageGeneratorWithAsset(asset);
        generator.setAppliesPreferredTrackTransform(true);
        generator.setMaximumSize(CGSize::new(1440.0, 960.0));
        generator.setRequestedTimeToleranceBefore(CMTime::with_seconds(0.5, 600));
        generator.setRequestedTimeToleranceAfter(CMTime::with_seconds(1.0, 600));

        // Try frame 0 first; fall back slightly forward if container starts on a dark/non-keyframe gap
        let candidates = [kCMTimeZero, CMTime::with_seconds(0.25, 600)];
        for t in candidates {
            if let Ok(cg) = generator.copyCGImageAtTime_actualTime_error(t, ptr::null_mut()) {
                if let Ok(img) = cgimage_to_render_image(&cg) {
                    return Some(img);
                }
            }
        }
    }
    None
}

/// Probes dimensions, duration, and generates (or retrieves cached) first-frame thumbnail
/// for a local AVFoundation-compatible video file.
pub fn probe_video_preview(path: &Path) -> Result<Arc<VideoPreview>> {
    let key = (path.to_path_buf(), file_mtime_secs(path));
    if let Ok(guard) = preview_cache().lock() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit.clone());
        }
    }

    if !path.exists() {
        return Err(anyhow!("video file not found: {}", path.display()));
    }

    let path_str = path.to_string_lossy();
    let ns_path = NSString::from_str(&path_str);
    let url = NSURL::fileURLWithPath(&ns_path);
    let url_asset = unsafe { AVURLAsset::URLAssetWithURL_options(&url, None) };
    let asset: &AVAsset = &url_asset;

    let (width, height, duration_secs) = probe_asset_metadata(asset);
    let thumbnail = generate_first_frame_thumbnail(asset);

    let preview = Arc::new(VideoPreview {
        thumbnail,
        width,
        height,
        duration_secs,
    });

    if let Ok(mut guard) = preview_cache().lock() {
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(key, preview.clone());
    }

    Ok(preview)
}

/// Live hardware-accelerated macOS `AVPlayer` feeding zero-copy NV12 `CVPixelBuffer`s directly
/// to GPUI's Metal `gpui::surface(...)` element.
pub struct InlineVideoPlayer {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    pub current_frame: Option<CFRetained<CVPixelBuffer>>,
    pub preview: Arc<VideoPreview>,
    pub is_playing: bool,
    pub is_muted: bool,
    pub is_looping: bool,
    pub current_time: f64,
    pub duration: f64,
    scrub_pull_retries: u8,
}

impl InlineVideoPlayer {
    pub fn open_source(
        source: &VideoSource,
        initial_muted: bool,
        initial_loop: bool,
        autoplay: bool,
    ) -> Result<Self> {
        let (url, preview) = match source {
            VideoSource::Local(path) => {
                let preview = probe_video_preview(path)?;
                let path_str = path.to_string_lossy();
                let ns_path = NSString::from_str(&path_str);
                (NSURL::fileURLWithPath(&ns_path), preview)
            }
            VideoSource::Remote(raw_url) => {
                let ns_url_str = NSString::from_str(raw_url);
                let url = NSURL::URLWithString(&ns_url_str)
                    .ok_or_else(|| anyhow!("invalid remote video URL: {raw_url}"))?;
                // Avoid blocking the UI thread with synchronous network metadata probing;
                // `poll_frame` updates duration & aspect ratio once AVPlayerItem buffers.
                let preview = Arc::new(VideoPreview {
                    thumbnail: None,
                    width: 1280.0,
                    height: 720.0,
                    duration_secs: 0.0,
                });
                (url, preview)
            }
        };

        let mtm = MainThreadMarker::new()
            .ok_or_else(|| anyhow!("AVPlayer must be initialized on the macOS main thread"))?;

        let (player, item, output) = unsafe {
            let url_asset = AVURLAsset::URLAssetWithURL_options(&url, None);
            let asset: &AVAsset = &url_asset;
            let item = AVPlayerItem::playerItemWithAsset(asset, mtm);

            // Request full-range NV12 IOSurface-backed CVPixelBuffers matching GPUI's Metal surface shader
            let pix_fmt_key = cfstring_as_nsstring(kCVPixelBufferPixelFormatTypeKey);
            let iosurface_key = cfstring_as_nsstring(kCVPixelBufferIOSurfacePropertiesKey);
            let pix_fmt_val =
                NSNumber::numberWithUnsignedInt(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
            let empty_dict: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();

            let keys = [pix_fmt_key, iosurface_key];
            let pix_obj: &AnyObject = pix_fmt_val.as_ref();
            let dict_obj: &AnyObject = empty_dict.as_ref();
            let vals = [pix_obj, dict_obj];
            let attrs = NSDictionary::from_slices(&keys, &vals);

            let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                AVPlayerItemVideoOutput::alloc(),
                Some(&attrs),
            );
            item.addOutput(&output);

            let player = AVPlayer::playerWithPlayerItem(Some(&item), mtm);
            player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause);
            player.setMuted(initial_muted);
            if autoplay {
                player.play();
            }

            (player, item, output)
        };

        let duration = preview.duration_secs;
        Ok(Self {
            player,
            item,
            output,
            current_frame: None,
            preview,
            is_playing: autoplay,
            is_muted: initial_muted,
            is_looping: initial_loop,
            current_time: 0.0,
            duration,
            scrub_pull_retries: if autoplay { 10 } else { 0 },
        })
    }

    #[cfg(test)]
    pub fn open(
        path: &Path,
        initial_muted: bool,
        initial_loop: bool,
        autoplay: bool,
    ) -> Result<Self> {
        Self::open_source(&VideoSource::Local(path.to_path_buf()), initial_muted, initial_loop, autoplay)
    }

    pub fn needs_fast_tick(&self) -> bool {
        self.is_playing || self.scrub_pull_retries > 0
    }

    pub fn toggle_play(&mut self) {
        if self.is_playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn play(&mut self) {
        unsafe {
            // If playback finished at the end, restart from 0:00
            if self.duration > 0.1 && self.current_time >= self.duration - 0.08 {
                self.player.seekToTime_toleranceBefore_toleranceAfter(
                    kCMTimeZero,
                    kCMTimeZero,
                    kCMTimeZero,
                );
                self.current_time = 0.0;
            }
            self.player.play();
        }
        self.is_playing = true;
    }

    pub fn pause(&mut self) {
        unsafe {
            self.player.pause();
        }
        self.is_playing = false;
    }

    pub fn toggle_mute(&mut self) {
        self.is_muted = !self.is_muted;
        unsafe {
            self.player.setMuted(self.is_muted);
        }
    }

    pub fn toggle_loop(&mut self) {
        self.is_looping = !self.is_looping;
    }

    pub fn seek_to(&mut self, secs: f64) {
        let clamped = if self.duration > 0.0 {
            secs.clamp(0.0, self.duration)
        } else {
            secs.max(0.0)
        };
        unsafe {
            let target = CMTime::with_seconds(clamped, 600);
            self.player.seekToTime_toleranceBefore_toleranceAfter(
                target,
                kCMTimeZero,
                kCMTimeZero,
            );
        }
        self.current_time = clamped;
        self.scrub_pull_retries = 18;
    }

    /// Pulls the latest hardware-decoded `CVPixelBuffer` and advances playback clock/loop state.
    /// Returns `true` when the view should repaint.
    pub fn poll_frame(&mut self) -> bool {
        let mut changed = false;

        unsafe {
            if self.duration <= 0.01 {
                let d = self.item.duration().seconds();
                if d.is_finite() && d > 0.0 {
                    self.duration = d;
                    changed = true;
                }
            }

            if self.is_playing {
                let item_time = self.output.itemTimeForHostTime(CACurrentMediaTime());
                if self.output.hasNewPixelBufferForItemTime(item_time) {
                    if let Some(buf) = self
                        .output
                        .copyPixelBufferForItemTime_itemTimeForDisplay(item_time, ptr::null_mut())
                    {
                        let cf_buf: CFRetained<CVPixelBuffer> = buf.into();
                        let fw = objc2_core_video::CVPixelBufferGetWidth(&cf_buf) as f32;
                        let fh = objc2_core_video::CVPixelBufferGetHeight(&cf_buf) as f32;
                        if fw > 1.0
                            && fh > 1.0
                            && ((fw - self.preview.width).abs() > 1.0
                                || (fh - self.preview.height).abs() > 1.0)
                        {
                            self.preview = Arc::new(VideoPreview {
                                thumbnail: self.preview.thumbnail.clone(),
                                width: fw,
                                height: fh,
                                duration_secs: self.duration,
                            });
                        }
                        self.current_frame = Some(cf_buf);
                        changed = true;
                    }
                } else if self.current_frame.is_none() {
                    let cur_cm = self.player.currentTime();
                    if let Some(buf) = self
                        .output
                        .copyPixelBufferForItemTime_itemTimeForDisplay(cur_cm, ptr::null_mut())
                    {
                        self.current_frame = Some(buf.into());
                        changed = true;
                    }
                }

                let cur_secs = self.player.currentTime().seconds();
                if cur_secs.is_finite() && cur_secs >= 0.0 {
                    if (cur_secs - self.current_time).abs() > 0.008 {
                        self.current_time = cur_secs.min(self.duration.max(cur_secs));
                        changed = true;
                    }
                }

                // Detect end-of-item (AVPlayerActionAtItemEnd::Pause drops rate to 0 at duration)
                let rate = self.player.rate();
                let at_end = self.duration > 0.1
                    && (self.current_time >= self.duration - 0.06
                        || (rate == 0.0 && self.current_time >= self.duration - 0.25));
                if at_end {
                    if self.is_looping {
                        self.player.seekToTime_toleranceBefore_toleranceAfter(
                            kCMTimeZero,
                            kCMTimeZero,
                            kCMTimeZero,
                        );
                        self.player.play();
                        self.current_time = 0.0;
                    } else {
                        self.is_playing = false;
                        self.current_time = self.duration;
                    }
                    changed = true;
                }
            } else if self.scrub_pull_retries > 0 {
                self.scrub_pull_retries -= 1;
                let cur_cm = self.player.currentTime();
                if self.output.hasNewPixelBufferForItemTime(cur_cm) {
                    if let Some(buf) = self
                        .output
                        .copyPixelBufferForItemTime_itemTimeForDisplay(cur_cm, ptr::null_mut())
                    {
                        self.current_frame = Some(buf.into());
                        self.scrub_pull_retries = 0;
                        changed = true;
                    }
                } else if let Some(buf) = self
                    .output
                    .copyPixelBufferForItemTime_itemTimeForDisplay(cur_cm, ptr::null_mut())
                {
                    self.current_frame = Some(buf.into());
                    self.scrub_pull_retries = 0;
                    changed = true;
                }
            }
        }

        changed
    }
}

impl Drop for InlineVideoPlayer {
    fn drop(&mut self) {
        unsafe {
            self.player.pause();
            self.item.removeOutput(&self.output);
        }
    }
}

/// Identifies a known external video hosting platform from an `<iframe>` or link URL.
pub fn detect_video_embed_platform(url: &str) -> Option<&'static str> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("youtube.com") || lower.contains("youtu.be") || lower.contains("youtube-nocookie.com") {
        Some("YouTube")
    } else if lower.contains("vimeo.com") {
        Some("Vimeo")
    } else if lower.contains("loom.com") {
        Some("Loom")
    } else if lower.contains("twitch.tv") {
        Some("Twitch")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_native_and_fallback_video_extensions() {
        assert!(is_native_video_path(Path::new("demo.mp4")));
        assert!(is_native_video_path(Path::new("Screen Recording.MOV")));
        assert!(is_native_video_path(Path::new("clip.m4v")));
        assert!(!is_native_video_path(Path::new("clip.webm")));
        assert!(is_fallback_video_src("clip.webm"));
        assert!(is_fallback_video_src("movie.mkv"));
        assert!(!is_any_video_src("photo.webp"));
        assert!(is_native_video_src("https://cdn.example.com/demo.mp4?token=abc"));
        assert!(is_native_video_src("https://cdn.example.com/live/stream.m3u8"));
        assert!(is_fallback_video_src("https://cdn.example.com/clip.webm#t=10"));
    }

    #[test]
    fn formats_video_timestamps_cleanly() {
        assert_eq!(format_timestamp(0.0), "0:00");
        assert_eq!(format_timestamp(9.4), "0:09");
        assert_eq!(format_timestamp(65.9), "1:05");
        assert_eq!(format_timestamp(3661.2), "1:01:01");
        assert_eq!(format_timestamp(f64::NAN), "0:00");
    }

    #[test]
    fn detects_known_iframe_video_platforms() {
        assert_eq!(
            detect_video_embed_platform("https://www.youtube.com/embed/dQw4w9WgXcQ"),
            Some("YouTube")
        );
        assert_eq!(
            detect_video_embed_platform("https://player.vimeo.com/video/123456"),
            Some("Vimeo")
        );
        assert_eq!(
            detect_video_embed_platform("https://example.com/widget"),
            None
        );
    }

    #[test]
    fn verifies_real_mp4_preview_thumbnail_colors_and_orientation() {
        let Ok(mp4_path) = std::env::var("MKDN_TEST_MP4") else {
            return;
        };
        let preview = probe_video_preview(Path::new(&mp4_path)).expect("probe_video_preview");
        assert_eq!(preview.width, 960.0);
        assert_eq!(preview.height, 540.0);
        assert!(
            (preview.duration_secs - 4.0).abs() < 0.25,
            "unexpected duration: {}",
            preview.duration_secs
        );

        let thumb = preview.thumbnail.as_ref().expect("auto-generated thumbnail");
        let sz = thumb.size(0);
        assert_eq!(sz.width.0, 960);
        assert_eq!(sz.height.0, 540);

        // RenderImage stores premultiplied BGRA bytes: [B, G, R, A]
        let bytes = thumb.as_bytes(0).expect("thumbnail bytes");
        let px_bgra = |x: usize, y: usize| -> [u8; 4] {
            let off = (y * 960 + x) * 4;
            [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]
        };

        // Top-left quadrant must be RED (high R, low B) — proves no vertical flip and no R/B swap!
        let tl = px_bgra(100, 100);
        assert!(tl[2] > 180 && tl[0] < 90, "top-left expected RED in BGRA, got {tl:?}");
        // Top-right quadrant must be BLUE (high B, low R)
        let tr = px_bgra(860, 100);
        assert!(tr[0] > 170 && tr[2] < 90, "top-right expected BLUE in BGRA, got {tr:?}");
        // Bottom-left quadrant must be GREEN (high G, lower R/B)
        let bl = px_bgra(100, 440);
        assert!(bl[1] > 140 && bl[2] < 100, "bottom-left expected GREEN in BGRA, got {bl:?}");
        // Bottom-right quadrant must be GOLD (high R & G, low B)
        let br = px_bgra(860, 440);
        assert!(br[2] > 190 && br[1] > 150 && br[0] < 100, "bottom-right expected GOLD in BGRA, got {br:?}");
    }

    #[test]
    fn verifies_real_mp4_live_avplayer_nv12_frames_and_seeking() {
        let Ok(mp4_path) = std::env::var("MKDN_TEST_MP4") else {
            return;
        };
        if MainThreadMarker::new().is_none() {
            // libtest spawns a worker thread by default; print notice so we know
            eprintln!("skipping main-thread AVPlayer test (not on macOS main thread)");
            return;
        }

        let mut player =
            InlineVideoPlayer::open(Path::new(&mp4_path), true, true, true).expect("open player");
        assert!(player.is_playing);
        assert!(player.is_muted);
        assert!(player.is_looping);

        // Pump playback briefly so AVFoundation's VideoToolbox decoder produces real NV12 frames
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(900) {
            player.poll_frame();
            if player.current_frame.is_some() && player.current_time > 0.25 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        }

        let frame = player
            .current_frame
            .as_ref()
            .expect("AVPlayerItemVideoOutput must produce a live CVPixelBuffer");
        let w = objc2_core_video::CVPixelBufferGetWidth(frame);
        let h = objc2_core_video::CVPixelBufferGetHeight(frame);
        let fmt = objc2_core_video::CVPixelBufferGetPixelFormatType(frame);
        assert_eq!(w, 960);
        assert_eq!(h, 540);
        assert_eq!(
            fmt, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
            "CVPixelBuffer format must match GPUI Metal NV12 surface shader"
        );
        assert!(
            player.current_time > 0.1,
            "playback clock should advance, got {}s",
            player.current_time
        );

        // Verify pause, mute, loop, and scrub seek
        player.toggle_play();
        assert!(!player.is_playing);
        player.toggle_mute();
        assert!(!player.is_muted);
        player.toggle_loop();
        assert!(!player.is_looping);
        player.seek_to(2.0);
        assert!((player.current_time - 2.0).abs() < 0.01);
        for _ in 0..20 {
            player.poll_frame();
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        assert!(player.current_frame.is_some());
    }
}
