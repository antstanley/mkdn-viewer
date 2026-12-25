use gpui::{Context, WindowControlArea, div, prelude::*, px};

use crate::theme::{ContentWidth, ThemeMode, ThemePalette};
use crate::ui::{ActiveDocument, ViewerView};

pub fn render_toolbar(
    view: &ViewerView,
    pal: &ThemePalette,
    cx: &mut Context<ViewerView>,
) -> impl IntoElement {
    let file_title = match &view.active_file {
        Some(path) => path
            .strip_prefix(&view.file_tree.root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string(),
        None => view
            .file_tree
            .root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "No file selected".to_string()),
    };

    let stats_badge = match &view.document {
        ActiveDocument::Markdown { parsed, .. } => {
            let mins = ((parsed.word_count as f32) / 220.0).ceil().max(1.0) as usize;
            Some(format!("{} words · {} min", parsed.word_count, mins))
        }
        ActiveDocument::Svg { .. } => Some("SVG Vector".to_string()),
        ActiveDocument::Html { .. } => Some("HTML".to_string()),
        ActiveDocument::Image { .. } => Some("Image".to_string()),
        ActiveDocument::Video { .. } => Some("Video".to_string()),
        _ => None,
    };

    let sidebar_open = view.sidebar_open;
    let active_width = view.content_width;
    let theme_mode = view.theme_mode;
    let has_raw_view = view.has_raw_view();
    let show_raw = view.show_raw;
    let can_copy = view.can_copy();
    let has_selection = view.has_selection();
    let copied = view
        .copied_block
        .as_ref()
        .is_some_and(|(id, _)| id == crate::ui::TOOLBAR_COPY_ID);

    div()
        .id("top-toolbar")
        .window_control_area(WindowControlArea::Drag)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(42.0))
        .w_full()
        .pl(px(80.0)) // Clear native macOS traffic light buttons
        .pr(px(14.0))
        .bg(pal.toolbar_bg)
        .border_b_1()
        .border_color(pal.border)
        .text_xs()
        // Left cluster: Sidebar toggle + Open + File breadcrumb
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w(px(0.0))
                .child(
                    div()
                        .id("btn-toggle-sidebar")
                        .cursor_pointer()
                        .px_2()
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if sidebar_open { pal.border_strong } else { pal.border })
                        .bg(if sidebar_open { pal.surface_active } else { pal.surface_card })
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_color(pal.text_heading)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_open = !this.sidebar_open;
                            cx.notify();
                        }))
                        .child(if sidebar_open { "◧ Hide Tree" } else { "◧ Files" }),
                )
                .child(
                    div()
                        .id("btn-open-file")
                        .cursor_pointer()
                        .px_2()
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.surface_card)
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_color(pal.text_secondary)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.prompt_open_file_or_folder(window, cx);
                        }))
                        .child("Open…"),
                )
                .child(
                    div()
                        .ml_2()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_color(pal.text_heading)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .truncate()
                                .child(file_title),
                        )
                        .when_some(stats_badge, |el, badge| {
                            el.child(
                                div()
                                    .text_color(pal.text_muted)
                                    .text_size(px(11.0))
                                    .child(badge),
                            )
                        }),
                ),
        )
        // Right cluster: Rendered/Raw toggle + Width segmented control + Theme toggle
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                // Rendered | Raw toggle pill (⌘E)
                .when(has_raw_view, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(pal.sidebar_bg)
                            .border_1()
                            .border_color(pal.border)
                            .child(
                                div()
                                    .id("btn-view-rendered")
                                    .cursor_pointer()
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(px(4.0))
                                    .bg(if !show_raw {
                                        pal.surface_card
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if !show_raw {
                                        pal.text_heading
                                    } else {
                                        pal.text_muted
                                    })
                                    .font_weight(if !show_raw {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .hover(|s| {
                                        if !show_raw {
                                            s
                                        } else {
                                            s.bg(pal.surface_hover).text_color(pal.text_primary)
                                        }
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.show_raw {
                                            this.show_raw = false;
                                            cx.notify();
                                        }
                                    }))
                                    .child("Preview"),
                            )
                            .child(
                                div()
                                    .id("btn-view-raw")
                                    .cursor_pointer()
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(px(4.0))
                                    .bg(if show_raw {
                                        pal.surface_card
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if show_raw {
                                        pal.text_heading
                                    } else {
                                        pal.text_muted
                                    })
                                    .font_weight(if show_raw {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .hover(|s| {
                                        if show_raw {
                                            s
                                        } else {
                                            s.bg(pal.surface_hover).text_color(pal.text_primary)
                                        }
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this.show_raw {
                                            this.show_raw = true;
                                            cx.notify();
                                        }
                                    }))
                                    .child("Raw"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(pal.sidebar_bg)
                            .border_1()
                            .border_color(pal.border)
                            .children(ContentWidth::ALL.into_iter().map(|w| {
                                let is_active = w == active_width;
                                div()
                                    .id(gpui::SharedString::from(format!("width-{}", w.short_label())))
                                    .cursor_pointer()
                                    .px(px(7.0))
                                    .py(px(2.5))
                                    .rounded(px(4.0))
                                    .bg(if is_active {
                                        pal.surface_card
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if is_active {
                                        pal.text_heading
                                    } else {
                                        pal.text_muted
                                    })
                                    .font_weight(if is_active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .hover(|s| {
                                        if is_active {
                                            s
                                        } else {
                                            s.bg(pal.surface_hover).text_color(pal.text_primary)
                                        }
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.content_width = w;
                                        cx.notify();
                                    }))
                                    .child(if w == ContentWidth::Full {
                                        "Full".to_string()
                                    } else {
                                        format!("{}ch", w.short_label())
                                    })
                            })),
                    )
                })
                // Copy: the selection, or the whole file when nothing is selected (⌘C)
                .when(can_copy, |el| {
                    el.child(
                        div()
                            .id("btn-copy")
                            .cursor_pointer()
                            .px(px(9.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(if copied {
                                pal.callout_tip.border
                            } else {
                                pal.border
                            })
                            .bg(if copied {
                                pal.callout_tip.bg
                            } else {
                                pal.surface_card
                            })
                            .hover(|s| s.bg(pal.surface_hover))
                            .text_color(if copied {
                                pal.callout_tip.title
                            } else {
                                pal.text_secondary
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_from_toolbar(cx);
                            }))
                            .child(if copied {
                                "Copied ✓"
                            } else if has_selection {
                                "Copy Selection"
                            } else {
                                "Copy"
                            }),
                    )
                })
                // Theme mode toggle (Paper & HB2 <-> Blackboard & Chalk)
                .child(
                    div()
                        .id("btn-toggle-theme")
                        .cursor_pointer()
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(pal.border_strong)
                        .bg(pal.surface_card)
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_color(pal.text_heading)
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.theme_mode = this.theme_mode.toggle();
                            this.ensure_svg_rendered_for_theme();
                            cx.notify();
                        }))
                        .child(match theme_mode {
                            ThemeMode::Light => "✎ Paper · HB2",
                            ThemeMode::Dark => "◐ Blackboard · Chalk",
                        }),
                ),
        )
}
