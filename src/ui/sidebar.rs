use gpui::{
    Context, CursorStyle, FontWeight, MouseButton, MouseDownEvent, SharedString, div, prelude::*,
    px,
};

use crate::file_tree::FileKind;
use crate::theme::ThemePalette;
use crate::ui::{ViewerView, file_icons};

/// Default sidebar width, restored by double-clicking the resize handle.
pub const DEFAULT_WIDTH: f32 = 268.0;
pub const MIN_WIDTH: f32 = 180.0;
/// Room always left for the content pane when widening the sidebar.
const MIN_CONTENT: f32 = 360.0;

/// Clamps a dragged sidebar width to the window.
pub fn clamp_width(width: f32, window_width: f32) -> f32 {
    width.clamp(MIN_WIDTH, (window_width - MIN_CONTENT).max(MIN_WIDTH))
}

/// An in-progress drag of the sidebar's right edge.
#[derive(Clone, Copy, Debug)]
pub struct SidebarResize {
    pub start_x: f32,
    pub start_width: f32,
}

pub fn render_sidebar(
    view: &ViewerView,
    pal: &ThemePalette,
    cx: &mut Context<ViewerView>,
) -> impl IntoElement {
    let rows = &view.file_tree.rows;
    let colors = pal.clone();
    let root_name = view
        .file_tree
        .root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| view.file_tree.root.to_string_lossy().to_string());
    let root_path_display = shorten_home(&view.file_tree.root);
    let active_file = view.active_file.clone();
    let show_hidden = view.file_tree.show_hidden;

    let resizing = view.sidebar_resize.is_some();
    div()
        .id("file-tree-sidebar")
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(view.sidebar_width))
        .h_full()
        .bg(pal.sidebar_bg)
        .border_r_1()
        .border_color(pal.border)
        // Folder header bar
        .child(
            div()
                .flex()
                .flex_col()
                .px_3()
                .py(px(10.0))
                .border_b_1()
                .border_color(pal.border_subtle)
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.text_heading)
                                .truncate()
                                .child(format!("▸ {root_name}")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .id("btn-toggle-hidden")
                                        .cursor_pointer()
                                        .px(px(5.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .text_size(px(10.5))
                                        .bg(if show_hidden {
                                            pal.surface_active
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| s.bg(pal.surface_hover))
                                        .text_color(pal.text_muted)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.file_tree.toggle_hidden();
                                            cx.notify();
                                        }))
                                        .child(".*"),
                                )
                                .child(
                                    div()
                                        .id("btn-refresh-tree")
                                        .cursor_pointer()
                                        .px(px(5.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .text_size(px(11.0))
                                        .hover(|s| s.bg(pal.surface_hover))
                                        .text_color(pal.text_muted)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.file_tree.refresh();
                                            cx.notify();
                                        }))
                                        .child("↻"),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(pal.text_muted)
                        .truncate()
                        .child(root_path_display),
                ),
        )
        // Scrollable tree rows
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .py_2()
                .px(px(6.0))
                .gap(px(1.0))
                .when(rows.is_empty(), |el| {
                    el.child(
                        div()
                            .px_3()
                            .py_4()
                            .text_xs()
                            .text_color(pal.text_muted)
                            .child("Folder is empty"),
                    )
                })
                .when(!rows.is_empty(), |el| {
                    el.child(
                        gpui::uniform_list(
                            "sidebar-tree-scroll",
                            rows.len(),
                            cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                                let pal = &colors;
                                range
                                    .filter_map(|idx| {
                                        let row = v.file_tree.rows.get(idx)?;
                                        let is_active =
                                            active_file.as_ref().is_some_and(|f| f == &row.path);
                                        Some(render_row(row, idx, is_active, pal, cx))
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .size_full()
                        .track_scroll(&view.sidebar_scroll),
                    )
                }),
        )
        // Subtle keyboard shortcut footer
        .child(
            div()
                .px_3()
                .py(px(7.0))
                .border_t_1()
                .border_color(pal.border_subtle)
                .text_size(px(11.5))
                .text_color(pal.text_muted)
                .truncate()
                .child("⌘B Tree · ⌘1–4 Width · ⌘⇧T Theme"),
        )
        // Drag handle on the right edge: drag to resize, double-click to reset
        .child(
            div()
                .id("sidebar-resize-handle")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-1.0))
                .w(px(7.0))
                .flex()
                .justify_end()
                .cursor(CursorStyle::ResizeLeftRight)
                .group("sidebar-resize")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count == 2 {
                            this.sidebar_resize = None;
                            this.sidebar_width = clamp_width(
                                DEFAULT_WIDTH,
                                f32::from(window.viewport_size().width),
                            );
                        } else {
                            this.sidebar_resize = Some(SidebarResize {
                                start_x: f32::from(event.position.x),
                                start_width: this.sidebar_width,
                            });
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(2.0))
                        .h_full()
                        .when(resizing, |el| el.bg(pal.active_accent))
                        .group_hover("sidebar-resize", |s| s.bg(pal.border_strong)),
                ),
        )
}

fn render_row(
    row: &crate::file_tree::FlatTreeRow,
    idx: usize,
    is_active: bool,
    pal: &ThemePalette,
    cx: &mut Context<ViewerView>,
) -> gpui::AnyElement {
    let row_path = row.path.clone();
    let row_kind = row.kind;
    let is_dir = row.kind == FileKind::Directory;
    let indent = 6.0 + (row.depth as f32) * 14.0;
    let icon: gpui::AnyElement =
        match file_icons::row_icon(&row.path, row.kind, row.is_expanded, pal) {
            file_icons::RowIcon::Mono(data, tint) => gpui::svg()
                .data(data)
                .flex_none()
                .size(px(16.0))
                .text_color(tint)
                .into_any_element(),
            file_icons::RowIcon::Language(image) => gpui::img(image)
                .flex_none()
                .size(px(16.0))
                .into_any_element(),
        };
    let name_color = match row.kind {
        _ if is_active => pal.text_heading,
        FileKind::Directory => pal.text_heading,
        FileKind::Other => pal.text_secondary,
        _ => pal.text_primary,
    };

    div()
        .h(px(29.))
        .id(SharedString::from(format!("tree-row-{idx}")))
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .w_full()
        .pl(px(indent))
        .pr(px(8.0))
        .py(px(4.5))
        .rounded(px(5.0))
        .bg(if is_active {
            pal.surface_active
        } else {
            gpui::transparent_black()
        })
        .border_l_2()
        .border_color(if is_active {
            pal.active_accent
        } else {
            gpui::transparent_black()
        })
        .hover(|s| {
            if is_active {
                s
            } else {
                s.bg(pal.surface_hover)
            }
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            if row_kind == FileKind::Directory {
                this.file_tree.toggle_dir(&row_path);
                this.sync_watches();
                cx.notify();
            } else {
                this.open_path(row_path.clone(), false, window, cx);
            }
        }))
        // Disclosure chevron column (empty for files, so icons line up)
        .child(
            div()
                .w(px(10.0))
                .flex_none()
                .text_size(px(10.0))
                .text_color(pal.text_muted)
                .when(is_dir, |el| el.child(if row.is_expanded { "▾" } else { "▸" })),
        )
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.5))
                .text_color(name_color)
                .font_weight(if is_active || is_dir {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .truncate()
                .child(row.name.clone()),
        )
        .into_any_element()
}

fn shorten_home(path: &std::path::Path) -> String {
    let s = path.to_string_lossy().to_string();
    if let Ok(home) = std::env::var("HOME") {
        if let Some(rest) = s.strip_prefix(&home) {
            return format!("~{rest}");
        }
    }
    s
}
