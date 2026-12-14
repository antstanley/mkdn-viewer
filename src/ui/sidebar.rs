use gpui::{Context, FontWeight, SharedString, div, prelude::*, px};

use crate::file_tree::FileKind;
use crate::theme::ThemePalette;
use crate::ui::ViewerView;

pub const WIDTH: f32 = 268.0;

pub fn render_sidebar(
    view: &ViewerView,
    pal: &ThemePalette,
    cx: &mut Context<ViewerView>,
) -> impl IntoElement {
    let rows = view.file_tree.flatten();
    let root_name = view
        .file_tree
        .root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| view.file_tree.root.to_string_lossy().to_string());
    let root_path_display = shorten_home(&view.file_tree.root);
    let active_file = view.active_file.clone();
    let show_hidden = view.file_tree.show_hidden;

    div()
        .id("file-tree-sidebar")
        .flex()
        .flex_col()
        .w(px(WIDTH))
        .min_w(px(220.0))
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
                .id("sidebar-tree-scroll")
                .track_scroll(&view.sidebar_scroll)
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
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
                .children(rows.into_iter().enumerate().map(|(idx, row)| {
                    let is_active = active_file.as_ref().is_some_and(|f| f == &row.path);
                    let row_path = row.path.clone();
                    let row_kind = row.kind;
                    let indent = 8.0 + (row.depth as f32) * 14.0;

                    let (prefix_glyph, glyph_color, name_color) = match row.kind {
                        FileKind::Directory => (
                            if row.is_expanded { "▾" } else { "▸" },
                            pal.text_muted,
                            pal.text_heading,
                        ),
                        FileKind::Markdown => (
                            "✎",
                            if is_active { pal.text_heading } else { pal.text_link },
                            if is_active { pal.text_heading } else { pal.text_primary },
                        ),
                        FileKind::Svg => (
                            "◇",
                            pal.text_wikilink,
                            if is_active { pal.text_heading } else { pal.text_primary },
                        ),
                        FileKind::Image => ("▣", pal.text_secondary, pal.text_secondary),
                        FileKind::Video => (
                            "▶",
                            pal.text_link,
                            if is_active { pal.text_heading } else { pal.text_primary },
                        ),
                        FileKind::Table => ("▦", pal.text_link, pal.text_secondary),
                        FileKind::Other => ("·", pal.text_muted, pal.text_muted),
                    };

                    let badge = match row.kind {
                        FileKind::Svg => Some("SVG"),
                        FileKind::Video => Some("VID"),
                        _ => None,
                    };

                    div()
                        .id(SharedString::from(format!("tree-row-{idx}")))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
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
                                cx.notify();
                            } else {
                                this.open_path(row_path.clone(), false, window, cx);
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .w(px(12.0))
                                        .text_xs()
                                        .text_color(glyph_color)
                                        .child(prefix_glyph),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .text_color(name_color)
                                        .font_weight(if is_active || row.kind == FileKind::Directory {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .truncate()
                                        .child(row.name),
                                ),
                        )
                        .when_some(badge, |el, b| {
                            el.child(
                                div()
                                    .px(px(4.0))
                                    .py(px(1.0))
                                    .rounded(px(3.0))
                                    .bg(pal.bg_tag)
                                    .text_size(px(9.5))
                                    .text_color(pal.text_tag)
                                    .child(b),
                            )
                        })
                })),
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
                .child("⌘B Tree · ⌘1–4 Width · ⌘⇧T Theme"),
        )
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
