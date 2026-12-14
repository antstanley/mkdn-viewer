use gpui::{
    AnyElement, Bounds, Context, FontWeight, MouseButton, MouseDownEvent, ObjectFit, Pixels,
    SharedString, canvas, div, img, prelude::*, px, relative, surface,
};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::remote::is_remote_url;
use crate::theme::{ThemePalette, TypeScale};
use crate::ui::ViewerView;
use crate::video::{
    InlineVideoPlayer, VideoPreview, VideoSource, format_timestamp, probe_video_preview,
};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum VideoPoster {
    Local(PathBuf),
    Remote(String),
}

#[derive(Clone, Debug)]
pub struct ActiveVideoScrub {
    pub video_id: String,
    pub track_bounds: Bounds<Pixels>,
    pub duration: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct VideoBlockOptions {
    pub embedded: bool,
    pub muted: bool,
    pub loop_video: bool,
    pub max_stage_height: f32,
}

/// Renders an inline or standalone local/remote video player with:
/// - Auto-generated first-frame preview thumbnail for local files (or remote HTTPS poster)
/// - Zero-copy Metal NV12 hardware video frames via `gpui::surface(...)` during playback
/// - Play/Pause, click-and-drag scrub bar, live timestamp, Mute, Loop, and external Open button
/// - Clean fallback media card for non-AVFoundation containers (e.g. `.webm`, `.mkv`)
#[allow(clippy::too_many_arguments)]
pub fn render_video_card(
    video_id: &str,
    source: Option<VideoSource>,
    raw_src: &str,
    poster: Option<VideoPoster>,
    caption: Option<&str>,
    opts: VideoBlockOptions,
    player: Option<&InlineVideoPlayer>,
    max_width: f32,
    pal: &ThemePalette,
    sc: TypeScale,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let Some(source) = source else {
        return div()
            .id(SharedString::from(format!("missing-vid-{video_id}")))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px_4()
            .py_3()
            .rounded(px(9.0))
            .bg(pal.surface_card)
            .border_1()
            .border_color(pal.border)
            .font_family(pal.ui_font)
            .text_size(px(sc.sm))
            .text_color(pal.text_muted)
            .child(format!("▶ Video file not found: {raw_src}"))
            .into_any_element();
    };

    let file_name = source.display_name();
    let title_label = caption
        .filter(|c| !c.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| file_name.clone());

    // Fallback media card for WebM / MKV / non-AVFoundation containers
    if !source.is_native_avfoundation() {
        let ext_badge = raw_src
            .split(['?', '#'])
            .next()
            .and_then(|s| Path::new(s).extension())
            .and_then(|e| e.to_str())
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| "VIDEO".to_string());
        let open_url = source.open_url_string();

        return div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px_4()
            .py_3()
            .bg(pal.surface_card)
            .when(opts.embedded, |el| {
                el.rounded(px(10.0)).border_1().border_color(pal.border)
            })
            .font_family(pal.ui_font)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .min_w(px(0.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded(px(4.0))
                                    .bg(pal.bg_tag)
                                    .text_size(px((sc.sm - 2.5).max(11.0)))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text_tag)
                                    .child(ext_badge),
                            )
                            .child(
                                div()
                                    .text_size(px(sc.sm))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.text_heading)
                                    .child(title_label),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px((sc.sm - 1.5).max(12.0)))
                            .text_color(pal.text_muted)
                            .child(
                                "Inline hardware playback supports MP4, MOV, M4V, and HLS. Open externally to play this format.",
                            ),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("vid-ext-open-{video_id}")))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(pal.border_strong)
                    .bg(pal.surface_code_header)
                    .hover(|s| s.bg(pal.surface_hover))
                    .text_size(px((sc.sm - 1.0).max(12.0)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.text_heading)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(ref u) = open_url {
                            cx.open_url(u);
                        }
                    }))
                    .child(if source.is_remote() {
                        "Open in Browser →"
                    } else {
                        "Open in Player →"
                    }),
            )
            .into_any_element();
    }

    // Native AVFoundation inline player (local MP4/MOV/M4V or remote HTTPS stream)
    let preview: Result<Arc<VideoPreview>, String> = match (player, &source) {
        (Some(p), _) => Ok(p.preview.clone()),
        (None, VideoSource::Local(p)) => probe_video_preview(p).map_err(|e| e.to_string()),
        (None, VideoSource::Remote(_)) => Ok(Arc::new(VideoPreview {
            thumbnail: None,
            width: 1280.0,
            height: 720.0,
            duration_secs: 0.0,
        })),
    };

    let Ok(preview) = preview else {
        let err_msg = preview
            .err()
            .unwrap_or_else(|| "Unable to decode video".to_string());
        return div()
            .p_4()
            .rounded(px(10.0))
            .bg(pal.callout_danger.bg)
            .border_1()
            .border_color(pal.callout_danger.border)
            .font_family(pal.ui_font)
            .text_size(px(sc.sm))
            .text_color(pal.callout_danger.title)
            .child(format!("Could not load video `{file_name}`: {err_msg}"))
            .into_any_element();
    };

    let is_playing = player.is_some_and(|p| p.is_playing);
    let is_muted = player.map(|p| p.is_muted).unwrap_or(opts.muted);
    let is_looping = player.map(|p| p.is_looping).unwrap_or(opts.loop_video);
    let duration = player
        .map(|p| p.duration)
        .filter(|d| *d > 0.0)
        .unwrap_or(preview.duration_secs);
    let current_time = player.map(|p| p.current_time).unwrap_or(0.0);
    let progress = if duration > 0.01 {
        (current_time / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    // Fit video stage cleanly to the available width while respecting native aspect ratio
    let stage_max_w = (max_width - if opts.embedded { 2.0 } else { 0.0 }).max(280.0);
    let aspect = (preview.width / preview.height.max(1.0)).clamp(0.35, 3.2);
    let mut stage_h = (stage_max_w / aspect).min(opts.max_stage_height);
    if stage_h < 180.0 {
        stage_h = 180.0;
    }

    let vid_id_stage = video_id.to_string();
    let vid_id_play = video_id.to_string();
    let vid_id_scrub = video_id.to_string();
    let vid_id_mute = video_id.to_string();
    let vid_id_loop = video_id.to_string();

    let src_stage = source.clone();
    let src_play = source.clone();
    let src_scrub = source.clone();
    let src_mute = source.clone();
    let src_loop = source.clone();
    let open_url_ext = source.open_url_string();
    let is_remote = source.is_remote();

    let init_muted = opts.muted;
    let init_loop = opts.loop_video;

    // Video frame layer: live zero-copy NV12 CVPixelBuffer surface OR poster / auto-generated first frame
    let stage_visual: AnyElement = if let Some(frame) = player.and_then(|p| p.current_frame.clone()) {
        surface(frame)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else if let Some(poster) = poster {
        match poster {
            VideoPoster::Local(p) => img(p)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            VideoPoster::Remote(u) => img(SharedString::from(u))
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        }
    } else if let Some(thumb) = preview.thumbnail.clone() {
        img(thumb)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        div()
            .flex()
            .items_center()
            .justify_center()
            .size_full()
            .pt(px(84.0))
            .font_family(pal.ui_font)
            .text_size(px(sc.sm))
            .text_color(gpui::rgb(0x9BA69E))
            .child(if is_remote {
                "HTTPS Video Stream · Click Play"
            } else {
                "Click Play to start video"
            })
            .into_any_element()
    };

    // Track scrub bar bounds via lightweight canvas prepaint
    let scrub_bounds_cell = Rc::new(Cell::new(Bounds::default()));
    let scrub_bounds_prepaint = scrub_bounds_cell.clone();
    let scrub_bounds_down = scrub_bounds_cell;

    let btn_font = (sc.sm - 1.5).max(11.5);
    let stage_bg = gpui::rgb(0x111513);

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(px(0.0))
        .bg(pal.surface_card)
        .when(opts.embedded, |el| {
            el.rounded(px(10.0)).border_1().border_color(pal.border)
        })
        .overflow_hidden()
        // Header bar: video title, resolution, duration, Open button
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py(px(7.0))
                .bg(pal.surface_code_header)
                .border_b_1()
                .border_color(pal.border_subtle)
                .font_family(pal.ui_font)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_size(px((sc.sm - 1.5).max(12.0)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_heading)
                                .truncate()
                                .child(format!("▶ {title_label}")),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px((sc.sm - 2.0).max(11.5)))
                                .text_color(pal.text_muted)
                                .child(if is_remote && duration <= 0.01 {
                                    "HTTPS Stream".to_string()
                                } else {
                                    format!(
                                        "{:.0} × {:.0} · {}",
                                        preview.width,
                                        preview.height,
                                        format_timestamp(duration)
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("vid-open-ext-{video_id}")))
                        .cursor_pointer()
                        .flex_shrink_0()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.surface_card)
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(btn_font))
                        .text_color(pal.text_secondary)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if let Some(ref u) = open_url_ext {
                                cx.open_url(u);
                            }
                        }))
                        .child("Open ↗"),
                ),
        )
        // Video frame viewport (click anywhere to play/pause)
        .child(
            div()
                .id(SharedString::from(format!("vid-stage-{video_id}")))
                .relative()
                .cursor_pointer()
                .w_full()
                .h(px(stage_h))
                .bg(stage_bg)
                .overflow_hidden()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.video_toggle_play(&vid_id_stage, &src_stage, init_muted, init_loop, cx);
                }))
                .child(stage_visual)
                // Clean centered play badge when paused (hidden while playing)
                .when(!is_playing, |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(58.0))
                                    .h(px(58.0))
                                    .rounded(px(999.0))
                                    .bg(gpui::rgba(0x161D19CC))
                                    .border_2()
                                    .border_color(gpui::rgba(0xF4F7F0DD))
                                    .shadow_lg()
                                    .pl(px(4.0))
                                    .text_size(px(24.0))
                                    .text_color(gpui::rgb(0xF4F7F0))
                                    .child("▶"),
                            ),
                    )
                }),
        )
        // Transport & scrub control bar
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .w_full()
                .px_3()
                .py(px(8.0))
                .bg(pal.surface_code_header)
                .border_t_1()
                .border_color(pal.border_subtle)
                .font_family(pal.ui_font)
                // Play / Pause button
                .child(
                    div()
                        .id(SharedString::from(format!("vid-play-{video_id}")))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(30.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if is_playing {
                            pal.border_strong
                        } else {
                            pal.border
                        })
                        .bg(if is_playing {
                            pal.surface_active
                        } else {
                            pal.surface_card
                        })
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.text_heading)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.video_toggle_play(
                                &vid_id_play,
                                &src_play,
                                init_muted,
                                init_loop,
                                cx,
                            );
                        }))
                        .child(if is_playing { "❚❚" } else { "▶" }),
                )
                // Time readout (current / total)
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(pal.mono_font)
                        .text_size(px((btn_font - 0.5).max(11.0)))
                        .text_color(pal.text_secondary)
                        .child(format!(
                            "{} / {}",
                            format_timestamp(current_time),
                            format_timestamp(duration)
                        )),
                )
                // Interactive click-and-drag scrub bar
                .child(
                    div()
                        .id(SharedString::from(format!("vid-scrub-{video_id}")))
                        .relative()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .flex_1()
                        .min_w(px(80.0))
                        .h(px(22.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                let bounds = scrub_bounds_down.get();
                                this.video_scrub_mouse_down(
                                    &vid_id_scrub,
                                    &src_scrub,
                                    event,
                                    bounds,
                                    duration,
                                    init_muted,
                                    init_loop,
                                    cx,
                                );
                            }),
                        )
                        // Invisible bounds measurer covering the full scrub bar hit target
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .child(
                                    canvas(
                                        move |bounds, _, _| {
                                            scrub_bounds_prepaint.set(bounds);
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .size_full(),
                                ),
                        )
                        // Visual track groove + progress fill + playhead knob
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(px(6.0))
                                .rounded(px(999.0))
                                .bg(pal.border)
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(progress))
                                        .rounded(px(999.0))
                                        .bg(pal.text_link),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(-3.0))
                                        .left(relative(progress))
                                        .ml(px(-6.0))
                                        .w(px(12.0))
                                        .h(px(12.0))
                                        .rounded(px(999.0))
                                        .bg(pal.text_heading)
                                        .border_1()
                                        .border_color(pal.canvas_bg)
                                        .shadow_sm(),
                                ),
                        ),
                )
                // Mute toggle
                .child(
                    div()
                        .id(SharedString::from(format!("vid-mute-{video_id}")))
                        .cursor_pointer()
                        .flex_shrink_0()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if is_muted {
                            pal.border_strong
                        } else {
                            pal.border
                        })
                        .bg(if is_muted {
                            pal.surface_active
                        } else {
                            pal.surface_card
                        })
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(btn_font))
                        .text_color(if is_muted {
                            pal.text_heading
                        } else {
                            pal.text_secondary
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.video_toggle_mute(
                                &vid_id_mute,
                                &src_mute,
                                init_muted,
                                init_loop,
                                cx,
                            );
                        }))
                        .child(if is_muted { "Muted" } else { "Audio" }),
                )
                // Loop toggle
                .child(
                    div()
                        .id(SharedString::from(format!("vid-loop-{video_id}")))
                        .cursor_pointer()
                        .flex_shrink_0()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if is_looping {
                            pal.border_strong
                        } else {
                            pal.border
                        })
                        .bg(if is_looping {
                            pal.surface_active
                        } else {
                            pal.surface_card
                        })
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(btn_font))
                        .text_color(if is_looping {
                            pal.text_heading
                        } else {
                            pal.text_secondary
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.video_toggle_loop(
                                &vid_id_loop,
                                &src_loop,
                                init_muted,
                                init_loop,
                                cx,
                            );
                        }))
                        .child("↻ Loop"),
                ),
        )
        .into_any_element()
}

/// Renders a clean fallback media card for external `<iframe>` video embeds (YouTube, Vimeo, Loom, Twitch).
pub fn render_video_embed_card(
    embed_id: &str,
    url: &str,
    platform: &str,
    title: Option<&str>,
    pal: &ThemePalette,
    sc: TypeScale,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let url_owned = url.to_string();
    let display_title = title
        .filter(|t| !t.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{platform} Video Embed"));

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .w_full()
        .px_4()
        .py_3()
        .rounded(px(10.0))
        .bg(pal.surface_card)
        .border_1()
        .border_color(pal.border)
        .font_family(pal.ui_font)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .min_w(px(0.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .px(px(7.0))
                                .py(px(1.5))
                                .rounded(px(4.0))
                                .bg(pal.bg_tag)
                                .text_size(px((sc.sm - 2.5).max(11.0)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_tag)
                                .child(format!("▶ {platform}")),
                        )
                        .child(
                            div()
                                .text_size(px(sc.sm))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_heading)
                                .truncate()
                                .child(display_title),
                        ),
                )
                .child(
                    div()
                        .text_size(px((sc.sm - 2.0).max(11.5)))
                        .text_color(pal.text_muted)
                        .truncate()
                        .child(url.to_string()),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("vid-iframe-open-{embed_id}")))
                .cursor_pointer()
                .flex_shrink_0()
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(pal.border_strong)
                .bg(pal.surface_code_header)
                .hover(|s| s.bg(pal.surface_hover))
                .text_size(px((sc.sm - 1.0).max(12.0)))
                .font_weight(FontWeight::MEDIUM)
                .text_color(pal.text_heading)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.open_url(&url_owned);
                }))
                .child("Open in Browser →"),
        )
        .into_any_element()
}

/// Resolves a local relative/workspace path or remote HTTPS URL into a `VideoSource`.
pub fn resolve_video_source(
    src: &str,
    base_dir: Option<&Path>,
    tree_root: &Path,
) -> Option<VideoSource> {
    if is_remote_url(src) {
        return Some(VideoSource::Remote(src.trim().to_string()));
    }
    resolve_local_media_path(src, base_dir, tree_root).map(VideoSource::Local)
}

/// Resolves a local path or remote HTTPS URL into a `VideoPoster`.
pub fn resolve_video_poster(
    src: &str,
    base_dir: Option<&Path>,
    tree_root: &Path,
) -> Option<VideoPoster> {
    if is_remote_url(src) {
        return Some(VideoPoster::Remote(src.trim().to_string()));
    }
    resolve_local_media_path(src, base_dir, tree_root).map(VideoPoster::Local)
}

/// Resolves a local relative or workspace-relative media path (video or poster image).
pub fn resolve_local_media_path(
    src: &str,
    base_dir: Option<&Path>,
    tree_root: &Path,
) -> Option<PathBuf> {
    if src.starts_with("http://") || src.starts_with("https://") {
        return None;
    }
    let decoded = url::form_urlencoded::parse(src.as_bytes())
        .next()
        .map(|(k, _)| k.into_owned())
        .unwrap_or_else(|| src.replace("%20", " "));
    let p = PathBuf::from(&decoded);
    if p.is_absolute() && p.is_file() {
        return Some(p);
    }
    base_dir
        .map(|d| d.join(&decoded))
        .filter(|c| c.is_file())
        .or_else(|| {
            let from_root = tree_root.join(&decoded);
            from_root.is_file().then_some(from_root)
        })
}
