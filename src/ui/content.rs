use gpui::{
    App, Bounds, Context, DispatchPhase, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Point, SharedString, Window, canvas, div, img, prelude::*, px,
};
use std::collections::HashSet;

use crate::frontmatter::{Frontmatter, PropertyValue};
use crate::theme::{ThemePalette, TypeScale};
use crate::ui::blocks::{RenderCtx, render_block_chunk, render_code_view, render_footnotes};
use crate::ui::diagram::{
    STANDALONE_IMAGE, STANDALONE_SVG, ViewportContent, render_zoom_controls,
    render_zoom_viewport, resolve_effective_viewport,
};
use crate::ui::html::render_html_page;
use crate::ui::selection;
use crate::ui::video_player::{VideoBlockOptions, render_video_card};
use crate::ui::{ActiveDocument, ViewerView};
use crate::video::VideoSource;

pub fn render_content_pane(
    view: &ViewerView,
    pal: &ThemePalette,
    max_width_px: Option<f32>,
    available_pane_px: f32,
    cx: &mut Context<ViewerView>,
) -> impl IntoElement {
    if view.load.is_some() {
        return div()
            .flex_1()
            .h_full()
            .bg(pal.canvas_bg)
            .p_4()
            .text_color(pal.text_muted)
            .child("Loading…")
            .into_any_element();
    }
    let scale = TypeScale::from_base(view.font_size);
    let standalone = matches!(
        view.document,
        ActiveDocument::Image { .. } | ActiveDocument::Video { .. }
    );
    const READING_PADDING: f32 = 40.0;

    let wrap_centered = |child: gpui::AnyElement| -> gpui::AnyElement {
        let mut slot = div().flex().flex_col().w_full().min_w(px(0.0));
        if let Some(max_w) = max_width_px {
            slot = slot.max_w(px(max_w));
        }
        slot.child(child).into_any_element()
    };

    let mut scroll_children: Vec<gpui::AnyElement> = Vec::new();
    match &view.document {
        ActiveDocument::Table(table) => return table.render(pal, available_pane_px, cx),
        ActiveDocument::Html { page, .. } if !view.show_raw => {
            let body = match page {
                Some(Ok(page)) if !page.failed() => {
                    return selectable_pane(div(), view, cx)
                        .flex_1()
                        .min_w(px(0.))
                        .h_full()
                        .bg(pal.canvas_bg)
                        .child(render_html_page(page, view, pal, cx))
                        .into_any_element();
                }
                Some(Err(err)) => err.as_str(),
                Some(Ok(_)) => "The HTML engine could not render this page.",
                None => "Loading…",
            };
            return div()
                .flex_1()
                .h_full()
                .bg(pal.canvas_bg)
                .p_4()
                .text_color(pal.text_muted)
                .child(body.to_string())
                .when(page.is_some(), |el| {
                    el.child(" Press ⌘E to see its source.")
                })
                .into_any_element();
        }
        ActiveDocument::Markdown { raw, .. } | ActiveDocument::Html { raw, .. } => {
            if view.show_raw {
                let language = match view.document {
                    ActiveDocument::Html { .. } => "html",
                    _ => "markdown",
                };
                return selectable_pane(div(), view, cx)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .bg(pal.canvas_bg)
                    .items_center()
                    .px(px(READING_PADDING))
                    .py(px(32.))
                    .text_color(pal.text_primary)
                    .child(
                        render_code_view(
                            "raw-markdown-source",
                            Some(language),
                            raw,
                            pal,
                            scale,
                            view.copied_block.as_ref().map(|(id, _)| id.as_str()),
                            &view.render_cache,
                            cx,
                        )
                        .h_full()
                        .when_some(max_width_px, |el, w| el.max_w(px(w)))
                        .border_1()
                        .border_color(pal.border)
                        .rounded(px(9.)),
                    )
                    .into_any_element();
            } else {
                let colors = pal.clone();
                let column_width = (available_pane_px - 2.0 * READING_PADDING).max(1.0);
                let media_width = max_width_px.unwrap_or(column_width).min(column_width);
                return selectable_pane(div(), view, cx)
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .bg(pal.canvas_bg)
                    .font_family(pal.prose_font)
                    .text_size(px(scale.base))
                    .line_height(px(scale.body_lh))
                    .text_color(pal.text_primary)
                    .child(
                        gpui::list(
                            view.markdown_list.clone(),
                            cx.processor(move |v, i: usize, _, cx| selection::row(i, || {
                                let ActiveDocument::Markdown { path, parsed, rows, .. } = &v.document
                                else {
                                    return div().into_any_element();
                                };
                                let visited = HashSet::from([path.clone()]);
                                let rctx = RenderCtx {
                                    pal: &colors,
                                    scale,
                                    nested: false,
                                    max_media_width: media_width,
                                    base_dir: path.parent(),
                                    file_tree: &v.file_tree,
                                    active_file: Some(path),
                                    toggled_blocks: &v.toggled_blocks,
                                    diagram_states: &v.diagram_states,
                                    active_drag_id: v
                                        .active_diagram_drag
                                        .as_ref()
                                        .map(|d| d.diagram_id.as_str()),
                                    video_players: &v.video_players,
                                    copied_block_id: v
                                        .copied_block
                                        .as_ref()
                                        .map(|(id, _)| id.as_str()),
                                    visited_embeds: &visited,
                                    cache: &v.render_cache,
                                };
                                let offset = usize::from(parsed.frontmatter.is_some());
                                let child = if let Some(fm) =
                                    parsed.frontmatter.as_ref().filter(|_| i == 0)
                                {
                                    div()
                                        .w_full()
                                        .pb(px(scale.base * 1.4))
                                        .child(render_frontmatter_card(
                                            fm,
                                            v.frontmatter_expanded,
                                            &colors,
                                            scale,
                                            cx,
                                        ))
                                        .into_any_element()
                                } else if let Some(&(idx, first)) = rows.get(i - offset) {
                                    render_block_chunk(
                                        &parsed.blocks[idx],
                                        &format!("b{idx}"),
                                        idx == 0,
                                        false,
                                        Some(first),
                                        &rctx,
                                        cx,
                                    )
                                } else {
                                    div()
                                        .w_full()
                                        .pb(px(80.))
                                        .when(!parsed.footnotes.is_empty(), |el| {
                                            el.child(render_footnotes(&parsed.footnotes, &rctx, cx))
                                        })
                                        .into_any_element()
                                };
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .w_full()
                                    .px(px(READING_PADDING))
                                    .when(i == 0, |el| el.pt(px(32.)))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .w_full()
                                            .min_w(px(0.))
                                            .max_w(px(media_width))
                                            .child(child),
                                    )
                                    .into_any_element()
                            })),
                        )
                        .size_full(),
                    )
                    .into_any_element();
            }
        }
        ActiveDocument::Svg {
            path,
            raw,
            rendered_light,
            rendered_dark,
            show_source,
        } => {
            let result = match pal.mode {
                crate::theme::ThemeMode::Light => rendered_light.as_ref(),
                crate::theme::ThemeMode::Dark => rendered_dark.as_ref(),
            };
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "image.svg".to_string());
            let show_src = *show_source;
            let rendered = result.and_then(|r| r.as_ref().ok());
            let controls = rendered.filter(|_| !show_src).map(|svg| {
                graphic_zoom_controls(
                    view,
                    STANDALONE_SVG,
                    svg.logical_width,
                    svg.logical_height,
                    available_pane_px,
                    pal,
                    scale,
                    cx,
                )
            });
            let toggle = div()
                .id("btn-svg-toggle-source")
                .cursor_pointer()
                .px(px(9.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(pal.border)
                .bg(pal.surface_card)
                .hover(|s| s.bg(pal.surface_hover))
                .text_size(px((scale.sm - 1.5).max(11.5)))
                .text_color(pal.text_secondary)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let ActiveDocument::Svg { show_source, .. } = &mut this.document {
                        *show_source = !*show_source;
                        cx.notify();
                    }
                }))
                .child(if show_src { "View Vector" } else { "View XML" })
                .into_any_element();
            let header = graphic_header(
                file_name,
                rendered.map(|svg| (svg.logical_width, svg.logical_height)),
                controls,
                Some(toggle),
                view.font_size,
                pal,
            );
            let body = if show_src {
                render_code_view(
                    "standalone-svg-src",
                    Some("xml"),
                    raw,
                    pal,
                    scale,
                    view.copied_block.as_ref().map(|(id, _)| id.as_str()),
                    &view.render_cache,
                    cx,
                )
                .flex_1()
                .min_h(px(0.))
                .into_any_element()
            } else {
                match result {
                    Some(Ok(svg)) => render_zoom_viewport(
                        STANDALONE_SVG,
                        svg.logical_width,
                        svg.logical_height,
                        ViewportContent::Svg(svg.clone()),
                        view.diagram_states.get(STANDALONE_SVG),
                        is_dragging(view, STANDALONE_SVG),
                        available_pane_px,
                        pal.surface_card,
                        pal,
                        scale,
                        cx,
                    ),
                    Some(Err(err)) => div()
                        .m_4()
                        .p_4()
                        .rounded(px(8.0))
                        .bg(pal.callout_danger.bg)
                        .border_1()
                        .border_color(pal.callout_danger.border)
                        .text_color(pal.callout_danger.title)
                        .text_sm()
                        .child(format!("SVG render error: {err}"))
                        .into_any_element(),
                    None => div()
                        .p_4()
                        .text_sm()
                        .text_color(pal.text_muted)
                        .child("Rendering SVG…")
                        .into_any_element(),
                }
            };
            let column = if show_src {
                selectable_pane(div(), view, cx)
            } else {
                div()
            };
            return column
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .bg(pal.canvas_bg)
                .font_family(pal.prose_font)
                .text_size(px(scale.base))
                .line_height(px(scale.body_lh))
                .text_color(pal.text_primary)
                .child(header)
                .child(body)
                .into_any_element();
        }
        ActiveDocument::Image {
            path,
            size: Some((w, h)),
        } => {
            let file_name = path
                .original
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "image".to_string());
            let controls = graphic_zoom_controls(
                view,
                STANDALONE_IMAGE,
                *w,
                *h,
                available_pane_px,
                pal,
                scale,
                cx,
            );
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .bg(pal.canvas_bg)
                .text_color(pal.text_primary)
                .child(graphic_header(
                    file_name,
                    Some((*w, *h)),
                    Some(controls),
                    None,
                    view.font_size,
                    pal,
                ))
                .child(render_zoom_viewport(
                    STANDALONE_IMAGE,
                    *w,
                    *h,
                    ViewportContent::Image(path.path().to_path_buf()),
                    view.diagram_states.get(STANDALONE_IMAGE),
                    is_dragging(view, STANDALONE_IMAGE),
                    available_pane_px,
                    pal.surface_card,
                    pal,
                    scale,
                    cx,
                ))
                .into_any_element();
        }
        ActiveDocument::Image { path, size: None } => {
            scroll_children.push(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .flex_none()
                    .child(
                        img(path.path().to_path_buf())
                            .max_w_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
            );
        }
        ActiveDocument::Video { path } => {
            let file_name = path
                .original
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "video".to_string());
            let vid_id = "standalone-video";
            scroll_children.push(render_video_card(
                vid_id,
                Some(VideoSource::Local(path.path().to_path_buf())),
                &file_name,
                None,
                Some(&file_name),
                VideoBlockOptions {
                    embedded: false,
                    muted: false,
                    loop_video: false,
                    max_stage_height: 620.0,
                },
                view.video_players.get(vid_id),
                available_pane_px,
                pal,
                scale,
                cx,
            ));
        }
        ActiveDocument::PlainText { path, raw } => {
            let ext = crate::file_input::extension(path);
            return selectable_pane(div(), view, cx)
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(render_code_view(
                "plain-text-file",
                ext,
                raw,
                pal,
                scale,
                view.copied_block.as_ref().map(|(id, _)| id.as_str()),
                &view.render_cache,
                cx,
            )
            .flex_1()
            .min_h(px(0.))
            .text_color(pal.text_primary))
            .into_any_element();
        }
        ActiveDocument::Error { path, message } => {
            scroll_children.push(wrap_centered(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_5()
                    .rounded(px(10.0))
                    .bg(pal.callout_danger.bg)
                    .border_1()
                    .border_color(pal.callout_danger.border)
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.callout_danger.title)
                            .child(format!("Unable to open {}", path.display())),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(pal.text_primary)
                            .child(message.clone()),
                    )
                    .into_any_element(),
            ));
        }
        ActiveDocument::Empty => {
            scroll_children.push(wrap_centered(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .py(px(96.0))
                    .gap_4()
                    .child(
                        div()
                            .font_family(pal.heading_font)
                            .text_size(px(28.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.text_heading)
                            .child("mkdn-viewer"),
                    )
                    .child(
                        div()
                            .font_family(pal.prose_font)
                            .text_base()
                            .text_color(pal.text_secondary)
                            .child(
                                "Select a file from the sidebar, drop a file here, or press ⌘O.",
                            ),
                    )
                    .child(
                        div()
                            .id("btn-empty-open")
                            .cursor_pointer()
                            .px_4()
                            .py_2()
                            .rounded(px(7.0))
                            .bg(pal.surface_card)
                            .border_1()
                            .border_color(pal.border_strong)
                            .hover(|s| s.bg(pal.surface_hover))
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text_heading)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt_open_file_or_folder(window, cx);
                            }))
                            .child("Open File or Folder…"),
                    )
                    .into_any_element(),
            ));
        }
    }

    div()
        .id("content-scroll-pane")
        .track_scroll(&view.content_scroll)
        .flex()
        .flex_col()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .overflow_y_scroll()
        .bg(pal.canvas_bg)
        .when(!standalone, |el| el.px(px(READING_PADDING)).py(px(32.0)))
        .font_family(pal.prose_font)
        .text_size(px(scale.base))
        .line_height(px(scale.body_lh))
        .text_color(pal.text_primary)
        .children(scroll_children)
        .into_any_element()
}

/// Makes a pane start, extend and clear text selections on mouse down, and records its
/// bounds for auto-scrolling while dragging a selection.
fn selectable_pane(
    el: gpui::Div,
    view: &ViewerView,
    cx: &mut Context<ViewerView>,
) -> gpui::Div {
    let viewport = view.selection.viewport.clone();
    let viewer = cx.weak_entity();
    // Elements get no mouse moves from outside the window, where a drag can continue.
    let follow_drag = move |_, _, window: &mut Window, _: &mut App| {
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            let inside = Bounds {
                origin: Point::default(),
                size: window.viewport_size(),
            };
            if phase == DispatchPhase::Bubble && !inside.contains(&event.position) {
                let _ = viewer.update(cx, |this, cx| this.selection_mouse_move(event, cx));
            }
        });
    };
    el.relative()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.selection_mouse_down(event, cx);
            }),
        )
        .child(
            canvas(move |bounds, _, _| viewport.set(bounds), follow_drag)
                .absolute()
                .size_full(),
        )
}

fn is_dragging(view: &ViewerView, id: &str) -> bool {
    view.active_diagram_drag
        .as_ref()
        .is_some_and(|d| d.diagram_id == id)
}

#[allow(clippy::too_many_arguments)]
fn graphic_zoom_controls(
    view: &ViewerView,
    id: &str,
    dw: f32,
    dh: f32,
    fallback_vw: f32,
    pal: &ThemePalette,
    scale: TypeScale,
    cx: &mut Context<ViewerView>,
) -> gpui::AnyElement {
    let state = view.diagram_states.get(id);
    let eff = resolve_effective_viewport(state, dw, dh, fallback_vw);
    render_zoom_controls(id, dw, dh, fallback_vw, eff, false, true, pal, scale, cx)
}

/// Header bar for the standalone SVG and image viewer.
fn graphic_header(
    file_name: String,
    natural_size: Option<(f32, f32)>,
    controls: Option<gpui::AnyElement>,
    extra: Option<gpui::AnyElement>,
    font_size: f32,
    pal: &ThemePalette,
) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap_2()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(pal.border)
        .font_family(pal.ui_font)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w(px(0.))
                .child(
                    div()
                        .font_family(pal.heading_font)
                        .text_size(px(font_size * 1.4))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.text_heading)
                        .truncate()
                        .child(file_name),
                )
                .when_some(natural_size, |el, (w, h)| {
                    el.child(
                        div()
                            .flex_none()
                            .px_2()
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(pal.bg_tag)
                            .text_xs()
                            .text_color(pal.text_tag)
                            .child(format!("{w:.0} × {h:.0} px")),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .children(controls)
                .children(extra),
        )
}

fn render_frontmatter_card(
    fm: &Frontmatter,
    expanded: bool,
    pal: &ThemePalette,
    scale: TypeScale,
    cx: &mut Context<ViewerView>,
) -> impl IntoElement {
    let prop_count = fm.properties.len();
    let format_label = fm.format.label();

    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(9.0))
        .bg(pal.surface_card)
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        .font_family(pal.ui_font)
        .text_size(px(scale.sm))
        .line_height(px(scale.sm_lh))
        // Header bar
        .child(
            div()
                .id("frontmatter-toggle-header")
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_4()
                .py(px(9.0))
                .bg(pal.surface_code_header)
                .border_b_1()
                .border_color(if expanded {
                    pal.border_subtle
                } else {
                    gpui::transparent_black()
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.frontmatter_expanded = !this.frontmatter_expanded;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(div().text_color(pal.text_muted).child(if expanded {
                            "▾"
                        } else {
                            "▸"
                        }))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_heading)
                                .child("Properties"),
                        )
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(1.5))
                                .rounded(px(4.0))
                                .bg(pal.bg_tag)
                                .text_size(px((scale.sm - 2.0).max(11.5)))
                                .text_color(pal.text_tag)
                                .child(format_label),
                        ),
                )
                .child(
                    div()
                        .text_size(px((scale.sm - 1.5).max(12.0)))
                        .text_color(pal.text_muted)
                        .child(format!(
                            "{prop_count} {}",
                            if prop_count == 1 { "field" } else { "fields" }
                        )),
                ),
        )
        // Expanded properties body
        .when(expanded, |el| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .px_4()
                    .py(px(12.0))
                    .gap(px(8.0))
                    .when_some(fm.parse_error.as_ref(), |el, err| {
                        el.child(
                            div()
                                .text_color(pal.callout_danger.title)
                                .child(format!("Frontmatter parse warning: {err}")),
                        )
                    })
                    .children(fm.properties.iter().enumerate().map(|(i, (key, val))| {
                        let is_tags =
                            key.eq_ignore_ascii_case("tags") || key.eq_ignore_ascii_case("tag");
                        div()
                            .id(SharedString::from(format!("fm-prop-{i}")))
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(116.0))
                                    .flex_shrink_0()
                                    .text_color(pal.text_muted)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(key.clone()),
                            )
                            .child(render_property_value(val, is_tags, pal, scale))
                    })),
            )
        })
}

fn render_property_value(
    val: &PropertyValue,
    as_pills: bool,
    pal: &ThemePalette,
    scale: TypeScale,
) -> gpui::AnyElement {
    match val {
        PropertyValue::String(s) => div()
            .flex_1()
            .text_color(pal.text_primary)
            .child(s.clone())
            .into_any_element(),
        PropertyValue::Number(n) => div()
            .flex_1()
            .font_family(pal.mono_font)
            .text_color(pal.text_link)
            .child(n.clone())
            .into_any_element(),
        PropertyValue::Bool(b) => div()
            .px(px(7.0))
            .py(px(1.5))
            .rounded(px(4.0))
            .bg(if *b {
                pal.callout_tip.bg
            } else {
                pal.surface_code
            })
            .text_color(if *b {
                pal.callout_tip.title
            } else {
                pal.text_muted
            })
            .child(if *b { "true" } else { "false" })
            .into_any_element(),
        PropertyValue::Null => div()
            .text_color(pal.text_muted)
            .italic()
            .child("null")
            .into_any_element(),
        PropertyValue::List(items) => div()
            .flex()
            .flex_row()
            .flex_wrap()
            .flex_1()
            .gap(px(6.0))
            .children(items.iter().map(|item| {
                let text = if as_pills && !item.starts_with('#') {
                    format!("#{item}")
                } else {
                    item.clone()
                };
                div()
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(999.0))
                    .bg(pal.bg_tag)
                    .border_1()
                    .border_color(pal.border_subtle)
                    .text_size(px((scale.sm - 1.0).max(12.5)))
                    .text_color(pal.text_tag)
                    .child(text)
            }))
            .into_any_element(),
        PropertyValue::Object(entries) => div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(4.0))
            .pl_2()
            .border_l_2()
            .border_color(pal.border_subtle)
            .children(entries.iter().map(|(k, v)| {
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(div().text_color(pal.text_muted).child(format!("{k}:")))
                    .child(render_property_value(v, false, pal, scale))
            }))
            .into_any_element(),
    }
}
