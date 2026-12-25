use gpui::{
    AnyElement, Context, FontWeight, InteractiveText, ObjectFit, SharedString, div,
    img, prelude::*, px, relative,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::file_tree::{FileKind, FileTree, classify_path};
use crate::highlight::{highlight_code, HighlightedLine};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use crate::markdown::ParsedDocument;
use super::html::HtmlCache;
use super::selection::{self, Sep};
use super::styled::build_styled_text;
use crate::theme::ThemeMode;
use crate::markdown::inline::{InlineNode, plain_text};
use crate::markdown::obsidian::CalloutKind;
use crate::markdown::{Block, FootnoteDef, TableAlign, TableData, parse_markdown};
use crate::mermaid::render_mermaid;
use crate::svg_render::{render_svg_bytes, render_svg_file};
use crate::theme::{CalloutColors, ThemePalette, TypeScale};
use crate::ui::ViewerView;
use crate::ui::diagram::{
    DiagramViewportState, render_zoom_controls, render_zoomable_svg_canvas,
    resolve_effective_viewport,
};
use crate::ui::video_player::{
    VideoBlockOptions, render_video_card, render_video_embed_card, resolve_video_poster,
    resolve_video_source,
};
use crate::video::{InlineVideoPlayer, VideoSource};

pub(super) struct Code {
    pub(super) raw: Arc<str>,
    language: Option<String>,
    mode: ThemeMode,
    lines: Vec<HighlightedLine>,
    widest: Option<usize>,
}

impl Code {
    pub(super) fn prepare(raw: Arc<str>, lang: Option<&str>, mode: ThemeMode) -> Self {
        let lines = highlight_code(&raw, lang, mode);
        let widest = lines
            .iter()
            .enumerate()
            .max_by_key(|(_, line)| line.text.len())
            .map(|(i, _)| i);
        Self {
            raw,
            language: lang.map(str::to_owned),
            mode,
            lines,
            widest,
        }
    }
}

#[derive(Default)]
pub(super) struct DocumentCache {
    code: RefCell<HashMap<String, Rc<Code>>>,
    notes: RefCell<HashMap<PathBuf, Rc<ParsedDocument>>>,
    links: RefCell<HashMap<(PathBuf, String), Option<PathBuf>>>,
    pub(super) html: Rc<HtmlCache>,
}

impl DocumentCache {
    pub(super) fn clear_embeds(&self) {
        self.notes.borrow_mut().clear();
        self.links.borrow_mut().clear();
    }

    pub(super) fn insert_source(&self, code: Code) {
        self.code
            .borrow_mut()
            .insert("plain-text-file".into(), Rc::new(code));
    }

    fn code(&self, id: &str, raw: &str, lang: Option<&str>, mode: ThemeMode) -> Rc<Code> {
        let mut cache = self.code.borrow_mut();
        if let Some(code) = cache.get(id)
            && code.mode == mode
            && code.language.as_deref() == lang
            && (std::ptr::eq(code.raw.as_ref(), raw) || code.raw.as_ref() == raw)
        {
            return code.clone();
        }
        let code = Rc::new(Code::prepare(Arc::from(raw), lang, mode));
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(id.to_owned(), code.clone());
        code
    }
}

pub struct RenderCtx<'a> {
    pub pal: &'a ThemePalette,
    pub(super) cache: &'a DocumentCache,
    pub scale: TypeScale,
    /// True when rendering blocks inside lists, callouts, blockquotes, details, or footnotes
    /// so inner margins stay compact and never create lopsided bottom gaps.
    pub nested: bool,
    pub max_media_width: f32,
    pub base_dir: Option<&'a Path>,
    pub file_tree: &'a FileTree,
    pub active_file: Option<&'a Path>,
    pub toggled_blocks: &'a HashSet<String>,
    pub diagram_states: &'a HashMap<String, DiagramViewportState>,
    pub active_drag_id: Option<&'a str>,
    pub video_players: &'a HashMap<String, InlineVideoPlayer>,
    pub copied_block_id: Option<&'a str>,
    pub visited_embeds: &'a HashSet<PathBuf>,
}

impl<'a> RenderCtx<'a> {
    fn as_nested(&self) -> Self {
        Self {
            nested: true,
            ..*self
        }
    }
}

pub fn render_block(
    block: &Block,
    id_prefix: &str,
    is_first: bool,
    is_last: bool,
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    render_block_chunk(block, id_prefix, is_first, is_last, None, ctx, cx)
}

pub(super) const LIST_CHUNK: usize = 16;

pub(super) fn render_block_chunk(
    block: &Block,
    id_prefix: &str,
    is_first: bool,
    is_last: bool,
    list_start: Option<usize>,
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let sc = ctx.scale;

    match block {
        Block::Heading { level, inlines, .. } => {
            let (size, lh, raw_mt, mb) = sc.heading(*level);
            let mt = if is_first { 0.0 } else { raw_mt };
            let (pb, show_rule, double_rule) = match level {
                1 => (sc.base * 0.65, true, true),
                2 => (sc.base * 0.42, true, false),
                _ => (0.0, false, false),
            };
            let weight = match level {
                1..=3 => FontWeight::BOLD,
                _ => FontWeight::SEMIBOLD,
            };
            let text_el = render_inlines(id_prefix, inlines, pal, Sep::Block, cx);

            let mut heading = div()
                .flex()
                .flex_col()
                .w_full()
                .mt(px(mt))
                .pb(px(pb))
                .font_family(pal.heading_font)
                .font_weight(weight)
                .text_size(px(size))
                .line_height(px(lh))
                .text_color(if *level == 6 {
                    pal.text_secondary
                } else {
                    pal.text_heading
                })
                .child(text_el);

            if show_rule {
                heading = heading
                    .border_b_1()
                    .border_color(if double_rule { pal.border_strong } else { pal.border });
                if double_rule {
                    return div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .mb(px(mb))
                        .gap(px(2.5))
                        .child(heading)
                        .child(div().w_full().h(px(1.0)).bg(pal.border_subtle))
                        .into_any_element();
                }
            }
            heading.mb(px(mb)).into_any_element()
        }

        Block::Paragraph(inlines) => {
            let mb = if ctx.nested {
                if is_last { 0.0 } else { sc.paragraph_gap * 0.6 }
            } else {
                sc.paragraph_gap
            };
            div()
                .w_full()
                .mb(px(mb))
                .line_height(px(sc.body_lh))
                .child(render_inlines(
                    id_prefix,
                    inlines,
                    pal,
                    if ctx.nested { Sep::Line } else { Sep::Block },
                    cx,
                ))
                .into_any_element()
        }

        Block::CodeBlock { language, code } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_code_block_element(
                    id_prefix,
                    language.as_deref(),
                    code,
                    pal,
                    sc,
                    ctx.copied_block_id,
                    ctx.cache,
                    cx,
                ))
                .into_any_element()
        }

        Block::Mermaid { code } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_mermaid_block(id_prefix, code, ctx, cx))
                .into_any_element()
        }

        Block::InlineSvg { svg, caption } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_inline_svg_block(
                    id_prefix,
                    svg,
                    caption.as_deref(),
                    ctx,
                    cx,
                ))
                .into_any_element()
        }

        Block::DisplayMath { pretty, .. } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .flex()
                .items_center()
                .justify_center()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .px_5()
                .py_4()
                .rounded(px(8.0))
                .bg(pal.surface_card)
                .border_1()
                .border_color(pal.border)
                .font_family(pal.prose_font)
                .italic()
                .text_size(px(sc.base * 1.12))
                .line_height(px(sc.base * 1.12 * 1.45))
                .text_color(pal.text_heading)
                .child(plain_selectable(pretty.clone(), Sep::Block))
                .into_any_element()
        }

        Block::BlockQuote(blocks) => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            let nested = ctx.as_nested();
            let count = blocks.len();
            div()
                .flex()
                .flex_col()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .pl_4()
                .pr_4()
                .py_3()
                .rounded_r(px(6.0))
                .bg(pal.blockquote_bg)
                .border_l_4()
                .border_color(pal.blockquote_bar)
                .text_color(pal.text_secondary)
                .italic()
                .children(blocks.iter().enumerate().map(|(i, b)| {
                    render_block(
                        b,
                        &format!("{id_prefix}-q{i}"),
                        i == 0,
                        i + 1 == count,
                        &nested,
                        cx,
                    )
                }))
                .into_any_element()
        }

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
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            let nested = ctx.as_nested();
            let count = blocks.len();

            let mut header = div()
                .id(SharedString::from(format!("callout-hdr-{id_prefix}")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .py(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .text_color(colors.title)
                        .font_family(pal.ui_font)
                        .text_size(px(sc.sm))
                        .line_height(px(sc.sm_lh))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(kind.icon_glyph())
                        .child(title.clone()),
                );

            if is_foldable {
                let key_clone = toggle_key.clone();
                header = header
                    .cursor_pointer()
                    .child(
                        div()
                            .text_size(px(sc.sm))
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
                .mt(px(mt))
                .mb(px(mb))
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
                                    .px(px(16.0))
                                    .pb(px(14.0))
                                    .text_color(pal.text_primary)
                                    .children(blocks.iter().enumerate().map(|(i, b)| {
                                        render_block(
                                            b,
                                            &format!("{id_prefix}-c{i}"),
                                            i == 0,
                                            i + 1 == count,
                                            &nested,
                                            cx,
                                        )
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
        } => {
            let first = list_start.unwrap_or(0);
            let end = list_start.map_or(items.len(), |i| (i + LIST_CHUNK).min(items.len()));
            let mt = if first > 0 {
                sc.base * 0.42
            } else if ctx.nested || is_first {
                if ctx.nested { sc.base * 0.35 } else { 0.0 }
            } else {
                sc.base * 0.2
            };
            let mb = if end < items.len() || (ctx.nested && is_last) {
                0.0
            } else if ctx.nested {
                sc.base * 0.35
            } else {
                sc.block_bottom
            };
            let nested = ctx.as_nested();

            div()
                .flex()
                .flex_col()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .gap(px(sc.base * 0.42))
                .pl(px(6.0))
                .children(items[first..end].iter().enumerate().map(|(local, item)| {
                    let i = first + local;
                    let marker_top = (sc.body_lh - 16.0) * 0.5;
                    let marker: AnyElement = match item.checked {
                        Some(true) => div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(16.0))
                            .h(px(16.0))
                            .mt(px(marker_top.max(2.0)))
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
                            .mt(px(marker_top.max(2.0)))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(pal.border_strong)
                            .bg(pal.surface_card)
                            .into_any_element(),
                        None if *ordered => div()
                            .min_w(px(24.0))
                            .text_right()
                            .pr(px(2.0))
                            .font_family(pal.ui_font)
                            .text_size(px(sc.base * 0.94))
                            .line_height(px(sc.body_lh))
                            .text_color(pal.text_muted)
                            .child(format!("{}.", start + i as u64))
                            .into_any_element(),
                        None => div()
                            .w(px(16.0))
                            .text_center()
                            .line_height(px(sc.body_lh))
                            .text_color(pal.text_muted)
                            .child("•")
                            .into_any_element(),
                    };

                    let block_count = item.blocks.len();
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(10.0))
                        .w_full()
                        .child(marker)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.0))
                                .children(item.blocks.iter().enumerate().map(|(bi, b)| {
                                    render_block(
                                        b,
                                        &format!("{id_prefix}-li{i}-{bi}"),
                                        bi == 0,
                                        bi + 1 == block_count,
                                        &nested,
                                        cx,
                                    )
                                })),
                        )
                }))
                .into_any_element()
        }

        Block::Table(table) => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_table(id_prefix, table, pal, sc, cx))
                .into_any_element()
        }

        Block::Image { src, alt, title } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_image_block(id_prefix, src, alt, title, ctx, cx))
                .into_any_element()
        }

        Block::Video {
            src,
            poster,
            caption,
            muted,
            loop_video,
            ..
        } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            let vid_id = format!("vid-{id_prefix}");
            let source = resolve_video_source(src, ctx.base_dir, &ctx.file_tree.root);
            let poster_val = poster
                .as_deref()
                .and_then(|p| resolve_video_poster(p, ctx.base_dir, &ctx.file_tree.root));
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_video_card(
                    &vid_id,
                    source,
                    src,
                    poster_val,
                    caption.as_deref(),
                    VideoBlockOptions {
                        embedded: true,
                        muted: *muted,
                        loop_video: *loop_video,
                        max_stage_height: 520.0,
                    },
                    ctx.video_players.get(&vid_id),
                    ctx.max_media_width,
                    pal,
                    sc,
                    cx,
                ))
                .into_any_element()
        }

        Block::VideoEmbed {
            url,
            platform,
            title,
        } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_video_embed_card(
                    id_prefix,
                    url,
                    platform,
                    title.as_deref(),
                    pal,
                    sc,
                    cx,
                ))
                .into_any_element()
        }

        Block::ObsidianEmbed { target, alias } => {
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            div()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
                .child(render_obsidian_embed(
                    id_prefix,
                    target,
                    alias.as_deref(),
                    ctx,
                    cx,
                ))
                .into_any_element()
        }

        Block::Details {
            summary,
            body_blocks,
        } => {
            let toggle_key = format!("details-{id_prefix}");
            let is_open = ctx.toggled_blocks.contains(&toggle_key);
            let key_clone = toggle_key.clone();
            let mt = if ctx.nested || is_first { 0.0 } else { sc.block_top };
            let mb = if ctx.nested && is_last { 0.0 } else { sc.block_bottom };
            let nested = ctx.as_nested();
            let count = body_blocks.len();

            div()
                .flex()
                .flex_col()
                .w_full()
                .mt(px(mt))
                .mb(px(mb))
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
                        .px_4()
                        .py(px(10.0))
                        .hover(|s| s.bg(pal.surface_hover))
                        .font_family(pal.ui_font)
                        .text_size(px(sc.sm))
                        .line_height(px(sc.sm_lh))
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
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(pal.border_subtle)
                            .children(body_blocks.iter().enumerate().map(|(i, b)| {
                                render_block(
                                    b,
                                    &format!("{id_prefix}-det{i}"),
                                    i == 0,
                                    i + 1 == count,
                                    &nested,
                                    cx,
                                )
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
            .my(px(sc.base * 1.5))
            .child(div().w_full().h(px(1.0)).bg(pal.border))
            .into_any_element(),

        Block::Html { source, text } => div()
            .w_full()
            .min_w(px(0.0))
            .mb(px(if ctx.nested && is_last { 0.0 } else { sc.paragraph_gap }))
            .child(
                super::html::render_html_block(
                    id_prefix,
                    source,
                    &ctx.cache.html,
                    ctx.max_media_width,
                    ctx.active_file,
                    pal,
                    sc,
                    cx,
                )
                .unwrap_or_else(|| {
                    div()
                        .text_color(pal.text_secondary)
                        .child(plain_selectable(text.clone(), Sep::Block))
                        .into_any_element()
                }),
            )
            .into_any_element(),
    }
}

pub(super) fn render_code_block_element(
    id_prefix: &str,
    language: Option<&str>,
    code: &str,
    pal: &ThemePalette,
    scale: TypeScale,
    copied_block_id: Option<&str>,
    cache: &DocumentCache,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    render_code_view(id_prefix, language, code, pal, scale, copied_block_id, cache, cx)
        .rounded(px(9.0))
        .border_1()
        .border_color(pal.border)
        .into_any_element()
}

pub(super) fn render_code_view(
    id_prefix: &str,
    language: Option<&str>,
    code: &str,
    pal: &ThemePalette,
    scale: TypeScale,
    copied_block_id: Option<&str>,
    cache: &DocumentCache,
    cx: &mut Context<ViewerView>,
) -> gpui::Div {
    let highlighted = cache.code(id_prefix, code, language, pal.mode);
    let lang_label = language
        .filter(|l| !l.trim().is_empty())
        .unwrap_or("text")
        .to_string();
    let code_font_size = scale.code_block;
    let line_h = scale.code_block_lh;
    let is_copied = copied_block_id == Some(id_prefix);
    let copy_id = id_prefix.to_string();
    let copy_payload = highlighted.raw.clone();
    let num_digits = highlighted.lines.len().max(1).to_string().len().max(2);
    let gutter_w = (num_digits as f32 * code_font_size * 0.62) + 16.0;

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(px(0.0))
        .bg(pal.surface_code)
        .overflow_hidden()
        // Header bar with language badge + Copy button
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_4()
                .py(px(7.0))
                .bg(pal.surface_code_header)
                .border_b_1()
                .border_color(pal.border_subtle)
                .font_family(pal.ui_font)
                .child(
                    div()
                        .text_size(px((scale.sm - 1.5).max(12.0)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_secondary)
                        .child(lang_label),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("copy-code-{id_prefix}")))
                        .cursor_pointer()
                        .px(px(9.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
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
                        .text_size(px((scale.sm - 1.5).max(12.0)))
                        .text_color(if is_copied {
                            pal.callout_tip.title
                        } else {
                            pal.text_secondary
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_code(copy_id.clone(), copy_payload.to_string(), cx);
                        }))
                        .child(if is_copied { "Copied ✓" } else { "Copy" }),
                ),
        )
        .child({
            let color = pal.text_muted;
            let line_element = move |i: usize, line: &HighlightedLine| {
                let text = selection::text(
                    line.text.clone(),
                    line.highlights.clone(),
                    Vec::new(),
                    if i == 0 { Sep::Block } else { Sep::Line },
                    IntoElement::into_any_element,
                );
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .h(px(line_h))
                    .child(
                        div()
                            .w(px(gutter_w))
                            .flex_shrink_0()
                            .pr(px(14.))
                            .text_right()
                            .text_color(color)
                            .child((i + 1).to_string()),
                    )
                    .child(div().whitespace_nowrap().child(text))
            };
            let body = div()
                .id(SharedString::from(format!("code-scroll-{id_prefix}")))
                .w_full()
                .py(px(12.))
                .px(px(14.))
                .font_family(pal.mono_font)
                .text_size(px(code_font_size))
                .line_height(px(line_h));
            if matches!(
                id_prefix,
                "plain-text-file" | "raw-markdown-source" | "standalone-svg-src"
            ) {
                let widest = highlighted.widest;
                body.flex_1().min_h(px(0.)).child(
                    gpui::uniform_list(
                        "source-lines",
                        highlighted.lines.len(),
                        move |range, _, _| {
                            range
                                .map(|i| {
                                    selection::row(i, || line_element(i, &highlighted.lines[i]))
                                })
                                .collect()
                        },
                    )
                    .with_width_from_item(widest)
                    .with_horizontal_sizing_behavior(
                        gpui::ListHorizontalSizingBehavior::Unconstrained,
                    )
                    .size_full(),
                )
            } else {
                body.overflow_x_scroll().child(
                    div().flex().flex_col().children(
                        highlighted
                            .lines
                            .iter()
                            .enumerate()
                            .map(|(i, line)| line_element(i, line)),
                    ),
                )
            }
        })
}

fn render_mermaid_block(
    id_prefix: &str,
    code: &str,
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let sc = ctx.scale;
    let source_toggle_key = format!("mermaid-src-{id_prefix}");
    let diagram_id = format!("mermaid-{id_prefix}");
    let show_source = ctx.toggled_blocks.contains(&source_toggle_key);
    let rendered = render_mermaid(code, pal.mode);
    let badge = rendered
        .as_ref()
        .map(|r| r.diagram_kind.clone())
        .unwrap_or_else(|_| crate::mermaid::detect_diagram_label(code));

    let toggle_key_clone = source_toggle_key.clone();
    let fallback_vw = (ctx.max_media_width - 2.0).max(320.0);
    let state = ctx.diagram_states.get(&diagram_id);
    let is_dragging = ctx.active_drag_id == Some(diagram_id.as_str());

    let zoom_controls: Option<AnyElement> = if !show_source {
        rendered.as_ref().ok().map(|mmd| {
            let dw = mmd.graphic.logical_width;
            let dh = mmd.graphic.logical_height;
            let eff = resolve_effective_viewport(state, dw, dh, fallback_vw);
            render_zoom_controls(
                &diagram_id,
                dw,
                dh,
                fallback_vw,
                eff,
                state.is_some_and(|s| s.expanded),
                false,
                pal,
                sc,
                cx,
            )
        })
    } else {
        None
    };

    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(px(0.0))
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
                .flex_wrap()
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
                        .child(
                            div()
                                .text_size(px((sc.sm - 1.5).max(12.0)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text_heading)
                                .child(format!("◈ {badge}")),
                        )
                        .when_some(rendered.as_ref().ok(), |el, r| {
                            el.child(
                                div()
                                    .text_size(px((sc.sm - 2.0).max(11.5)))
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
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .when_some(zoom_controls, |el, ctrl| el.child(ctrl))
                        .child(
                            div()
                                .id(SharedString::from(format!("mermaid-toggle-{id_prefix}")))
                                .cursor_pointer()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .border_1()
                                .border_color(pal.border)
                                .bg(pal.surface_card)
                                .hover(|s| s.bg(pal.surface_hover))
                                .text_size(px((sc.sm - 1.5).max(11.5)))
                                .text_color(pal.text_secondary)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_block_key(toggle_key_clone.clone(), cx);
                                }))
                                .child(if show_source { "Diagram" } else { "Source" }),
                        ),
                ),
        )
        .child(if show_source {
            render_code_block_element(
                &format!("{id_prefix}-mmd"),
                Some("mermaid"),
                code,
                pal,
                sc,
                ctx.copied_block_id,
                ctx.cache,
                cx,
            )
        } else {
            match rendered {
                Ok(mmd) => render_zoomable_svg_canvas(
                    &diagram_id,
                    mmd.graphic.clone(),
                    state,
                    is_dragging,
                    fallback_vw,
                    true,
                    pal,
                    sc,
                    cx,
                ),
                Err(err) => div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .font_family(pal.ui_font)
                            .text_size(px(sc.sm))
                            .text_color(pal.callout_danger.title)
                            .child(format!("Could not render Mermaid diagram: {err}")),
                    )
                    .child(render_code_block_element(
                        &format!("{id_prefix}-mmd-err"),
                        Some("mermaid"),
                        code,
                        pal,
                        sc,
                        ctx.copied_block_id,
                        ctx.cache,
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
    let sc = ctx.scale;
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
                .px_4()
                .py(px(7.0))
                .bg(pal.surface_code_header)
                .border_b_1()
                .border_color(pal.border_subtle)
                .font_family(pal.ui_font)
                .child(
                    div()
                        .text_size(px((sc.sm - 1.5).max(12.0)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_secondary)
                        .child(caption.unwrap_or("◇ Inline SVG").to_string()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("svg-toggle-{id_prefix}")))
                        .cursor_pointer()
                        .px(px(9.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.surface_card)
                        .hover(|s| s.bg(pal.surface_hover))
                        .text_size(px((sc.sm - 1.5).max(12.0)))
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
                sc,
                ctx.copied_block_id,
                ctx.cache,
                cx,
            )
        } else {
            match rendered.and_then(|g| g.preview().map(|preview| (g, preview))) {
                Ok((graphic, preview)) => {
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
                            img(preview)
                                .w(px(w))
                                .h(px(h))
                                .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element()
                }
                Err(err) => div()
                    .p_3()
                    .text_size(px(sc.sm))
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
    let sc = ctx.scale;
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

    if let Some(ref local) = resolved_path {
        if classify_path(local) == FileKind::Svg {
            return match render_svg_file(local, pal.mode)
                .and_then(|g| g.preview().map(|preview| (g, preview)))
            {
                Ok((graphic, preview)) => {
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
                            img(preview)
                                .w(px(w))
                                .h(px(h))
                                .object_fit(ObjectFit::Contain),
                        )
                        .when_some(caption_text, |el, cap| {
                            el.child(
                                div()
                                    .font_family(pal.ui_font)
                                    .text_size(px(sc.sm))
                                    .line_height(px(sc.sm_lh))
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
                    .text_size(px(sc.sm))
                    .text_color(pal.callout_danger.title)
                    .child(format!("Could not render SVG `{src}`: {err}"))
                    .into_any_element(),
            };
        }
    }

    let image_el: AnyElement = if let Some(local) = resolved_path {
        img(local)
            .max_w_full()
            .max_h(px(560.0))
            .rounded(px(6.0))
            .object_fit(ObjectFit::Contain)
            .into_any_element()
    } else if is_remote {
        let remote_url = src.to_string();
        let err_bg = pal.surface_code;
        let err_border = pal.border;
        let err_muted = pal.text_muted;
        let ui_font = pal.ui_font;
        let sm_size = sc.sm;
        img(SharedString::from(remote_url.clone()))
            .max_w_full()
            .max_h(px(560.0))
            .rounded(px(6.0))
            .object_fit(ObjectFit::Contain)
            .with_loading(move || {
                div()
                    .px_4()
                    .py_3()
                    .rounded(px(6.0))
                    .bg(err_bg)
                    .border_1()
                    .border_color(err_border)
                    .font_family(ui_font)
                    .text_size(px(sm_size))
                    .text_color(err_muted)
                    .child("Loading remote image…")
                    .into_any_element()
            })
            .with_fallback(move || {
                div()
                    .px_4()
                    .py_3()
                    .rounded(px(6.0))
                    .bg(err_bg)
                    .border_1()
                    .border_color(err_border)
                    .font_family(ui_font)
                    .text_size(px(sm_size))
                    .text_color(err_muted)
                    .child(format!("Could not load remote image: {remote_url}"))
                    .into_any_element()
            })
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
            .text_size(px(sc.sm))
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
                    .text_size(px(sc.sm))
                    .line_height(px(sc.sm_lh))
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
    let sc = ctx.scale;
    let key = (
        ctx.active_file.unwrap_or(Path::new("")).to_owned(),
        target.to_owned(),
    );
    let resolved = ctx
        .cache
        .links
        .borrow_mut()
        .entry(key)
        .or_insert_with(|| ctx.file_tree.resolve_wikilink(target, ctx.active_file))
        .clone();

    let Some(path) = resolved else {
        return div()
            .px_3()
            .py_2()
            .rounded(px(7.0))
            .bg(pal.surface_card)
            .border_1()
            .border_color(pal.border)
            .font_family(pal.ui_font)
            .text_size(px(sc.sm))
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
        FileKind::Video => {
            let vid_id = format!("vid-emb-{id_prefix}");
            render_video_card(
                &vid_id,
                Some(VideoSource::Local(path)),
                target,
                None,
                alias,
                VideoBlockOptions {
                    embedded: true,
                    muted: false,
                    loop_video: false,
                    max_stage_height: 520.0,
                },
                ctx.video_players.get(&vid_id),
                ctx.max_media_width,
                pal,
                sc,
                cx,
            )
        }
        FileKind::Markdown => {
            if ctx.visited_embeds.contains(&path) || ctx.visited_embeds.len() > 4 {
                return div()
                    .px_3()
                    .py_2()
                    .rounded(px(7.0))
                    .bg(pal.surface_card)
                    .border_1()
                    .border_color(pal.border)
                    .text_size(px(sc.sm))
                    .text_color(pal.text_muted)
                    .child(format!("Embedded note (cycle skipped): {target}"))
                    .into_any_element();
            }

            let parsed = {
                let mut notes = ctx.cache.notes.borrow_mut();
                if let Some(parsed) = notes.get(&path) {
                    parsed.clone()
                } else {
                    let Ok(raw) = crate::file_input::text(&path) else {
                        return div().into_any_element();
                    };
                    let parsed = Rc::new(parse_markdown(&raw));
                    if notes.len() >= 64 {
                        notes.clear();
                    }
                    notes.insert(path.clone(), parsed.clone());
                    parsed
                }
            };
            let mut next_visited = ctx.visited_embeds.clone();
            next_visited.insert(path.clone());
            let sub_ctx = RenderCtx {
                nested: true,
                base_dir: path.parent(),
                active_file: Some(&path),
                visited_embeds: &next_visited,
                max_media_width: (ctx.max_media_width - 36.0).max(200.0),
                ..*ctx
            };
            let open_path = path.clone();
            let header_label = alias.unwrap_or(target).to_string();
            let count = parsed.blocks.len();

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
                                .px_4()
                                .py(px(8.0))
                                .bg(pal.surface_code_header)
                                .border_b_1()
                                .border_color(pal.border_subtle)
                                .hover(|s| s.bg(pal.surface_hover))
                                .font_family(pal.ui_font)
                                .text_size(px(sc.sm))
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
                                .p_4()
                                .children(parsed.blocks.iter().enumerate().map(|(i, b)| {
                                    render_block(
                                        b,
                                        &format!("{id_prefix}-emb{i}"),
                                        i == 0,
                                        i + 1 == count,
                                        &sub_ctx,
                                        cx,
                                    )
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
            .text_size(px(sc.sm))
            .text_color(pal.text_muted)
            .child(format!("Embedded file: {}", path.display()))
            .into_any_element(),
    }
}

fn compute_column_fractions(table: &TableData, col_count: usize) -> Vec<f32> {
    let mut weights = Vec::with_capacity(col_count);
    for c in 0..col_count {
        let hdr_len = table
            .headers
            .get(c)
            .map(|inlines| plain_text(inlines).chars().count())
            .unwrap_or(0) as f32;

        let mut sum = 0.0f32;
        let mut max_len = 0.0f32;
        let mut n = 0.0f32;
        for row in &table.rows {
            if let Some(cell) = row.get(c) {
                let len = plain_text(cell).chars().count() as f32;
                sum += len;
                if len > max_len {
                    max_len = len;
                }
                n += 1.0;
            }
        }
        let avg = if n > 0.0 { sum / n } else { 0.0 };
        let typical = hdr_len.max(avg * 0.8 + max_len * 0.2);
        // Square-root scaling gives wide description columns room while keeping narrow columns readable
        weights.push(typical.max(1.0).sqrt().clamp(2.8, 7.5));
    }

    let total: f32 = weights.iter().sum::<f32>().max(1.0);
    weights.into_iter().map(|w| w / total).collect()
}

fn render_table(
    id_prefix: &str,
    table: &TableData,
    pal: &ThemePalette,
    scale: TypeScale,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let col_count = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);
    let col_fractions = compute_column_fractions(table, col_count);
    let cell_font = (scale.base * 0.90).max(14.0);
    let cell_lh = cell_font * 1.50;

    let align_of = |col: usize| table.alignments.get(col).copied().unwrap_or(TableAlign::None);

    let make_cell = |cell_id: String,
                     inlines: &[InlineNode],
                     col_frac: f32,
                     align: TableAlign,
                     is_header: bool,
                     is_last_col: bool,
                     sep: Sep,
                     cx: &mut Context<ViewerView>| {
        // Use a column-direction flex cell with definite relative width + min_w(0) + overflow_hidden
        // so GPUI StyledText/InteractiveText wraps cleanly at word boundaries inside every column.
        let mut cell = div()
            .flex()
            .flex_col()
            .w(relative(col_frac))
            .min_w(px(0.0))
            .overflow_hidden()
            .px_3()
            .py(px(10.0))
            .text_size(px(cell_font))
            .line_height(px(cell_lh));

        if !is_last_col {
            cell = cell.border_r_1().border_color(pal.border_subtle);
        }
        cell = match align {
            TableAlign::Center => cell.text_center(),
            TableAlign::Right => cell.text_right(),
            TableAlign::Left | TableAlign::None => cell.text_left(),
        };
        if is_header {
            cell = cell
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text_heading);
        }
        cell.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .child(render_inlines(&cell_id, inlines, pal, sep, cx)),
        )
    };

    div()
        .id(SharedString::from(format!("table-wrap-{id_prefix}")))
        .flex()
        .flex_col()
        .w_full()
        .min_w(px(0.0))
        .overflow_hidden()
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.border)
        .bg(pal.surface_card)
        .when(!table.headers.is_empty(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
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
                            col_fractions[c],
                            align_of(c),
                            true,
                            c + 1 == col_count,
                            match c {
                                0 => Sep::Block,
                                _ => Sep::Cell,
                            },
                            cx,
                        )
                    })),
            )
        })
        .children(table.rows.iter().enumerate().map(|(r_idx, row)| {
            let is_last = r_idx + 1 == table.rows.len();
            let mut row_div = div()
                .flex()
                .flex_row()
                .items_stretch()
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
                    col_fractions[c],
                    align_of(c),
                    false,
                    c + 1 == col_count,
                    match (c, r_idx == 0 && table.headers.is_empty()) {
                        (0, true) => Sep::Block,
                        (0, false) => Sep::Line,
                        _ => Sep::Cell,
                    },
                    cx,
                )
            }))
        }))
        .into_any_element()
}

pub fn render_footnotes(
    footnotes: &[FootnoteDef],
    ctx: &RenderCtx<'_>,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let pal = ctx.pal;
    let sc = ctx.scale;
    let fn_scale = TypeScale::from_base(sc.sm);
    let fn_ctx = RenderCtx {
        scale: fn_scale,
        nested: true,
        ..*ctx
    };

    div()
        .flex()
        .flex_col()
        .w_full()
        .mt(px(sc.base * 2.0))
        .pt(px(sc.base * 1.1))
        .border_t_1()
        .border_color(pal.border)
        .gap(px(8.0))
        .child(
            div()
                .font_family(pal.ui_font)
                .text_size(px(sc.sm))
                .line_height(px(sc.sm_lh))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text_muted)
                .child("Footnotes"),
        )
        .children(footnotes.iter().enumerate().map(|(i, f)| {
            let count = f.blocks.len();
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap_2()
                .text_size(px(fn_scale.base))
                .line_height(px(fn_scale.body_lh))
                .text_color(pal.text_secondary)
                .child(
                    div()
                        .font_family(pal.mono_font)
                        .text_size(px(fn_scale.base))
                        .text_color(pal.text_link)
                        .child(format!("[{}]", f.label)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .children(f.blocks.iter().enumerate().map(|(bi, b)| {
                            render_block(
                                b,
                                &format!("fn-{i}-{bi}"),
                                bi == 0,
                                bi + 1 == count,
                                &fn_ctx,
                                cx,
                            )
                        })),
                )
        }))
        .into_any_element()
}

fn plain_selectable(text: String, sep: Sep) -> AnyElement {
    selection::text(text, Vec::new(), Vec::new(), sep, IntoElement::into_any_element)
}

fn render_inlines(
    id_prefix: &str,
    inlines: &[InlineNode],
    pal: &ThemePalette,
    sep: Sep,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let built = build_styled_text(inlines, pal);
    if built.text.is_empty() {
        return div().into_any_element();
    }

    if built.links.is_empty() {
        return selection::text(
            built.text,
            built.highlights,
            built.font_overrides,
            sep,
            IntoElement::into_any_element,
        );
    }

    let ranges: Vec<_> = built.links.iter().map(|l| l.range.clone()).collect();
    let targets: Vec<_> = built.links.iter().map(|l| l.target.clone()).collect();
    let entity = cx.entity().downgrade();
    let id = SharedString::from(format!("itxt-{id_prefix}"));

    selection::text(
        built.text,
        built.highlights,
        built.font_overrides,
        sep,
        move |styled| {
            InteractiveText::new(id, styled)
                .on_click(ranges, move |range_ix, window, cx| {
                    if let Some(target) = targets.get(range_ix).cloned() {
                        let _ = entity.update(cx, |view, cx| {
                            view.navigate_link(target, window, cx);
                        });
                    }
                })
                .into_any_element()
        },
    )
}

fn callout_colors(kind: CalloutKind, pal: &ThemePalette) -> CalloutColors {
    match kind {
        CalloutKind::Note | CalloutKind::Info | CalloutKind::Todo => pal.callout_note,
        CalloutKind::Tip | CalloutKind::Success => pal.callout_tip,
        CalloutKind::Warning | CalloutKind::Caution | CalloutKind::Question => pal.callout_warning,
        CalloutKind::Danger | CalloutKind::Failure | CalloutKind::Bug => pal.callout_danger,
        CalloutKind::Quote
        | CalloutKind::Abstract
        | CalloutKind::Important
        | CalloutKind::Example => pal.callout_quote,
    }
}
