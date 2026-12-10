use gpui::{
    AnyElement, Context, FontWeight, InteractiveText, ObjectFit, SharedString, StyledText, div,
    img, prelude::*, px,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::file_tree::{FileKind, FileTree, classify_path};
use crate::highlight::highlight_code;
use crate::markdown::inline::{InlineNode, build_styled_text};
use crate::markdown::obsidian::CalloutKind;
use crate::markdown::{Block, FootnoteDef, TableAlign, TableData, parse_markdown};
use crate::mermaid::render_mermaid;
use crate::svg_render::{render_svg_bytes, render_svg_file};
use crate::theme::{CalloutColors, ThemePalette};
use crate::ui::ViewerView;

pub struct RenderCtx<'a> {
    pub pal: &'a ThemePalette,
    pub font_size: f32,
    pub max_media_width: f32,
    pub base_dir: Option<&'a Path>,
    pub file_tree: &'a FileTree,
    pub active_file: Option<&'a Path>,
    pub toggled_blocks: &'a HashSet<String>,
    pub copied_block_id: Option<&'a str>,
    pub visited_embeds: &'a HashSet<PathBuf>,
}

pub fn render_block(
    block: &Block,
    id_prefix: &str,
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    match block {
        Block::Heading { level, inlines, .. } => {
            let (scale, mt, pb, show_rule, double_rule) = match level {
                1 => (2.0, 8.0, 10.0, true, true),
                2 => (1.52, 20.0, 6.0, true, false),
                3 => (1.28, 16.0, 2.0, false, false),
                4 => (1.12, 12.0, 0.0, false, false),
                5 => (1.02, 10.0, 0.0, false, false),
                _ => (0.95, 8.0, 0.0, false, false),
            };
            let size = ctx.font_size * scale;
            let text_el = render_inlines(id_prefix, inlines, pal, cx);

            let mut container = div()
                .flex()
                .flex_col()
                .w_full()
                .mt(px(mt))
                .pb(px(pb))
                .font_family(pal.heading_font)
                .font_weight(FontWeight::BOLD)
                .text_size(px(size))
                .line_height(px(size * 1.28))
                .text_color(if *level == 6 {
                    pal.text_secondary
                } else {
                    pal.text_heading
                })
                .child(text_el);

            if show_rule {
                container = container
                    .border_b_1()
                    .border_color(if double_rule { pal.border_strong } else { pal.border });
                if double_rule {
                    // Subtle double notebook/chalk rule under H1
                    return div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .gap(px(2.5))
                        .child(container)
                        .child(div().w_full().h(px(1.0)).bg(pal.border_subtle))
                        .into_any_element();
                }
            }
            container.into_any_element()
        }

        Block::Paragraph(inlines) => div()
            .w_full()
            .child(render_inlines(id_prefix, inlines, pal, cx))
            .into_any_element(),

        Block::CodeBlock { language, code } => render_code_block_element(
            id_prefix,
            language.as_deref(),
            code,
            pal,
            ctx.font_size,
            ctx.copied_block_id,
            cx,
        ),

        Block::Mermaid { code } => render_mermaid_block(id_prefix, code, ctx, cx),

        Block::InlineSvg { svg, caption } => {
            render_inline_svg_block(id_prefix, svg, caption.as_deref(), ctx, cx)
        }

        Block::DisplayMath { pretty, .. } => div()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .px_5()
            .py_4()
            .rounded(px(8.0))
            .bg(pal.surface_card)
            .border_1()
            .border_color(pal.border)
            .font_family(pal.prose_font)
            .italic()
            .text_size(px(ctx.font_size * 1.15))
            .text_color(pal.text_heading)
            .child(pretty.clone())
            .into_any_element(),

        Block::BlockQuote(blocks) => div()
            .flex()
            .flex_col()
            .w_full()
            .gap_2()
            .pl_4()
            .pr_3()
            .py_2()
            .rounded_r(px(6.0))
            .bg(pal.blockquote_bg)
            .border_l_4()
            .border_color(pal.blockquote_bar)
            .text_color(pal.text_secondary)
            .italic()
            .children(blocks.iter().enumerate().map(|(i, b)| {
                render_block(b, &format!("{id_prefix}-q{i}"), ctx, cx)
            }))
            .into_any_element(),

        Block::Callout {
            kind,
            title,
            foldable,
            blocks,
        } => {
            let colors = callout_colors(*kind, pal);
            let toggle_key = format!("callout-{id_prefix}");
            let is_toggled = ctx.toggled_blocks.contains(&toggle_key);
            let is_open = match foldable {
                Some(default_open) => {
                    if is_toggled {
                        !*default_open
                    } else {
                        *default_open
                    }
                }
                None => true,
            };
            let is_foldable = foldable.is_some();

            let mut header = div()
                .id(SharedString::from(format!("callout-hdr-{id_prefix}")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(14.0))
                .py(px(9.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .text_color(colors.title)
                        .font_family(pal.ui_font)
                        .font_size_sm()
                        .font_weight(FontWeight::BOLD)
                        .child(kind.icon_glyph())
                        .child(title.clone()),
                );

            if is_foldable {
                let key_clone = toggle_key.clone();
                header = header
                    .cursor_pointer()
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.title)
                            .child(if is_open { "▾" } else { "▸" }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_block_key(key_clone.clone(), cx);
                    }));
            }

            div()
                .flex()
                .flex_row()
                .w_full()
                .rounded(px(8.0))
                .bg(colors.bg)
                .border_1()
                .border_color(pal.border_subtle)
                .overflow_hidden()
                .child(div().w(px(4.0)).flex_shrink_0().bg(colors.border))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(header)
                        .when(is_open && !blocks.is_empty(), |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .px(px(14.0))
                                    .pb(px(12.0))
                                    .text_color(pal.text_primary)
                                    .children(blocks.iter().enumerate().map(|(i, b)| {
                                        render_block(b, &format!("{id_prefix}-c{i}"), ctx, cx)
                                    })),
                            )
                        }),
                )
                .into_any_element()
        }

        Block::List {
            ordered,
            start,
            items,
        } => div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(6.0))
            .pl(px(6.0))
            .children(items.iter().enumerate().map(|(i, item)| {
                let marker: AnyElement = match item.checked {
                    Some(true) => div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(16.0))
                        .h(px(16.0))
                        .mt(px(4.0))
                        .rounded(px(4.0))
                        .bg(pal.checkbox_checked)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.canvas_bg)
                        .child("✓")
                        .into_any_element(),
                    Some(false) => div()
                        .w(px(16.0))
                        .h(px(16.0))
                        .mt(px(4.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(pal.border_strong)
                        .bg(pal.surface_card)
                        .into_any_element(),
                    None if *ordered => div()
                        .min_w(px(22.0))
                        .text_right()
                        .pr(px(2.0))
                        .font_family(pal.ui_font)
                        .text_size(px(ctx.font_size * 0.9))
                        .text_color(pal.text_muted)
                        .child(format!("{}.", start + i as u64))
                        .into_any_element(),
                    None => div()
                        .w(px(16.0))
                        .text_center()
                        .text_color(pal.text_muted)
                        .child("•")
                        .into_any_element(),
                };

                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(8.0))
                    .w_full()
                    .child(marker)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap(px(6.0))
                            .children(item.blocks.iter().enumerate().map(|(bi, b)| {
                                render_block(b, &format!("{id_prefix}-li{i}-{bi}"), ctx, cx)
                            })),
                    )
            }))
            .into_any_element(),

        Block::Table(table) => render_table(id_prefix, table, pal, ctx.font_size, cx),

        Block::Image { src, alt, title } => {
            render_image_block(id_prefix, src, alt, title, ctx, cx)
        }

        Block::ObsidianEmbed { target, alias } => {
            render_obsidian_embed(id_prefix, target, alias.as_deref(), ctx, cx)
        }

        Block::Details {
            summary,
            body_blocks,
        } => {
            let toggle_key = format!("details-{id_prefix}");
            let is_open = ctx.toggled_blocks.contains(&toggle_key);
            let key_clone = toggle_key.clone();

            div()
                .flex()
                .flex_col()
                .w_full()
                .rounded(px(8.0))
                .bg(pal.surface_card)
                .border_1()
                .border_color(pal.border)
                .overflow_hidden()
                .child(
                    div()
                        .id(SharedString::from(format!("details-hdr-{id_prefix}")))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .hover(|s| s.bg(pal.surface_hover))
                        .font_family(pal.ui_font)
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_heading)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_block_key(key_clone.clone(), cx);
                        }))
                        .child(if is_open { "▾" } else { "▸" })
                        .child(summary.clone()),
                )
                .when(is_open, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(pal.border_subtle)
                            .children(body_blocks.iter().enumerate().map(|(i, b)| {
                                render_block(b, &format!("{id_prefix}-det{i}"), ctx, cx)
                            })),
                    )
                })
                .into_any_element()
        }

        Block::ThematicBreak => div()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .py_3()
            .child(div().w_full().h(px(1.5)).bg(pal.border))
            .into_any_element(),

        Block::HtmlFallback(text) => div()
            .w_full()
            .text_color(pal.text_secondary)
            .child(text.clone())
            .into_any_element(),
    }
}

pub fn render_code_block_element(
    id_prefix: &str,
    language: Option<&str>,
    code: &str,
    pal: &ThemePalette,
    font_size: f32,
    copied_block_id: Option<&str>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let highlighted = highlight_code(code, language, pal.mode);
    let lang_label = language
        .filter(|l| !l.trim().is_empty())
        .unwrap_or("text")
        .to_string();
    let code_font_size = (font_size * 0.84).clamp(11.5, 22.0);
    let line_h = code_font_size * 1.52;
    let is_copied = copied_block_id == Some(id_prefix);
    let copy_id = id_prefix.to_string();
    let copy_payload = code.to_string();
    let num_digits = highlighted.len().max(1).to_string().len().max(2);
    let gutter_w = (num_digits as f32 * code_font_size * 0.65) + 14.0;

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(px(0.0))
        .rounded(px(9.0))
        .bg(pal.surface_code)
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        // Header bar with language badge + Copy button
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py(px(6.0))
                .bg(pal.surface_code_header)
                .border_b_1()
                .border_color(pal.border_subtle)
                .font_family(pal.ui_font)
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_secondary)
                        .child(lang_label),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("copy-code-{id_prefix}")))
                        .cursor_pointer()
                        .px(px(8.0))
                        .py(px(2.5))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(if is_copied {
                            pal.callout_tip.border
                        } else {
                            pal.border
                        })
                        .bg(if is_copied {
                            pal.callout_tip.bg
                        } else {
                            pal.surface_card
                        })
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(11.0))
                        .text_color(if is_copied {
                            pal.callout_tip.title
                        } else {
                            pal.text_secondary
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_code(copy_id.clone(), copy_payload.clone(), cx);
                        }))
                        .child(if is_copied { "Copied ✓" } else { "Copy" }),
                ),
        )
        // Highlighted code lines with horizontal scroll
        .child(
            div()
                .id(SharedString::from(format!("code-scroll-{id_prefix}")))
                .w_full()
                .overflow_x_scroll()
                .py(px(10.0))
                .px(px(12.0))
                .font_family(pal.mono_font)
                .text_size(px(code_font_size))
                .line_height(px(line_h))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .children(highlighted.into_iter().enumerate().map(|(line_idx, line)| {
                            let st = if line.highlights.is_empty() {
                                StyledText::new(line.text)
                            } else {
                                StyledText::new(line.text).with_highlights(line.highlights)
                            };
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .child(
                                    div()
                                        .w(px(gutter_w))
                                        .flex_shrink_0()
                                        .pr(px(12.0))
                                        .text_right()
                                        .text_color(pal.text_muted)
                                        .child(format!("{}", line_idx + 1)),
                                )
                                .child(div().whitespace_nowrap().child(st))
                        })),
                ),
        )
        .into_any_element()
}

fn render_mermaid_block(
    id_prefix: &str,
    code: &str,
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let source_toggle_key = format!("mermaid-src-{id_prefix}");
    let show_source = ctx.toggled_blocks.contains(&source_toggle_key);
    let rendered = render_mermaid(code, pal.mode);
    let badge = rendered
        .as_ref()
        .map(|r| r.diagram_kind.clone())
        .unwrap_or_else(|_| crate::mermaid::detect_diagram_label(code));

    let toggle_key_clone = source_toggle_key.clone();

    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(10.0))
        .bg(pal.surface_card)
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py(px(6.0))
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
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_heading)
                                .child(format!("◈ {badge}")),
                        )
                        .when_some(rendered.as_ref().ok(), |el, r| {
                            el.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(pal.text_muted)
                                    .child(format!(
                                        "{:.0} × {:.0}",
                                        r.graphic.logical_width, r.graphic.logical_height
                                    )),
                            )
                        }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("mermaid-toggle-{id_prefix}")))
                        .cursor_pointer()
                        .px(px(8.0))
                        .py(px(2.5))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.surface_card)
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(11.0))
                        .text_color(pal.text_secondary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_block_key(toggle_key_clone.clone(), cx);
                        }))
                        .child(if show_source { "Diagram" } else { "Source" }),
                ),
        )
        .child(if show_source {
            render_code_block_element(
                &format!("{id_prefix}-mmd"),
                Some("mermaid"),
                code,
                pal,
                ctx.font_size,
                ctx.copied_block_id,
                cx,
            )
        } else {
            match rendered {
                Ok(mmd) => {
                    let max_w = (ctx.max_media_width - 36.0).max(240.0);
                    let w = mmd.graphic.logical_width.min(max_w);
                    let h = mmd.graphic.logical_height * (w / mmd.graphic.logical_width.max(1.0));
                    div()
                        .id(SharedString::from(format!("mermaid-scroll-{id_prefix}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .p_4()
                        .overflow_x_scroll()
                        .child(
                            img(mmd.graphic.image.clone())
                                .w(px(w))
                                .h(px(h))
                                .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element()
                }
                Err(err) => div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .font_family(pal.ui_font)
                            .text_xs()
                            .text_color(pal.callout_danger.title)
                            .child(format!("Could not render Mermaid diagram: {err}")),
                    )
                    .child(render_code_block_element(
                        &format!("{id_prefix}-mmd-err"),
                        Some("mermaid"),
                        code,
                        pal,
                        ctx.font_size,
                        ctx.copied_block_id,
                        cx,
                    ))
                    .into_any_element(),
            }
        })
        .into_any_element()
}

fn render_inline_svg_block(
    id_prefix: &str,
    svg: &str,
    caption: Option<&str>,
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let source_toggle_key = format!("svg-src-{id_prefix}");
    let show_source = ctx.toggled_blocks.contains(&source_toggle_key);
    let rendered = render_svg_bytes(svg.as_bytes(), pal.mode, ctx.base_dir);
    let key_clone = source_toggle_key.clone();

    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(10.0))
        .bg(pal.surface_card)
        .border_1()
        .border_color(pal.border)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py(px(5.5))
                .bg(pal.surface_code_header)
                .border_b_1()
                .border_color(pal.border_subtle)
                .font_family(pal.ui_font)
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_secondary)
                        .child(caption.unwrap_or("◇ Inline SVG").to_string()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("svg-toggle-{id_prefix}")))
                        .cursor_pointer()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.surface_card)
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px(11.0))
                        .text_color(pal.text_secondary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_block_key(key_clone.clone(), cx);
                        }))
                        .child(if show_source { "Render" } else { "XML" }),
                ),
        )
        .child(if show_source {
            render_code_block_element(
                &format!("{id_prefix}-svgxml"),
                Some("xml"),
                svg,
                pal,
                ctx.font_size,
                ctx.copied_block_id,
                cx,
            )
        } else {
            match rendered {
                Ok(graphic) => {
                    let max_w = (ctx.max_media_width - 36.0).max(200.0);
                    let w = graphic.logical_width.min(max_w);
                    let h = graphic.logical_height * (w / graphic.logical_width.max(1.0));
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .p_4()
                        .child(
                            img(graphic.image.clone())
                                .w(px(w))
                                .h(px(h))
                                .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element()
                }
                Err(err) => div()
                    .p_3()
                    .text_xs()
                    .text_color(pal.callout_danger.title)
                    .child(format!("SVG error: {err}"))
                    .into_any_element(),
            }
        })
        .into_any_element()
}

fn render_image_block(
    id_prefix: &str,
    src: &str,
    alt: &str,
    title: &str,
    ctx: &RenderCtx<'_>,
    _cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let is_remote = src.starts_with("http://") || src.starts_with("https://");
    let resolved_path: Option<PathBuf> = if !is_remote {
        let decoded = src.replace("%20", " ");
        let p = PathBuf::from(&decoded);
        if p.is_absolute() && p.exists() {
            Some(p)
        } else {
            ctx.base_dir
                .map(|d| d.join(&decoded))
                .filter(|c| c.exists())
                .or_else(|| {
                    let from_root = ctx.file_tree.root.join(&decoded);
                    from_root.exists().then_some(from_root)
                })
        }
    } else {
        None
    };

    let caption_text = if !title.is_empty() {
        Some(title.to_string())
    } else if !alt.is_empty() {
        Some(alt.to_string())
    } else {
        None
    };

    // Full local SVG rendering via resvg!
    if let Some(ref local) = resolved_path {
        if classify_path(local) == FileKind::Svg {
            return match render_svg_file(local, pal.mode) {
                Ok(graphic) => {
                    let max_w = (ctx.max_media_width - 36.0).max(200.0);
                    let w = graphic.logical_width.min(max_w);
                    let h = graphic.logical_height * (w / graphic.logical_width.max(1.0));
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .w_full()
                        .gap_2()
                        .p_4()
                        .rounded(px(10.0))
                        .bg(pal.surface_card)
                        .border_1()
                        .border_color(pal.border)
                        .child(
                            img(graphic.image.clone())
                                .w(px(w))
                                .h(px(h))
                                .object_fit(ObjectFit::Contain),
                        )
                        .when_some(caption_text, |el, cap| {
                            el.child(
                                div()
                                    .font_family(pal.ui_font)
                                    .text_xs()
                                    .text_color(pal.text_muted)
                                    .child(cap),
                            )
                        })
                        .into_any_element()
                }
                Err(err) => div()
                    .p_3()
                    .rounded(px(8.0))
                    .bg(pal.callout_danger.bg)
                    .text_xs()
                    .text_color(pal.callout_danger.title)
                    .child(format!("Could not render SVG `{src}`: {err}"))
                    .into_any_element(),
            };
        }
    }

    // Raster local image or remote URL
    let image_el: AnyElement = if let Some(local) = resolved_path {
        img(local)
            .max_w_full()
            .max_h(px(560.0))
            .rounded(px(6.0))
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else if is_remote {
        img(SharedString::from(src.to_string()))
            .max_w_full()
            .max_h(px(560.0))
            .rounded(px(6.0))
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("missing-img-{id_prefix}")))
            .px_4()
            .py_3()
            .rounded(px(6.0))
            .bg(pal.surface_code)
            .border_1()
            .border_color(pal.border)
            .font_family(pal.ui_font)
            .text_xs()
            .text_color(pal.text_muted)
            .child(format!("Image not found: {src}"))
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .gap_2()
        .p_3()
        .rounded(px(10.0))
        .bg(pal.surface_card)
        .border_1()
        .border_color(pal.border_subtle)
        .child(image_el)
        .when_some(caption_text, |el, cap| {
            el.child(
                div()
                    .font_family(pal.ui_font)
                    .text_xs()
                    .text_color(pal.text_muted)
                    .child(cap),
            )
        })
        .into_any_element()
}

fn render_obsidian_embed(
    id_prefix: &str,
    target: &str,
    alias: Option<&str>,
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let resolved = ctx.file_tree.resolve_wikilink(target, ctx.active_file);

    let Some(path) = resolved else {
        return div()
            .px_3()
            .py_2()
            .rounded(px(7.0))
            .bg(pal.surface_card)
            .border_1()
            .border_color(pal.border)
            .font_family(pal.ui_font)
            .text_xs()
            .text_color(pal.text_muted)
            .child(format!("Unresolved embed: ![[{target}]]"))
            .into_any_element();
    };

    match classify_path(&path) {
        FileKind::Svg | FileKind::Image => render_image_block(
            id_prefix,
            &path.to_string_lossy(),
            alias.unwrap_or(target),
            "",
            ctx,
            cx,
        ),
        FileKind::Markdown => {
            if ctx.visited_embeds.contains(&path) || ctx.visited_embeds.len() > 4 {
                return div()
                    .px_3()
                    .py_2()
                    .rounded(px(7.0))
                    .bg(pal.surface_card)
                    .border_1()
                    .border_color(pal.border)
                    .text_xs()
                    .text_color(pal.text_muted)
                    .child(format!("Embedded note (cycle skipped): {target}"))
                    .into_any_element();
            }

            let raw = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(_) => return div().into_any_element(),
            };
            let parsed = parse_markdown(&raw);
            let mut next_visited = ctx.visited_embeds.clone();
            next_visited.insert(path.clone());
            let sub_ctx = RenderCtx {
                base_dir: path.parent(),
                active_file: Some(&path),
                visited_embeds: &next_visited,
                max_media_width: (ctx.max_media_width - 32.0).max(200.0),
                ..*ctx
            };
            let open_path = path.clone();
            let header_label = alias.unwrap_or(target).to_string();

            div()
                .flex()
                .flex_row()
                .w_full()
                .rounded(px(9.0))
                .bg(pal.surface_card)
                .border_1()
                .border_color(pal.border)
                .overflow_hidden()
                .child(div().w(px(4.0)).flex_shrink_0().bg(pal.text_wikilink))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("embed-open-{id_prefix}")))
                                .cursor_pointer()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px_3()
                                .py(px(6.0))
                                .bg(pal.surface_code_header)
                                .border_b_1()
                                .border_color(pal.border_subtle)
                                .hover(|s| s.bg(pal.surface_hover))
                                .font_family(pal.ui_font)
                                .text_xs()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_path(open_path.clone(), false, window, cx);
                                }))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.text_wikilink)
                                        .child(format!("↳ {header_label}")),
                                )
                                .child(div().text_color(pal.text_muted).child("Open note →")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .p_4()
                                .children(parsed.blocks.iter().enumerate().map(|(i, b)| {
                                    render_block(b, &format!("{id_prefix}-emb{i}"), &sub_ctx, cx)
                                })),
                        ),
                )
                .into_any_element()
        }
        _ => div()
            .px_3()
            .py_2()
            .rounded(px(6.0))
            .bg(pal.surface_card)
            .text_xs()
            .text_color(pal.text_muted)
            .child(format!("Embedded file: {}", path.display()))
            .into_any_element(),
    }
}

fn render_table(
    id_prefix: &str,
    table: &TableData,
    pal: &ThemePalette,
    font_size: f32,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let col_count = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);
    let cell_font = (font_size * 0.92).max(12.0);

    let align_of = |col: usize| table.alignments.get(col).copied().unwrap_or(TableAlign::None);

    let make_cell = |cell_id: String,
                     inlines: &[InlineNode],
                     align: TableAlign,
                     is_header: bool,
                     is_last_col: bool,
                     cx: &mut Context<ViewerView>| {
        let mut cell = div()
            .flex()
            .flex_1()
            .min_w(px(90.0))
            .px_3()
            .py(px(8.0))
            .text_size(px(cell_font))
            .line_height(px(cell_font * 1.45));

        if !is_last_col {
            cell = cell.border_r_1().border_color(pal.border_subtle);
        }
        cell = match align {
            TableAlign::Center => cell.justify_center(),
            TableAlign::Right => cell.justify_end(),
            TableAlign::Left | TableAlign::None => cell.justify_start(),
        };
        if is_header {
            cell = cell
                .font_weight(FontWeight::BOLD)
                .text_color(pal.text_heading);
        }
        cell.child(render_inlines(&cell_id, inlines, pal, cx))
    };

    div()
        .id(SharedString::from(format!("table-wrap-{id_prefix}")))
        .w_full()
        .overflow_x_scroll()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.border)
        .bg(pal.surface_card)
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                // Header row
                .when(!table.headers.is_empty(), |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .w_full()
                            .bg(pal.surface_table_header)
                            .border_b_1()
                            .border_color(pal.border)
                            .children((0..col_count).map(|c| {
                                let inlines = table
                                    .headers
                                    .get(c)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[]);
                                make_cell(
                                    format!("{id_prefix}-th{c}"),
                                    inlines,
                                    align_of(c),
                                    true,
                                    c + 1 == col_count,
                                    cx,
                                )
                            })),
                    )
                })
                // Body rows
                .children(table.rows.iter().enumerate().map(|(r_idx, row)| {
                    let is_last = r_idx + 1 == table.rows.len();
                    let mut row_div = div()
                        .flex()
                        .flex_row()
                        .w_full()
                        .bg(if r_idx % 2 == 1 {
                            pal.surface_table_stripe
                        } else {
                            pal.surface_card
                        });
                    if !is_last {
                        row_div = row_div.border_b_1().border_color(pal.border_subtle);
                    }
                    row_div.children((0..col_count).map(|c| {
                        let inlines = row.get(c).map(Vec::as_slice).unwrap_or(&[]);
                        make_cell(
                            format!("{id_prefix}-r{r_idx}c{c}"),
                            inlines,
                            align_of(c),
                            false,
                            c + 1 == col_count,
                            cx,
                        )
                    }))
                })),
        )
        .into_any_element()
}

pub fn render_footnotes(
    footnotes: &[FootnoteDef],
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let fn_ctx = RenderCtx {
        font_size: (ctx.font_size * 0.88).max(12.0),
        ..*ctx
    };

    div()
        .flex()
        .flex_col()
        .w_full()
        .mt_6()
        .pt_4()
        .border_t_1()
        .border_color(pal.border)
        .gap_2()
        .child(
            div()
                .font_family(pal.ui_font)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text_muted)
                .child("Footnotes"),
        )
        .children(footnotes.iter().enumerate().map(|(i, f)| {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2()
                .text_size(px(fn_ctx.font_size))
                .text_color(pal.text_secondary)
                .child(
                    div()
                        .font_family(pal.mono_font)
                        .text_xs()
                        .text_color(pal.text_link)
                        .pt(px(2.0))
                        .child(format!("[{}]", f.label)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap_1()
                        .children(f.blocks.iter().enumerate().map(|(bi, b)| {
                            render_block(b, &format!("fn-{i}-{bi}"), &fn_ctx, cx)
                        })),
                )
        }))
        .into_any_element()
}

fn render_inlines(
    id_prefix: &str,
    inlines: &[InlineNode],
    pal: &ThemePalette,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let built = build_styled_text(inlines, pal);
    if built.text.is_empty() {
        return div().into_any_element();
    }

    if built.links.is_empty() {
        return built.into_styled_text().into_any_element();
    }

    let ranges: Vec<_> = built.links.iter().map(|l| l.range.clone()).collect();
    let targets: Vec<_> = built.links.iter().map(|l| l.target.clone()).collect();
    let styled = built.into_styled_text();
    let entity = cx.entity().downgrade();

    InteractiveText::new(SharedString::from(format!("itxt-{id_prefix}")), styled)
        .on_click(ranges, move |range_ix, window, cx| {
            if let Some(target) = targets.get(range_ix).cloned() {
                let _ = entity.update(cx, |view, cx| {
                    view.navigate_link(target, window, cx);
                });
            }
        })
        .into_any_element()
}

fn callout_colors(kind: CalloutKind, pal: &ThemePalette) -> CalloutColors {
    match kind {
        CalloutKind::Note | CalloutKind::Info | CalloutKind::Todo => pal.callout_note,
        CalloutKind::Tip | CalloutKind::Success => pal.callout_tip,
        CalloutKind::Warning | CalloutKind::Caution | CalloutKind::Question => pal.callout_warning,
        CalloutKind::Danger | CalloutKind::Failure | CalloutKind::Bug => pal.callout_danger,
        CalloutKind::Quote | CalloutKind::Abstract | CalloutKind::Important | CalloutKind::Example => {
            pal.callout_quote
        }
    }
}

trait FontSizeExt: Styled {
    fn font_size_sm(self) -> Self {
        self.text_size(px(13.0))
    }
}

impl<T: Styled> FontSizeExt for T {}
