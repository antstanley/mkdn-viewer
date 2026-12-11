pub mod inline;
pub mod obsidian;

use pulldown_cmark::{Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use regex::Regex;
use std::sync::OnceLock;

use crate::frontmatter::{Frontmatter, extract_frontmatter};
use inline::{InlineNode, LinkTarget, classify_link_target, make_wikilink_node, parse_obsidian_text_inlines, plain_text};
use obsidian::{CalloutKind, parse_callout_header, prettify_latex_math, slugify_heading, strip_obsidian_comments};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableAlign {
    None,
    Left,
    Center,
    Right,
}

impl From<Alignment> for TableAlign {
    fn from(a: Alignment) -> Self {
        match a {
            Alignment::None => Self::None,
            Alignment::Left => Self::Left,
            Alignment::Center => Self::Center,
            Alignment::Right => Self::Right,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ListItem {
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
pub struct TableData {
    pub alignments: Vec<TableAlign>,
    pub headers: Vec<Vec<InlineNode>>,
    pub rows: Vec<Vec<Vec<InlineNode>>>,
}

#[derive(Debug, Clone)]
pub struct FootnoteDef {
    pub label: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
pub enum Block {
    Heading {
        level: u8,
        slug: String,
        inlines: Vec<InlineNode>,
    },
    Paragraph(Vec<InlineNode>),
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    Mermaid {
        code: String,
    },
    InlineSvg {
        svg: String,
        caption: Option<String>,
    },
    DisplayMath {
        #[allow(dead_code)]
        latex: String,
        pretty: String,
    },
    BlockQuote(Vec<Block>),
    Callout {
        kind: CalloutKind,
        title: String,
        foldable: Option<bool>,
        blocks: Vec<Block>,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    Table(TableData),
    Image {
        src: String,
        alt: String,
        title: String,
    },
    Video {
        src: String,
        poster: Option<String>,
        caption: Option<String>,
        muted: bool,
        loop_video: bool,
        autoplay: bool,
    },
    VideoEmbed {
        url: String,
        platform: String,
        title: Option<String>,
    },
    ObsidianEmbed {
        target: String,
        alias: Option<String>,
    },
    Details {
        summary: String,
        body_blocks: Vec<Block>,
    },
    ThematicBreak,
    HtmlFallback(String),
}

#[derive(Debug, Clone)]
pub struct ParsedDocument {
    pub frontmatter: Option<Frontmatter>,
    pub blocks: Vec<Block>,
    pub footnotes: Vec<FootnoteDef>,
    pub word_count: usize,
    #[allow(dead_code)]
    pub heading_count: usize,
}

pub fn parse_markdown(source: &str) -> ParsedDocument {
    let (frontmatter, body_raw) = extract_frontmatter(source);
    let cleaned = strip_obsidian_comments(body_raw);

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    options.insert(Options::ENABLE_MATH);
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_DEFINITION_LIST);
    options.insert(Options::ENABLE_SUPERSCRIPT);
    options.insert(Options::ENABLE_SUBSCRIPT);
    options.insert(Options::ENABLE_WIKILINKS);

    let events: Vec<Event<'_>> = Parser::new_ext(&cleaned, options).collect();
    let mut cursor = EventCursor { events: &events, pos: 0 };
    let mut footnotes = Vec::new();
    let blocks = cursor.parse_blocks(&mut footnotes);

    let (word_count, heading_count) = compute_stats(&blocks);

    ParsedDocument {
        frontmatter,
        blocks,
        footnotes,
        word_count,
        heading_count,
    }
}

fn compute_stats(blocks: &[Block]) -> (usize, usize) {
    let mut words = 0usize;
    let mut headings = 0usize;
    for b in blocks {
        match b {
            Block::Heading { inlines, .. } => {
                headings += 1;
                words += plain_text(inlines).split_whitespace().count();
            }
            Block::Paragraph(inlines) => {
                words += plain_text(inlines).split_whitespace().count();
            }
            Block::BlockQuote(ch) | Block::Callout { blocks: ch, .. } => {
                let (w, h) = compute_stats(ch);
                words += w;
                headings += h;
            }
            Block::List { items, .. } => {
                for it in items {
                    let (w, h) = compute_stats(&it.blocks);
                    words += w;
                    headings += h;
                }
            }
            Block::Table(t) => {
                for cell in &t.headers {
                    words += plain_text(cell).split_whitespace().count();
                }
                for row in &t.rows {
                    for cell in row {
                        words += plain_text(cell).split_whitespace().count();
                    }
                }
            }
            Block::Details { summary, body_blocks } => {
                words += summary.split_whitespace().count();
                let (w, h) = compute_stats(body_blocks);
                words += w;
                headings += h;
            }
            _ => {}
        }
    }
    (words, headings)
}

struct EventCursor<'a> {
    events: &'a [Event<'a>],
    pos: usize,
}

impl<'a> EventCursor<'a> {
    fn peek(&self) -> Option<&Event<'a>> {
        self.events.get(self.pos)
    }

    fn next(&mut self) -> Option<&Event<'a>> {
        let ev = self.events.get(self.pos)?;
        self.pos += 1;
        Some(ev)
    }

    fn parse_blocks(&mut self, footnotes: &mut Vec<FootnoteDef>) -> Vec<Block> {
        let mut blocks = Vec::new();
        while let Some(ev) = self.peek() {
            match ev {
                Event::End(_) => break,
                Event::Rule => {
                    self.next();
                    blocks.push(Block::ThematicBreak);
                }
                Event::DisplayMath(math) => {
                    let latex = math.to_string();
                    self.next();
                    let pretty = prettify_latex_math(&latex);
                    blocks.push(Block::DisplayMath { latex, pretty });
                }
                Event::Start(Tag::Heading { level, id, .. }) => {
                    let level_num = heading_level_to_u8(*level);
                    let explicit_id = id.as_ref().map(|s| s.to_string());
                    self.next();
                    let inlines = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Heading(_))));
                    let slug = explicit_id.unwrap_or_else(|| slugify_heading(&plain_text(&inlines)));
                    blocks.push(Block::Heading {
                        level: level_num,
                        slug,
                        inlines,
                    });
                }
                Event::Start(Tag::Paragraph) => {
                    self.next();
                    let parsed = self.parse_paragraph_or_media();
                    blocks.extend(parsed);
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => {
                            let l = info
                                .split_whitespace()
                                .next()
                                .unwrap_or("")
                                .trim()
                                .to_string();
                            if l.is_empty() { None } else { Some(l) }
                        }
                        CodeBlockKind::Indented => None,
                    };
                    self.next();
                    let mut code = String::new();
                    while let Some(e) = self.next() {
                        match e {
                            Event::End(TagEnd::CodeBlock) => break,
                            Event::Text(t) | Event::Code(t) => code.push_str(t),
                            _ => {}
                        }
                    }
                    let lang_lower = lang.as_deref().map(str::to_ascii_lowercase);
                    match lang_lower.as_deref() {
                        Some("mermaid") => blocks.push(Block::Mermaid { code }),
                        Some("svg") if code.contains("<svg") => blocks.push(Block::InlineSvg {
                            svg: code,
                            caption: Some("SVG Diagram".to_string()),
                        }),
                        Some("math" | "latex" | "tex") => {
                            let pretty = prettify_latex_math(&code);
                            blocks.push(Block::DisplayMath {
                                latex: code,
                                pretty,
                            });
                        }
                        _ => blocks.push(Block::CodeBlock { language: lang, code }),
                    }
                }
                Event::Start(Tag::BlockQuote(gfm_kind)) => {
                    let gfm_kind = *gfm_kind;
                    self.next();
                    let inner_blocks = self.parse_blocks(footnotes);
                    if matches!(self.peek(), Some(Event::End(TagEnd::BlockQuote(_)))) {
                        self.next();
                    }
                    blocks.push(convert_blockquote(gfm_kind, inner_blocks));
                }
                Event::Start(Tag::List(start)) => {
                    let ordered = start.is_some();
                    let start_num = start.unwrap_or(1);
                    self.next();
                    let mut items = Vec::new();
                    while let Some(e) = self.peek() {
                        match e {
                            Event::End(TagEnd::List(_)) => {
                                self.next();
                                break;
                            }
                            Event::Start(Tag::Item) => {
                                self.next();
                                items.push(self.parse_list_item(footnotes));
                            }
                            _ => {
                                self.next();
                            }
                        }
                    }
                    blocks.push(Block::List {
                        ordered,
                        start: start_num,
                        items,
                    });
                }
                Event::Start(Tag::Table(alignments)) => {
                    let aligns = alignments.iter().copied().map(TableAlign::from).collect();
                    self.next();
                    let table = self.parse_table(aligns);
                    blocks.push(Block::Table(table));
                }
                Event::Start(Tag::FootnoteDefinition(label)) => {
                    let label = label.to_string();
                    self.next();
                    let def_blocks = self.parse_blocks(footnotes);
                    if matches!(self.peek(), Some(Event::End(TagEnd::FootnoteDefinition))) {
                        self.next();
                    }
                    footnotes.push(FootnoteDef {
                        label,
                        blocks: def_blocks,
                    });
                }
                Event::Start(Tag::HtmlBlock) => {
                    self.next();
                    let mut html = String::new();
                    while let Some(e) = self.next() {
                        match e {
                            Event::End(TagEnd::HtmlBlock) => break,
                            Event::Html(h) | Event::Text(h) => html.push_str(h),
                            _ => {}
                        }
                    }
                    // Also handle multi-block `<details>...</details>` if split across HTML blocks
                    let trimmed = html.trim();
                    if let Some(svg_block) = extract_svg_block(trimmed) {
                        blocks.push(Block::InlineSvg {
                            svg: svg_block,
                            caption: None,
                        });
                    } else if let Some(video_block) = extract_html_video(trimmed) {
                        blocks.push(video_block);
                    } else if let Some(embed_block) = extract_html_video_iframe(trimmed) {
                        blocks.push(embed_block);
                    } else if let Some(img_block) = extract_html_img(trimmed) {
                        blocks.push(img_block);
                    } else if let Some(details) = extract_details_block(trimmed) {
                        blocks.push(details);
                    } else if trimmed.eq_ignore_ascii_case("<hr>")
                        || trimmed.eq_ignore_ascii_case("<hr/>")
                        || trimmed.eq_ignore_ascii_case("<hr />")
                    {
                        blocks.push(Block::ThematicBreak);
                    } else if trimmed.starts_with("<details") && !trimmed.contains("</details>") {
                        // Collect following blocks until `</details>` HTML block
                        let summary = extract_summary_tag(trimmed).unwrap_or_else(|| "Details".to_string());
                        let mut body_blocks = Vec::new();
                        while let Some(next_ev) = self.peek() {
                            if let Event::Start(Tag::HtmlBlock) = next_ev {
                                // Peek ahead to check if this closes </details>
                                let saved = self.pos;
                                self.next();
                                let mut chunk = String::new();
                                while let Some(he) = self.next() {
                                    match he {
                                        Event::End(TagEnd::HtmlBlock) => break,
                                        Event::Html(h) | Event::Text(h) => chunk.push_str(h),
                                        _ => {}
                                    }
                                }
                                if chunk.contains("</details>") {
                                    break;
                                } else {
                                    self.pos = saved;
                                }
                            }
                            if matches!(self.peek(), Some(Event::End(_)) | None) {
                                break;
                            }
                            let next_block = self.parse_single_block(footnotes);
                            if next_block.is_empty() {
                                break;
                            }
                            body_blocks.extend(next_block);
                        }
                        blocks.push(Block::Details {
                            summary,
                            body_blocks,
                        });
                    } else if !trimmed.is_empty() && !trimmed.starts_with("<!--") {
                        let stripped = strip_html_tags(trimmed);
                        if !stripped.trim().is_empty() {
                            blocks.push(Block::HtmlFallback(stripped));
                        }
                    }
                }
                Event::Start(Tag::DefinitionList) => {
                    self.next();
                    let mut items = Vec::new();
                    while let Some(e) = self.peek() {
                        match e {
                            Event::End(TagEnd::DefinitionList) => {
                                self.next();
                                break;
                            }
                            Event::Start(Tag::DefinitionListTitle) => {
                                self.next();
                                let inlines = self.parse_inlines(|ev| {
                                    matches!(ev, Event::End(TagEnd::DefinitionListTitle))
                                });
                                items.push(ListItem {
                                    checked: None,
                                    blocks: vec![Block::Paragraph(vec![InlineNode::Strong(inlines)])],
                                });
                            }
                            Event::Start(Tag::DefinitionListDefinition) => {
                                self.next();
                                let def_blocks = self.parse_blocks(footnotes);
                                if matches!(
                                    self.peek(),
                                    Some(Event::End(TagEnd::DefinitionListDefinition))
                                ) {
                                    self.next();
                                }
                                if let Some(last) = items.last_mut() {
                                    last.blocks.extend(def_blocks);
                                }
                            }
                            _ => {
                                self.next();
                            }
                        }
                    }
                    if !items.is_empty() {
                        blocks.push(Block::List {
                            ordered: false,
                            start: 1,
                            items,
                        });
                    }
                }
                _ => {
                    self.next();
                }
            }
        }
        blocks
    }

    fn parse_single_block(&mut self, footnotes: &mut Vec<FootnoteDef>) -> Vec<Block> {
        let start_pos = self.pos;
        if let Some(Event::Start(Tag::Paragraph)) = self.peek() {
            self.next();
            return self.parse_paragraph_or_media();
        }
        if let Some(Event::Start(Tag::CodeBlock(_))) = self.peek() {
            // Delegate via a single-item parse by grabbing until End
            let mut single = Vec::new();
            if let Some(Event::Start(Tag::CodeBlock(kind))) = self.next() {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().map(str::to_string),
                    CodeBlockKind::Indented => None,
                };
                let mut code = String::new();
                while let Some(e) = self.next() {
                    match e {
                        Event::End(TagEnd::CodeBlock) => break,
                        Event::Text(t) | Event::Code(t) => code.push_str(t),
                        _ => {}
                    }
                }
                single.push(Block::CodeBlock { language: lang, code });
            }
            return single;
        }
        if let Some(Event::Start(Tag::List(start))) = self.peek() {
            let ordered = start.is_some();
            let start_num = start.unwrap_or(1);
            self.next();
            let mut items = Vec::new();
            while let Some(e) = self.peek() {
                match e {
                    Event::End(TagEnd::List(_)) => {
                        self.next();
                        break;
                    }
                    Event::Start(Tag::Item) => {
                        self.next();
                        items.push(self.parse_list_item(footnotes));
                    }
                    _ => {
                        self.next();
                    }
                }
            }
            return vec![Block::List {
                ordered,
                start: start_num,
                items,
            }];
        }
        if self.pos == start_pos {
            self.next();
        }
        Vec::new()
    }

    /// Parses a paragraph, promoting standalone images, inline `<svg>`, display math `$$`, or
    /// Obsidian `![[embeds]]` into first-class media blocks cleanly.
    fn parse_paragraph_or_media(&mut self) -> Vec<Block> {
        let mut out_blocks = Vec::new();
        let mut current_inlines: Vec<InlineNode> = Vec::new();

        let flush_para = |inlines: &mut Vec<InlineNode>, blocks: &mut Vec<Block>| {
            if !inlines.is_empty() {
                // Check if paragraph is a pure Obsidian `![[embed]]`
                let text = plain_text(inlines);
                let trimmed = text.trim();
                if trimmed.starts_with("![[")
                    && trimmed.ends_with("]]")
                    && !trimmed[3..trimmed.len() - 2].contains("]]")
                {
                    let inner = &trimmed[3..trimmed.len() - 2];
                    let (target, alias) = match inner.split_once('|') {
                        Some((t, a)) => (t.trim().to_string(), Some(a.trim().to_string())),
                        None => (inner.trim().to_string(), None),
                    };
                    inlines.clear();
                    blocks.push(Block::ObsidianEmbed { target, alias });
                    return;
                }
                blocks.push(Block::Paragraph(std::mem::take(inlines)));
            }
        };

        while let Some(ev) = self.peek() {
            match ev {
                Event::End(TagEnd::Paragraph) => {
                    self.next();
                    break;
                }
                Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    title,
                    ..
                }) => {
                    let is_wiki_embed =
                        matches!(link_type, pulldown_cmark::LinkType::WikiLink { .. });
                    let src = dest_url.to_string();
                    let title = title.to_string();
                    self.next();
                    let alt_inlines =
                        self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Image)));
                    let alt = plain_text(&alt_inlines);

                    let media_block = if is_wiki_embed {
                        let alias = if !alt.is_empty() && alt != src {
                            Some(alt)
                        } else {
                            None
                        };
                        Block::ObsidianEmbed { target: src, alias }
                    } else if crate::video::is_any_video_src(&src) {
                        let caption = if !title.is_empty() {
                            Some(title)
                        } else if !alt.is_empty() {
                            Some(alt)
                        } else {
                            None
                        };
                        Block::Video {
                            src,
                            poster: None,
                            caption,
                            muted: false,
                            loop_video: false,
                            autoplay: false,
                        }
                    } else {
                        Block::Image { src, alt, title }
                    };

                    // Promote standalone image/embed (or any block-level figure) cleanly
                    if current_inlines
                        .iter()
                        .all(|n| matches!(n, InlineNode::SoftBreak | InlineNode::HardBreak))
                    {
                        current_inlines.clear();
                        out_blocks.push(media_block);
                    } else {
                        flush_para(&mut current_inlines, &mut out_blocks);
                        out_blocks.push(media_block);
                    }
                }
                Event::DisplayMath(math) => {
                    let latex = math.to_string();
                    self.next();
                    flush_para(&mut current_inlines, &mut out_blocks);
                    let pretty = prettify_latex_math(&latex);
                    out_blocks.push(Block::DisplayMath { latex, pretty });
                }
                Event::InlineHtml(html) if html.contains("<svg") => {
                    let mut svg_buf = html.to_string();
                    self.next();
                    while !svg_buf.contains("</svg>") {
                        match self.peek() {
                            Some(Event::End(TagEnd::Paragraph)) | None => break,
                            _ => {
                                if let Some(ev) = self.next() {
                                    match ev {
                                        Event::InlineHtml(h)
                                        | Event::Html(h)
                                        | Event::Text(h) => svg_buf.push_str(h),
                                        Event::SoftBreak => svg_buf.push('\n'),
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    flush_para(&mut current_inlines, &mut out_blocks);
                    if let Some(svg) = extract_svg_block(&svg_buf) {
                        out_blocks.push(Block::InlineSvg { svg, caption: None });
                    }
                }
                Event::InlineHtml(html) if html.to_ascii_lowercase().contains("<video") => {
                    let mut vid_buf = html.to_string();
                    self.next();
                    while !vid_buf.to_ascii_lowercase().contains("</video>")
                        && !vid_buf.trim_end().ends_with("/>")
                    {
                        match self.peek() {
                            Some(Event::End(TagEnd::Paragraph)) | None => break,
                            _ => {
                                if let Some(ev) = self.next() {
                                    match ev {
                                        Event::InlineHtml(h)
                                        | Event::Html(h)
                                        | Event::Text(h) => vid_buf.push_str(h),
                                        Event::SoftBreak => vid_buf.push('\n'),
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    flush_para(&mut current_inlines, &mut out_blocks);
                    if let Some(vid) = extract_html_video(&vid_buf) {
                        out_blocks.push(vid);
                    }
                }
                Event::InlineHtml(html) if html.to_ascii_lowercase().contains("<img") => {
                    let img_html = html.to_string();
                    self.next();
                    if let Some(img_block) = extract_html_img(&img_html) {
                        flush_para(&mut current_inlines, &mut out_blocks);
                        out_blocks.push(img_block);
                    }
                }
                Event::InlineHtml(html) if html.to_ascii_lowercase().contains("<iframe") => {
                    let mut iframe_buf = html.to_string();
                    self.next();
                    if let Some(embed) = extract_html_video_iframe(&iframe_buf) {
                        flush_para(&mut current_inlines, &mut out_blocks);
                        out_blocks.push(embed);
                        // Consume closing `</iframe>` if present right after
                        if matches!(self.peek(), Some(Event::InlineHtml(h)) if h.to_ascii_lowercase().contains("</iframe>"))
                        {
                            self.next();
                        }
                    } else {
                        iframe_buf.clear();
                    }
                }
                _ => {
                    self.parse_one_inline(&mut current_inlines);
                }
            }
        }

        flush_para(&mut current_inlines, &mut out_blocks);
        out_blocks
    }

    fn parse_list_item(&mut self, footnotes: &mut Vec<FootnoteDef>) -> ListItem {
        let mut checked = None;
        let mut blocks = Vec::new();
        let mut loose_inlines: Vec<InlineNode> = Vec::new();

        let flush_loose = |inlines: &mut Vec<InlineNode>, blocks: &mut Vec<Block>| {
            if !inlines.is_empty() {
                blocks.push(Block::Paragraph(std::mem::take(inlines)));
            }
        };

        while let Some(ev) = self.peek() {
            match ev {
                Event::End(TagEnd::Item) => {
                    self.next();
                    break;
                }
                Event::TaskListMarker(is_checked) => {
                    checked = Some(*is_checked);
                    self.next();
                }
                Event::Start(
                    Tag::Paragraph
                    | Tag::List(_)
                    | Tag::CodeBlock(_)
                    | Tag::BlockQuote(_)
                    | Tag::Table(_)
                    | Tag::Heading { .. }
                    | Tag::HtmlBlock,
                )
                | Event::Rule
                | Event::DisplayMath(_) => {
                    flush_loose(&mut loose_inlines, &mut blocks);
                    let mut sub = self.parse_blocks(footnotes);
                    blocks.append(&mut sub);
                }
                _ => {
                    self.parse_one_inline(&mut loose_inlines);
                }
            }
        }

        flush_loose(&mut loose_inlines, &mut blocks);
        ListItem { checked, blocks }
    }

    fn parse_table(&mut self, alignments: Vec<TableAlign>) -> TableData {
        let mut headers = Vec::new();
        let mut rows = Vec::new();

        while let Some(ev) = self.peek() {
            match ev {
                Event::End(TagEnd::Table) => {
                    self.next();
                    break;
                }
                Event::Start(Tag::TableHead) => {
                    self.next();
                    while let Some(e) = self.peek() {
                        match e {
                            Event::End(TagEnd::TableHead) => {
                                self.next();
                                break;
                            }
                            Event::Start(Tag::TableCell) => {
                                self.next();
                                headers.push(self.parse_inlines(|ev| {
                                    matches!(ev, Event::End(TagEnd::TableCell))
                                }));
                            }
                            _ => {
                                self.next();
                            }
                        }
                    }
                }
                Event::Start(Tag::TableRow) => {
                    self.next();
                    let mut row = Vec::new();
                    while let Some(e) = self.peek() {
                        match e {
                            Event::End(TagEnd::TableRow) => {
                                self.next();
                                break;
                            }
                            Event::Start(Tag::TableCell) => {
                                self.next();
                                row.push(self.parse_inlines(|ev| {
                                    matches!(ev, Event::End(TagEnd::TableCell))
                                }));
                            }
                            _ => {
                                self.next();
                            }
                        }
                    }
                    rows.push(row);
                }
                _ => {
                    self.next();
                }
            }
        }

        TableData {
            alignments,
            headers,
            rows,
        }
    }

    fn parse_inlines(&mut self, is_end: impl Fn(&Event<'a>) -> bool) -> Vec<InlineNode> {
        let mut out = Vec::new();
        while let Some(ev) = self.peek() {
            if is_end(ev) {
                self.next();
                break;
            }
            if matches!(ev, Event::End(_)) {
                break;
            }
            self.parse_one_inline(&mut out);
        }
        out
    }

    fn parse_one_inline(&mut self, out: &mut Vec<InlineNode>) {
        let Some(ev) = self.next() else {
            return;
        };
        match ev {
            Event::Text(t) => {
                // Handle Obsidian `![[embed]]` or `[[wikilink]]` or `==highlight==` or `#tag`
                parse_obsidian_text_inlines(t, out);
            }
            Event::Code(c) => out.push(InlineNode::Code(c.to_string())),
            Event::InlineMath(m) => out.push(InlineNode::Math(prettify_latex_math(m))),
            Event::DisplayMath(m) => out.push(InlineNode::Math(prettify_latex_math(m))),
            Event::FootnoteReference(label) => out.push(InlineNode::FootnoteRef(label.to_string())),
            Event::SoftBreak => out.push(InlineNode::SoftBreak),
            Event::HardBreak => out.push(InlineNode::HardBreak),
            Event::InlineHtml(html) => {
                let lower = html.trim().to_ascii_lowercase();
                if lower == "<br>" || lower == "<br/>" || lower == "<br />" {
                    out.push(InlineNode::HardBreak);
                }
            }
            Event::Start(Tag::Strong) => {
                let ch = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Strong)));
                out.push(InlineNode::Strong(ch));
            }
            Event::Start(Tag::Emphasis) => {
                let ch = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Emphasis)));
                out.push(InlineNode::Emphasis(ch));
            }
            Event::Start(Tag::Strikethrough) => {
                let ch = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Strikethrough)));
                out.push(InlineNode::Strikethrough(ch));
            }
            Event::Start(Tag::Superscript) => {
                let ch = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Superscript)));
                out.push(InlineNode::Superscript(ch));
            }
            Event::Start(Tag::Subscript) => {
                let ch = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Subscript)));
                out.push(InlineNode::Subscript(ch));
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                let dest = dest_url.to_string();
                let is_wiki = matches!(
                    link_type,
                    pulldown_cmark::LinkType::WikiLink { .. }
                );
                let ch = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Link)));
                if is_wiki {
                    // Check if preceded by `!` for `![[embed]]`
                    let is_embed = out.last().is_some_and(|n| {
                        matches!(n, InlineNode::Text(s) if s.ends_with('!'))
                    });
                    if is_embed {
                        if let Some(InlineNode::Text(s)) = out.last_mut() {
                            s.pop();
                            if s.is_empty() {
                                out.pop();
                            }
                        }
                        let alias = plain_text(&ch);
                        let raw = if alias.is_empty() || alias == dest {
                            format!("![[{dest}]]")
                        } else {
                            format!("![[{dest}|{alias}]]")
                        };
                        out.push(InlineNode::Text(raw));
                    } else {
                        let alias_text = plain_text(&ch);
                        if !alias_text.is_empty() && alias_text != dest {
                            let (note, heading) = match dest.split_once('#') {
                                Some((n, h)) => (n.trim().to_string(), Some(h.trim().to_string())),
                                None => (dest.trim().to_string(), None),
                            };
                            out.push(InlineNode::Link {
                                target: LinkTarget::WikiLink {
                                    target: note,
                                    heading,
                                },
                                children: ch,
                            });
                        } else {
                            out.push(make_wikilink_node(&dest));
                        }
                    }
                } else {
                    out.push(InlineNode::Link {
                        target: classify_link_target(&dest),
                        children: ch,
                    });
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let src = dest_url.to_string();
                let ch = self.parse_inlines(|e| matches!(e, Event::End(TagEnd::Image)));
                let alt = plain_text(&ch);
                out.push(InlineNode::InlineImage { alt, src });
            }
            _ => {}
        }
    }
}

fn heading_level_to_u8(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn convert_blockquote(gfm_kind: Option<BlockQuoteKind>, mut blocks: Vec<Block>) -> Block {
    // 1. GFM native alert from pulldown-cmark ENABLE_GFM
    if let Some(kind) = gfm_kind {
        let ck = match kind {
            BlockQuoteKind::Note => CalloutKind::Note,
            BlockQuoteKind::Tip => CalloutKind::Tip,
            BlockQuoteKind::Important => CalloutKind::Important,
            BlockQuoteKind::Warning => CalloutKind::Warning,
            BlockQuoteKind::Caution => CalloutKind::Caution,
        };
        return Block::Callout {
            kind: ck,
            title: ck.default_title().to_string(),
            foldable: None,
            blocks,
        };
    }

    // 2. Obsidian callout (`> [!type]+/- Custom Title`)
    if let Some(Block::Paragraph(first_inlines)) = blocks.first().cloned() {
        // Split first paragraph at first SoftBreak / HardBreak to inspect first line
        let break_idx = first_inlines
            .iter()
            .position(|n| matches!(n, InlineNode::SoftBreak | InlineNode::HardBreak));
        let (first_line_nodes, rest_nodes) = match break_idx {
            Some(idx) => (&first_inlines[..idx], &first_inlines[idx + 1..]),
            None => (&first_inlines[..], &[][..]),
        };
        let first_line_text = plain_text(first_line_nodes);
        if let Some(header) = parse_callout_header(&first_line_text) {
            if rest_nodes.is_empty() {
                blocks.remove(0);
            } else {
                blocks[0] = Block::Paragraph(rest_nodes.to_vec());
            }
            return Block::Callout {
                kind: header.kind,
                title: header.title,
                foldable: header.foldable,
                blocks,
            };
        }
    }

    Block::BlockQuote(blocks)
}

fn extract_svg_block(html: &str) -> Option<String> {
    let start = html.find("<svg")?;
    let end = html.rfind("</svg>")?;
    if end > start {
        Some(html[start..end + 6].to_string())
    } else {
        None
    }
}

fn extract_html_attr(tag: &str, name: &str) -> Option<String> {
    let pattern = format!(r#"(?i)\b{name}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#);
    let re = Regex::new(&pattern).ok()?;
    let caps = re.captures(tag)?;
    caps.get(1)
        .or_else(|| caps.get(2))
        .or_else(|| caps.get(3))
        .map(|m| m.as_str().to_string())
}

fn has_html_bool_attr(tag: &str, name: &str) -> bool {
    let pattern = format!(r#"(?i)(?:\s|^){name}(?:\s*=\s*(?:"(?:true|{name}|)"|'(?:true|{name}|)'|true|{name})|\s|/|>|$)"#);
    Regex::new(&pattern)
        .map(|re| re.is_match(tag))
        .unwrap_or(false)
}

fn extract_html_video(html: &str) -> Option<Block> {
    static VIDEO_OPEN_RE: OnceLock<Regex> = OnceLock::new();
    static SOURCE_TAG_RE: OnceLock<Regex> = OnceLock::new();
    let video_re = VIDEO_OPEN_RE.get_or_init(|| Regex::new(r"(?is)<video\b[^>]*>").unwrap());
    let source_re = SOURCE_TAG_RE.get_or_init(|| Regex::new(r"(?is)<source\b[^>]*>").unwrap());

    let open_tag = video_re.find(html)?.as_str();
    let mut src = extract_html_attr(open_tag, "src");

    // If `<video>` doesn't carry `src`, prefer a native MP4/MOV `<source>`, else first `<source>`
    if src.is_none() {
        let mut first_src: Option<String> = None;
        for m in source_re.find_iter(html) {
            if let Some(candidate) = extract_html_attr(m.as_str(), "src") {
                if crate::video::is_native_video_src(&candidate) {
                    src = Some(candidate);
                    break;
                }
                if first_src.is_none() {
                    first_src = Some(candidate);
                }
            }
        }
        if src.is_none() {
            src = first_src;
        }
    }

    let src = src?.trim().to_string();
    if src.is_empty() {
        return None;
    }

    let poster = extract_html_attr(open_tag, "poster").filter(|s| !s.trim().is_empty());
    let caption = extract_html_attr(open_tag, "title")
        .or_else(|| extract_html_attr(open_tag, "aria-label"))
        .filter(|s| !s.trim().is_empty());
    let muted = has_html_bool_attr(open_tag, "muted");
    let loop_video = has_html_bool_attr(open_tag, "loop");
    let autoplay = has_html_bool_attr(open_tag, "autoplay");

    Some(Block::Video {
        src,
        poster,
        caption,
        muted,
        loop_video,
        autoplay,
    })
}

fn extract_html_video_iframe(html: &str) -> Option<Block> {
    static IFRAME_RE: OnceLock<Regex> = OnceLock::new();
    let iframe_re = IFRAME_RE.get_or_init(|| Regex::new(r"(?is)<iframe\b[^>]*>").unwrap());
    let tag = iframe_re.find(html)?.as_str();
    let url = extract_html_attr(tag, "src")?.trim().to_string();
    let platform = crate::video::detect_video_embed_platform(&url)?.to_string();
    let title = extract_html_attr(tag, "title").filter(|s| !s.trim().is_empty());
    Some(Block::VideoEmbed {
        url,
        platform,
        title,
    })
}

fn extract_html_img(html: &str) -> Option<Block> {
    static IMG_RE: OnceLock<Regex> = OnceLock::new();
    static SRC_RE: OnceLock<Regex> = OnceLock::new();
    static ALT_RE: OnceLock<Regex> = OnceLock::new();
    let img_re = IMG_RE.get_or_init(|| Regex::new(r"(?i)<img\b[^>]*>").unwrap());
    let src_re = SRC_RE.get_or_init(|| Regex::new(r#"(?i)src\s*=\s*["']([^"']+)["']"#).unwrap());
    let alt_re = ALT_RE.get_or_init(|| Regex::new(r#"(?i)alt\s*=\s*["']([^"']*)["']"#).unwrap());

    let tag = img_re.find(html)?.as_str();
    let src = src_re.captures(tag)?.get(1)?.as_str().to_string();
    let alt = alt_re
        .captures(tag)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default();
    Some(Block::Image {
        src,
        alt,
        title: String::new(),
    })
}

fn extract_summary_tag(html: &str) -> Option<String> {
    static SUM_RE: OnceLock<Regex> = OnceLock::new();
    let re = SUM_RE.get_or_init(|| Regex::new(r"(?is)<summary[^>]*>(.*?)</summary>").unwrap());
    let raw = re.captures(html)?.get(1)?.as_str();
    Some(strip_html_tags(raw).trim().to_string())
}

fn extract_details_block(html: &str) -> Option<Block> {
    static DET_RE: OnceLock<Regex> = OnceLock::new();
    let re = DET_RE.get_or_init(|| Regex::new(r"(?is)<details[^>]*>(.*?)</details>").unwrap());
    let inner = re.captures(html)?.get(1)?.as_str();
    let summary = extract_summary_tag(inner).unwrap_or_else(|| "Details".to_string());
    static SUM_STRIP: OnceLock<Regex> = OnceLock::new();
    let sum_strip =
        SUM_STRIP.get_or_init(|| Regex::new(r"(?is)<summary[^>]*>.*?</summary>").unwrap());
    let body_md = sum_strip.replace(inner, "").trim().to_string();
    let body_blocks = if body_md.is_empty() {
        Vec::new()
    } else {
        parse_markdown(&body_md).blocks
    };
    Some(Block::Details {
        summary,
        body_blocks,
    })
}

fn strip_html_tags(input: &str) -> String {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    re.replace_all(input, "").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commonmark_gfm_obsidian_mermaid_and_svg() {
        let md = r#"---
title: Full Showcase
tags: [rust, gpui]
---

# Welcome to Paper & Chalk

Here is ==highlighted text==, **bold**, *italic*, ~~strike~~, `inline()`, and [[Other Note|My Alias]] with #project/gpui.

%%This comment must not appear in rendered output%%

> [!tip]- Obsidian Foldable Callout
> Hidden details inside a callout.

| Feature | Status |
| :--- | :---: |
| GFM Tables | ✅ |
| Mermaid | ✅ |

- [x] Done task
- [ ] Open task

```mermaid
flowchart LR
  A --> B
```

<svg width="100" height="40" xmlns="http://www.w3.org/2000/svg"><rect width="100" height="40"/></svg>

![[diagram.svg]]

Footnote reference[^1].

[^1]: Footnote explanation.
"#;

        let doc = parse_markdown(md);
        assert!(doc.frontmatter.is_some());
        assert_eq!(doc.heading_count, 1);
        assert_eq!(doc.footnotes.len(), 1);

        let has_mermaid = doc.blocks.iter().any(|b| matches!(b, Block::Mermaid { .. }));
        let has_svg = doc.blocks.iter().any(|b| matches!(b, Block::InlineSvg { .. }));
        let has_callout = doc.blocks.iter().any(|b| matches!(b, Block::Callout { .. }));
        let has_table = doc.blocks.iter().any(|b| matches!(b, Block::Table(_)));
        let has_embed = doc.blocks.iter().any(|b| matches!(b, Block::ObsidianEmbed { .. }));

        assert!(has_mermaid, "expected mermaid block");
        assert!(has_svg, "expected inline svg block");
        assert!(has_callout, "expected obsidian callout");
        assert!(has_table, "expected gfm table");
        assert!(has_embed, "expected obsidian embed");
    }

    #[test]
    fn parses_showcase_example_and_renders_all_diagrams_and_svgs() {
        let showcase_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/showcase.md");
        let content = std::fs::read_to_string(&showcase_path).expect("read showcase.md");
        let doc = parse_markdown(&content);
        assert!(doc.frontmatter.is_some());
        assert!(doc.heading_count >= 5);
        assert_eq!(doc.footnotes.len(), 1);

        let mut mermaid_count = 0;
        let mut svg_count = 0;
        for block in &doc.blocks {
            match block {
                Block::Mermaid { code } => {
                    mermaid_count += 1;
                    for mode in [crate::theme::ThemeMode::Light, crate::theme::ThemeMode::Dark] {
                        let rendered = crate::mermaid::render_mermaid(code, mode)
                            .expect("showcase mermaid diagram must render");
                        assert!(rendered.graphic.logical_width > 20.0);
                    }
                }
                Block::InlineSvg { svg, .. } => {
                    svg_count += 1;
                    for mode in [crate::theme::ThemeMode::Light, crate::theme::ThemeMode::Dark] {
                        let rendered = crate::svg_render::render_svg_bytes(
                            svg.as_bytes(),
                            mode,
                            showcase_path.parent(),
                        )
                        .expect("showcase inline SVG must render");
                        assert!(rendered.logical_width > 20.0);
                    }
                }
                _ => {}
            }
        }
        assert_eq!(mermaid_count, 3);
        assert_eq!(svg_count, 1);

        let diagram_svg = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/diagram.svg");
        for mode in [crate::theme::ThemeMode::Light, crate::theme::ThemeMode::Dark] {
            let rendered = crate::svg_render::render_svg_file(&diagram_svg, mode)
                .expect("examples/diagram.svg must render");
            assert_eq!(rendered.logical_width, 680.0);
            assert_eq!(rendered.logical_height, 220.0);
        }
    }

    #[test]
    fn parses_html_video_source_tags_markdown_videos_and_iframes() {
        let md = r#"
<video src="clips/demo.mp4" controls loop muted poster="thumb.png" title="Walkthrough"></video>

<video controls>
  <source src="clips/alt.webm" type="video/webm">
  <source src="clips/alt.mov" type="video/quicktime">
</video>

![Screen recording](clips/recording.mov)

![[demo.mp4|Inline Clip]]

<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ" title="Demo Talk"></iframe>
"#;

        let doc = parse_markdown(md);
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::Video {
                src,
                poster: Some(p),
                caption: Some(c),
                muted: true,
                loop_video: true,
                autoplay: false,
            } if src == "clips/demo.mp4" && p == "thumb.png" && c == "Walkthrough"
        )));
        // Prefers native .mov source over .webm when multiple <source> children exist
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::Video { src, .. } if src == "clips/alt.mov"
        )));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::Video { src, caption: Some(c), .. } if src == "clips/recording.mov" && c == "Screen recording"
        )));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::ObsidianEmbed { target, alias: Some(a) } if target == "demo.mp4" && a == "Inline Clip"
        )));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::VideoEmbed { platform, title: Some(t), .. } if platform == "YouTube" && t == "Demo Talk"
        )));
    }
}
