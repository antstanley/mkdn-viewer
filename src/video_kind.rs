use std::path::Path;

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
        Some("mp4" | "mov" | "m4v" | "qt" | "3gp" | "3g2")
    )
}

/// True for native AVFoundation local files OR remote HTTPS MP4/MOV/M4V/HLS streams.
pub fn is_native_video_src(src: &str) -> bool {
    matches!(
        extension_of_src(src).as_deref(),
        Some("mp4" | "mov" | "m4v" | "qt" | "3gp" | "3g2" | "m3u8")
    )
}

/// Video extensions rendered as clean fallback media cards (open in external player).
pub fn is_fallback_video_src(src: &str) -> bool {
    matches!(
        extension_of_src(src).as_deref(),
        Some("webm" | "mkv" | "avi" | "ogv" | "flv" | "wmv" | "mpg" | "mpeg" | "m2ts" | "mts")
    )
}

/// True for any video file path or URL (native AVFoundation or fallback container).
pub fn is_any_video_src(src: &str) -> bool {
    is_native_video_src(src) || is_fallback_video_src(src)
}

/// Identifies a known external video hosting platform from an `<iframe>` or link URL.
pub fn detect_video_embed_platform(url: &str) -> Option<&'static str> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("youtube.com")
        || lower.contains("youtu.be")
        || lower.contains("youtube-nocookie.com")
    {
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
