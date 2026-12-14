use crate::markdown::inline::{InlineNode, LinkTarget};
use gpui::{
    FontStyle, FontWeight, HighlightStyle, SharedString, StrikethroughStyle, StyledText,
    UnderlineStyle, px,
};
use std::ops::Range;

use crate::theme::ThemePalette;

#[derive(Debug, Clone)]
pub struct ClickableRange {
    pub range: Range<usize>,
    pub target: LinkTarget,
}

#[derive(Debug, Clone)]
pub struct BuiltStyledText {
    pub text: String,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
    pub font_overrides: Vec<(Range<usize>, SharedString)>,
    pub links: Vec<ClickableRange>,
}

impl BuiltStyledText {
    pub fn into_styled_text(self) -> StyledText {
        let mut st = StyledText::new(self.text);
        if !self.highlights.is_empty() {
            st = st.with_highlights(self.highlights);
        }
        if !self.font_overrides.is_empty() {
            st = st.with_font_family_overrides(self.font_overrides);
        }
        st
    }
}

#[derive(Debug, Clone, Default)]
struct ActiveStyle {
    bold: bool,
    italic: bool,
    strike: bool,
    highlight: bool,
    code: bool,
    code_pad: bool,
    math: bool,
    tag: bool,
    footnote: bool,
    link: Option<LinkTarget>,
}

/// Converts a slice of `InlineNode`s into flattened UTF-8 text plus sorted non-overlapping
/// GPUI `HighlightStyle` runs, monospace font overrides, and clickable link ranges.
pub fn build_styled_text(nodes: &[InlineNode], palette: &ThemePalette) -> BuiltStyledText {
    let mut builder = StyleBuilder {
        palette,
        text: String::new(),
        highlights: Vec::new(),
        font_overrides: Vec::new(),
        links: Vec::new(),
    };
    builder.emit_nodes(nodes, &ActiveStyle::default());
    BuiltStyledText {
        text: builder.text,
        highlights: builder.highlights,
        font_overrides: builder.font_overrides,
        links: builder.links,
    }
}

struct StyleBuilder<'a> {
    palette: &'a ThemePalette,
    text: String,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    font_overrides: Vec<(Range<usize>, SharedString)>,
    links: Vec<ClickableRange>,
}

impl<'a> StyleBuilder<'a> {
    fn emit_nodes(&mut self, nodes: &[InlineNode], style: &ActiveStyle) {
        for node in nodes {
            match node {
                InlineNode::Text(s) => self.push_run(s, style),
                InlineNode::Code(code) => {
                    // Use SF Pro narrow no-break spaces (~2.5px) for crisp tight pill padding,
                    // while rendering the code itself in optically matched Nordwand Mono Inline.
                    let mut pad_st = style.clone();
                    pad_st.code_pad = true;
                    self.push_run("\u{202F}", &pad_st);

                    let mut st = style.clone();
                    st.code = true;
                    self.push_run(code, &st);

                    self.push_run("\u{202F}", &pad_st);
                }
                InlineNode::Math(expr) => {
                    let mut st = style.clone();
                    st.math = true;
                    st.italic = true;
                    self.push_run(expr, &st);
                }
                InlineNode::Strong(children) => {
                    let mut st = style.clone();
                    st.bold = true;
                    self.emit_nodes(children, &st);
                }
                InlineNode::Emphasis(children) => {
                    let mut st = style.clone();
                    st.italic = true;
                    self.emit_nodes(children, &st);
                }
                InlineNode::Strikethrough(children) => {
                    let mut st = style.clone();
                    st.strike = true;
                    self.emit_nodes(children, &st);
                }
                InlineNode::Highlight(children) => {
                    let mut st = style.clone();
                    st.highlight = true;
                    self.emit_nodes(children, &st);
                }
                InlineNode::Superscript(children) => {
                    self.emit_nodes(children, style);
                }
                InlineNode::Subscript(children) => {
                    self.emit_nodes(children, style);
                }
                InlineNode::Link { target, children } => {
                    let mut st = style.clone();
                    st.link = Some(target.clone());
                    let start = self.text.len();
                    self.emit_nodes(children, &st);
                    let end = self.text.len();
                    if end > start {
                        self.links.push(ClickableRange {
                            range: start..end,
                            target: target.clone(),
                        });
                    }
                }
                InlineNode::Tag(tag) => {
                    let mut st = style.clone();
                    st.tag = true;
                    let formatted = format!("\u{202F}#{tag}\u{202F}");
                    self.push_run(&formatted, &st);
                }
                InlineNode::FootnoteRef(label) => {
                    let mut st = style.clone();
                    st.footnote = true;
                    let formatted = format!("[{label}]");
                    self.push_run(&formatted, &st);
                }
                InlineNode::InlineImage { alt, .. } => {
                    let label = if alt.is_empty() { "[image]" } else { alt };
                    self.push_run(label, style);
                }
                InlineNode::SoftBreak => {
                    self.push_run(" ", style);
                }
                InlineNode::HardBreak => {
                    self.text.push('\n');
                }
            }
        }
    }

    fn push_run(&mut self, s: &str, style: &ActiveStyle) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let end = self.text.len();

        let mut hl = HighlightStyle::default();
        let mut has_hl = false;

        if style.bold {
            hl.font_weight = Some(FontWeight::BOLD);
            has_hl = true;
        }
        if style.italic {
            hl.font_style = Some(FontStyle::Italic);
            has_hl = true;
        }
        if style.strike {
            hl.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.2),
                color: Some(self.palette.text_muted),
            });
            hl.color = Some(self.palette.text_muted);
            has_hl = true;
        }
        if style.highlight {
            hl.background_color = Some(self.palette.bg_highlight);
            hl.color = Some(self.palette.text_highlight);
            has_hl = true;
        }
        if style.code_pad {
            hl.background_color = Some(self.palette.bg_inline_code);
            has_hl = true;
        }
        if style.code {
            hl.background_color = Some(self.palette.bg_inline_code);
            hl.color = Some(self.palette.text_inline_code);
            self.font_overrides
                .push((start..end, SharedString::from(self.palette.inline_code_font)));
            has_hl = true;
        }
        if style.math {
            hl.color = Some(self.palette.text_heading);
            hl.background_color = Some(self.palette.bg_inline_code);
            has_hl = true;
        }
        if style.tag {
            hl.background_color = Some(self.palette.bg_tag);
            hl.color = Some(self.palette.text_tag);
            hl.font_weight = Some(FontWeight::MEDIUM);
            has_hl = true;
        }
        if style.footnote {
            hl.color = Some(self.palette.text_link);
            hl.font_weight = Some(FontWeight::SEMIBOLD);
            has_hl = true;
        }
        if let Some(ref target) = style.link {
            let color = match target {
                LinkTarget::WikiLink { .. } => self.palette.text_wikilink,
                _ => self.palette.text_link,
            };
            hl.color = Some(color);
            hl.underline = Some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(color),
                wavy: matches!(target, LinkTarget::WikiLink { .. }),
            });
            has_hl = true;
        }

        if has_hl {
            self.highlights.push((start..end, hl));
        }
    }
}
