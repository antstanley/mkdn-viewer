//! Text selection across rendered Markdown, source views and Markdown tables.
//!
//! Each piece of selectable text is a *segment* keyed by `(row, seq)`: the virtual list
//! row it belongs to and its render order within that row. Rendering registers a
//! segment's text, and the [`Tracker`] element records its laid-out [`TextLayout`]
//! after prepaint so mouse positions map to byte offsets. Rows that were never rendered
//! fall back to text the caller derives from the document model. An HTML page registers
//! each paragraph and table cell it paints as a segment of its own.
use gpui::{
    AnyElement, App, Bounds, CursorStyle, Element, Hitbox, HitboxBehavior, ElementId, GlobalElementId, HighlightStyle, Hsla,
    InspectorElementId, IntoElement, LayoutId, Pixels, Point, SharedString, StyledText,
    TextLayout, Window,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use crate::markdown::Block;
use crate::markdown::inline::plain_text;
use crate::ui::html::HtmlPage;

/// A caret position: segment key plus a byte offset into that segment's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub row: usize,
    pub seq: u32,
    pub offset: usize,
}

impl Pos {
    pub const MIN: Pos = Pos { row: 0, seq: 0, offset: 0 };
    pub const MAX: Pos = Pos {
        row: usize::MAX,
        seq: u32::MAX,
        offset: usize::MAX,
    };

    fn key(self) -> (usize, u32) {
        (self.row, self.seq)
    }
}

/// What to insert before a segment when it follows other copied text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sep {
    /// A new paragraph-level block.
    Block,
    /// A new line (list item paragraph, code line, table row).
    Line,
    /// The next cell in the same table row.
    Cell,
    /// A cell this many columns after the previous one, skipping empty and spanned cells.
    Cells(u16),
    /// The first text of a table row, in this column.
    Row(u16),
}

impl Sep {
    pub fn push_to(self, out: &mut String) {
        let (start, tabs) = match self {
            Sep::Block => ("\n\n", 0),
            Sep::Line => ("\n", 0),
            Sep::Cell => ("", 1),
            Sep::Cells(n) => ("", n),
            Sep::Row(n) => ("\n", n),
        };
        out.push_str(start);
        out.extend(std::iter::repeat_n('\t', tabs.into()));
    }
}

#[derive(Clone)]
struct Segment {
    text: SharedString,
    sep: Sep,
}

#[derive(Clone)]
struct Live {
    key: (usize, u32),
    layout: LiveLayout,
    bounds: Bounds<Pixels>,
}

/// Maps window positions to byte offsets in a painted segment.
#[derive(Clone)]
enum LiveLayout {
    Text(TextLayout),
    Html {
        page: Rc<HtmlPage>,
        segment: usize,
        /// Window position of the page's top left corner.
        origin: Point<Pixels>,
    },
}

impl LiveLayout {
    fn offset_at(&self, point: Point<Pixels>) -> usize {
        match self {
            Self::Text(layout) => layout
                .index_for_position(point)
                .unwrap_or_else(|i| i)
                .min(layout.len()),
            Self::Html {
                page,
                segment,
                origin,
            } => page.offset_at(*segment, point - *origin),
        }
    }
}

#[derive(Default)]
struct Registry {
    /// Segment text for every row rendered since the document loaded.
    rows: HashMap<usize, Vec<Segment>>,
    /// Segments painted in the latest frame, for hit testing.
    live: Vec<Live>,
}

/// Selection state owned by the viewer.
#[derive(Default)]
pub struct TextSelection {
    registry: Rc<RefCell<Registry>>,
    pub anchor: Option<Pos>,
    pub head: Option<Pos>,
    pub dragging: bool,
    /// Bounds of the scrolling text pane, used to auto-scroll while dragging.
    pub viewport: Rc<Cell<Bounds<Pixels>>>,
}

impl TextSelection {
    /// Drops all selection and segment state, for example when the document changes.
    pub fn reset(&mut self) {
        let mut reg = self.registry.borrow_mut();
        reg.rows.clear();
        reg.live.clear();
        drop(reg);
        self.clear();
    }

    pub fn clear(&mut self) {
        self.anchor = None;
        self.head = None;
        self.dragging = false;
    }

    /// The ordered selection, or `None` when nothing (or an empty range) is selected.
    pub fn range(&self) -> Option<(Pos, Pos)> {
        let (a, h) = (self.anchor?, self.head?);
        if a == h {
            return None;
        }
        Some(if a < h { (a, h) } else { (h, a) })
    }

    pub fn has_selection(&self) -> bool {
        self.range().is_some()
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Pos::MIN);
        self.head = Some(Pos::MAX);
        self.dragging = false;
    }

    /// Starts the render pass for a frame: clears hit-test data and publishes the current
    /// selection to segment rendering.
    pub fn begin_frame(&self, color: Hsla) {
        self.registry.borrow_mut().live.clear();
        let range = self.range();
        SESSION.with(|s| {
            *s.borrow_mut() = Some(Session {
                registry: self.registry.clone(),
                range,
                color,
                row: None,
                next: 0,
            });
        });
    }

    /// Window bounds of the painted segment containing `text`.
    #[cfg(test)]
    pub fn find(&self, text: &str) -> Option<Bounds<Pixels>> {
        let registry = self.registry.borrow();
        let live = registry.live.iter().find(|live| {
            let segment = registry.rows.get(&live.key.0).and_then(|r| r.get(live.key.1 as usize));
            segment.is_some_and(|s| s.text.contains(text))
        })?;
        Some(live.bounds)
    }

    /// Maps a window position to a caret position. With `exact`, the point must fall
    /// inside a painted segment; otherwise the nearest painted segment is used.
    pub fn hit(&self, point: Point<Pixels>, exact: bool) -> Option<Pos> {
        let reg = self.registry.borrow();
        let best = if exact {
            reg.live
                .iter()
                .filter(|l| l.bounds.contains(&point))
                .min_by_key(|l| l.key)?
        } else {
            reg.live.iter().min_by(|a, b| {
                let da = distance(a.bounds, point);
                let db = distance(b.bounds, point);
                da.partial_cmp(&db)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.key.cmp(&b.key))
            })?
        };
        Some(Pos {
            row: best.key.0,
            seq: best.key.1,
            offset: best.layout.offset_at(point),
        })
    }

    /// Byte range of the word around `pos` in its segment.
    pub fn word_at(&self, pos: Pos) -> Option<(Pos, Pos)> {
        let reg = self.registry.borrow();
        let seg = reg.rows.get(&pos.row)?.get(pos.seq as usize)?;
        let r = word_range(&seg.text, pos.offset);
        Some((Pos { offset: r.start, ..pos }, Pos { offset: r.end, ..pos }))
    }

    /// The whole segment containing `pos` (a paragraph, table cell or source line).
    pub fn segment_at(&self, pos: Pos) -> Option<(Pos, Pos)> {
        let reg = self.registry.borrow();
        let seg = reg.rows.get(&pos.row)?.get(pos.seq as usize)?;
        Some((
            Pos { offset: 0, ..pos },
            Pos {
                offset: seg.text.len(),
                ..pos
            },
        ))
    }

    /// Text of the current selection. `row_count` bounds the rows, and `fallback`
    /// supplies text for rows that have never been rendered.
    pub fn text(
        &self,
        row_count: usize,
        fallback_sep: Sep,
        mut fallback: impl FnMut(usize) -> Option<String>,
    ) -> Option<String> {
        let (start, end) = self.range()?;
        if row_count == 0 || start.row >= row_count {
            return None;
        }
        let reg = self.registry.borrow();
        let mut out = String::new();
        let last_row = end.row.min(row_count - 1);
        for row in start.row..=last_row {
            match reg.rows.get(&row) {
                Some(segs) => {
                    for (seq, seg) in segs.iter().enumerate() {
                        let key = (row, seq as u32);
                        let Some(r) = clip(key, seg.text.len(), start, end) else {
                            continue;
                        };
                        let piece = seg.text.get(r).unwrap_or_default();
                        if !out.is_empty() {
                            seg.sep.push_to(&mut out);
                        }
                        out.push_str(piece);
                    }
                }
                None => {
                    if let Some(text) = fallback(row).filter(|t| !t.is_empty()) {
                        if !out.is_empty() {
                            fallback_sep.push_to(&mut out);
                        }
                        out.push_str(&text);
                    }
                }
            }
        }
        let cleaned: String = out
            .chars()
            // Inline code padding, and images inside HTML text.
            .filter(|&c| !matches!(c, '\u{202F}' | '\u{FFFC}'))
            .collect();
        (!cleaned.is_empty()).then_some(cleaned)
    }
}

fn distance(bounds: Bounds<Pixels>, p: Point<Pixels>) -> (f32, f32) {
    let (x, y) = (f32::from(p.x), f32::from(p.y));
    let (l, r) = (f32::from(bounds.left()), f32::from(bounds.right()));
    let (t, b) = (f32::from(bounds.top()), f32::from(bounds.bottom()));
    let dy = (t - y).max(y - b).max(0.0);
    let dx = (l - x).max(x - r).max(0.0);
    (dy, dx)
}

/// The part of segment `key` (with `len` bytes) covered by `start..end`.
fn clip(key: (usize, u32), len: usize, start: Pos, end: Pos) -> Option<Range<usize>> {
    let s = match start.key().cmp(&key) {
        std::cmp::Ordering::Less => 0,
        std::cmp::Ordering::Equal => start.offset.min(len),
        std::cmp::Ordering::Greater => return None,
    };
    let e = match end.key().cmp(&key) {
        std::cmp::Ordering::Greater => len,
        std::cmp::Ordering::Equal => end.offset.min(len),
        std::cmp::Ordering::Less => return None,
    };
    (s < e).then_some(s..e)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_range(text: &str, offset: usize) -> Range<usize> {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    // Prefer the character under the caret, then the one before it.
    let under = text[offset..].chars().next();
    let before = text[..offset].chars().next_back();
    let class = match (under, before) {
        (Some(c), _) if is_word_char(c) => true,
        (_, Some(c)) if is_word_char(c) => true,
        (Some(_), _) => false,
        _ => return offset..offset,
    };
    if !class {
        let len = under.map_or(0, char::len_utf8);
        return offset..offset + len;
    }
    let start = text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word_char(*c))
        .last()
        .map_or(offset, |(i, _)| i);
    let end = text[offset..]
        .char_indices()
        .find(|(_, c)| !is_word_char(*c))
        .map_or(text.len(), |(i, _)| offset + i);
    start..end
}

struct Session {
    registry: Rc<RefCell<Registry>>,
    range: Option<(Pos, Pos)>,
    color: Hsla,
    row: Option<usize>,
    next: u32,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Renders `f` as virtual row `row`: text rendered inside becomes selectable.
pub fn row<R>(row: usize, f: impl FnOnce() -> R) -> R {
    let previous = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        session.registry.borrow_mut().rows.insert(row, Vec::new());
        let prev = (session.row, session.next);
        session.row = Some(row);
        session.next = 0;
        Some(prev)
    });
    let result = f();
    if let Some((prev_row, prev_next)) = previous {
        SESSION.with(|s| {
            if let Some(session) = s.borrow_mut().as_mut() {
                session.row = prev_row;
                session.next = prev_next;
            }
        });
    }
    result
}

/// Builds a styled text element, registering it as a selectable segment when rendered
/// inside [`row`]. `wrap` may turn the `StyledText` into another element, such as an
/// `InteractiveText` for links.
pub fn text(
    text: impl Into<SharedString>,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    font_overrides: Vec<(Range<usize>, SharedString)>,
    sep: Sep,
    wrap: impl FnOnce(StyledText) -> AnyElement,
) -> AnyElement {
    let text: SharedString = text.into();
    let registered = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        let row = session.row?;
        let seq = session.next;
        session.next += 1;
        session
            .registry
            .borrow_mut()
            .rows
            .entry(row)
            .or_default()
            .push(Segment {
                text: text.clone(),
                sep,
            });
        let selected = session
            .range
            .and_then(|(start, end)| clip((row, seq), text.len(), start, end));
        Some(((row, seq), selected, session.color, session.registry.clone()))
    });

    let Some((key, selected, color, registry)) = registered else {
        return wrap(build(text, highlights, font_overrides));
    };
    let highlights = match selected {
        Some(range) => overlay(highlights, range, color),
        None => highlights,
    };
    let styled = build(text, highlights, font_overrides);
    let layout = styled.layout().clone();
    Tracker {
        inner: wrap(styled),
        key,
        layout,
        registry,
    }
    .into_any_element()
}

/// The segments of an HTML page, registered as part of the current [`row`].
pub struct HtmlSegments {
    row: usize,
    first: u32,
    range: Option<(Pos, Pos)>,
    pub color: Hsla,
    registry: Rc<RefCell<Registry>>,
}

/// Makes an HTML page's text selectable when rendered inside [`row`].
pub fn html(segments: &[crate::html::Segment]) -> Option<HtmlSegments> {
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut()?;
        let row = session.row?;
        let first = session.next;
        session.next += segments.len() as u32;
        session
            .registry
            .borrow_mut()
            .rows
            .entry(row)
            .or_default()
            .extend(segments.iter().map(|seg| Segment {
                text: seg.text.clone(),
                sep: seg.sep,
            }));
        Some(HtmlSegments {
            row,
            first,
            range: session.range,
            color: session.color,
            registry: session.registry.clone(),
        })
    })
}

impl HtmlSegments {
    /// The selected bytes of segment `index`, which holds `len` bytes.
    pub fn selected(&self, index: usize, len: usize) -> Option<Range<usize>> {
        let (start, end) = self.range?;
        clip((self.row, self.first + index as u32), len, start, end)
    }

    /// Records a painted segment for hit testing.
    pub fn painted(
        &self,
        page: &Rc<HtmlPage>,
        segment: usize,
        origin: Point<Pixels>,
        bounds: Bounds<Pixels>,
    ) {
        self.registry.borrow_mut().live.push(Live {
            key: (self.row, self.first + segment as u32),
            layout: LiveLayout::Html {
                page: page.clone(),
                segment,
                origin,
            },
            bounds,
        });
    }
}

fn build(
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    font_overrides: Vec<(Range<usize>, SharedString)>,
) -> StyledText {
    let mut st = StyledText::new(text);
    if !highlights.is_empty() {
        st = st.with_highlights(highlights);
    }
    if !font_overrides.is_empty() {
        st = st.with_font_family_overrides(font_overrides);
    }
    st
}

/// Adds a selection background to `sel`, splitting the sorted, non-overlapping
/// `highlights` at its edges.
fn overlay(
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    sel: Range<usize>,
    color: Hsla,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut out = Vec::with_capacity(highlights.len() + 3);
    let mut push = |range: Range<usize>, style: HighlightStyle| {
        let cuts = [
            range.start..range.end.min(sel.start),
            range.start.max(sel.start)..range.end.min(sel.end),
            range.start.max(sel.end)..range.end,
        ];
        for (i, part) in cuts.into_iter().enumerate() {
            if part.start < part.end {
                let mut st = style;
                if i == 1 {
                    st.background_color = Some(color);
                }
                out.push((part, st));
            }
        }
    };
    let mut cursor = 0;
    for (range, style) in highlights {
        if cursor < range.start && cursor < sel.end && range.start > sel.start {
            push(cursor.max(sel.start)..range.start, HighlightStyle::default());
        }
        cursor = range.end;
        push(range, style);
    }
    if cursor < sel.end {
        push(cursor.max(sel.start)..sel.end, HighlightStyle::default());
    }
    out
}

/// Records the laid-out bounds of a selectable segment for hit testing.
struct Tracker {
    inner: AnyElement,
    key: (usize, u32),
    layout: TextLayout,
    registry: Rc<RefCell<Registry>>,
}

impl Element for Tracker {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.inner.prepaint(window, cx);
        self.registry.borrow_mut().live.push(Live {
            key: self.key,
            layout: LiveLayout::Text(self.layout.clone()),
            bounds,
        });
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Set before the inner element paints so link hand cursors take precedence.
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        self.inner.paint(window, cx);
    }
}

/// Plain text of a Markdown block (optionally only list items `items`), used for rows
/// that have not been rendered yet.
pub fn block_text(block: &Block, items: Option<Range<usize>>) -> String {
    let mut out = String::new();
    push_block(block, items, &mut out);
    out
}

fn push_blocks(blocks: &[Block], sep: &str, out: &mut String) {
    let begin = out.len();
    for b in blocks {
        let start = out.len();
        if start > begin {
            out.push_str(sep);
        }
        let len = out.len();
        push_block(b, None, out);
        if out.len() == len {
            out.truncate(start);
        }
    }
}

fn push_block(block: &Block, items: Option<Range<usize>>, out: &mut String) {
    match block {
        Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
            out.push_str(&plain_text(inlines))
        }
        Block::CodeBlock { code, .. } => out.push_str(code.trim_end_matches('\n')),
        Block::DisplayMath { pretty, .. } => out.push_str(pretty),
        Block::Html { source, text } => {
            out.push_str(&crate::html::plain_text(source).unwrap_or_else(|| text.clone()))
        }
        Block::BlockQuote(blocks)
        | Block::Callout { blocks, .. }
        | Block::Details {
            body_blocks: blocks,
            ..
        } => push_blocks(blocks, "\n", out),
        Block::List { items: list, .. } => {
            let range = items.unwrap_or(0..list.len());
            let end = range.end.min(list.len());
            for item in &list[range.start.min(end)..end] {
                let start = out.len();
                if !out.is_empty() {
                    out.push('\n');
                }
                let len = out.len();
                push_blocks(&item.blocks, "\n", out);
                if out.len() == len {
                    out.truncate(start);
                }
            }
        }
        Block::Table(table) => {
            let rows = std::iter::once(&table.headers)
                .filter(|h| !h.is_empty())
                .chain(&table.rows);
            for (i, row) in rows.enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                for (c, cell) in row.iter().enumerate() {
                    if c > 0 {
                        out.push('\t');
                    }
                    out.push_str(&plain_text(cell));
                }
            }
        }
        Block::Mermaid { .. }
        | Block::InlineSvg { .. }
        | Block::Image { .. }
        | Block::Video { .. }
        | Block::VideoEmbed { .. }
        | Block::ObsidianEmbed { .. }
        | Block::ThematicBreak => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(row: usize, seq: u32, offset: usize) -> Pos {
        Pos { row, seq, offset }
    }

    fn sel_with(rows: &[(usize, &[(&str, Sep)])]) -> TextSelection {
        let sel = TextSelection::default();
        {
            let mut reg = sel.registry.borrow_mut();
            for (row, segs) in rows {
                reg.rows.insert(
                    *row,
                    segs.iter()
                        .map(|(t, sep)| Segment {
                            text: SharedString::from(t.to_string()),
                            sep: *sep,
                        })
                        .collect(),
                );
            }
        }
        sel
    }

    #[test]
    fn copies_partial_segments_across_rows_and_cells() {
        let mut sel = sel_with(&[
            (0, &[("Hello world", Sep::Block)]),
            (1, &[("a", Sep::Line), ("b", Sep::Cell), ("c", Sep::Line), ("d", Sep::Cell)]),
        ]);
        sel.anchor = Some(pos(0, 0, 6));
        sel.head = Some(pos(1, 3, 1));
        assert_eq!(sel.text(2, Sep::Block, |_| None).unwrap(), "world\na\tb\nc\td");

        // Reversed drag gives the same text.
        sel.anchor = Some(pos(1, 1, 1));
        sel.head = Some(pos(0, 0, 0));
        assert_eq!(sel.text(2, Sep::Block, |_| None).unwrap(), "Hello world\na\tb");
    }

    #[test]
    fn unrendered_rows_use_fallback_text() {
        let mut sel = sel_with(&[(0, &[("first", Sep::Block)]), (2, &[("third", Sep::Block)])]);
        sel.select_all();
        let text = sel.text(3, Sep::Block, |row| (row == 1).then(|| "second".to_string()));
        assert_eq!(text.unwrap(), "first\n\nsecond\n\nthird");
    }

    #[test]
    fn copied_text_drops_inline_code_padding() {
        let mut sel = sel_with(&[(0, &[("run \u{202F}cargo\u{202F} now", Sep::Block)])]);
        sel.select_all();
        assert_eq!(sel.text(1, Sep::Block, |_| None).unwrap(), "run cargo now");
    }

    #[test]
    fn empty_selection_is_none() {
        let mut sel = sel_with(&[(0, &[("x", Sep::Block)])]);
        sel.anchor = Some(pos(0, 0, 1));
        sel.head = Some(pos(0, 0, 1));
        assert!(sel.range().is_none());
        assert!(sel.text(1, Sep::Block, |_| None).is_none());
    }

    #[test]
    fn markdown_fallback_text() {
        let doc = crate::markdown::parse_markdown(
            "| A | B |\n|---|---|\n| 1 | **2** |\n\n- one\n- two\n- three\n",
        );
        assert_eq!(block_text(&doc.blocks[0], None), "A\tB\n1\t2");
        assert_eq!(block_text(&doc.blocks[1], Some(1..3)), "two\nthree");
    }

    #[test]
    fn word_ranges() {
        assert_eq!(word_range("foo bar_baz qux", 6), 4..11);
        assert_eq!(word_range("foo bar", 3), 0..3);
        assert_eq!(word_range("foo, bar", 3), 0..3);
        assert_eq!(word_range("a  b", 2), 2..3);
        assert_eq!(word_range("héllo wörld", 8), 7..13);
    }

    #[test]
    fn overlay_splits_highlights_and_fills_gaps() {
        let red = HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            ..Default::default()
        };
        let color = gpui::black();
        let out = overlay(vec![(2..6, red), (8..10, red)], 4..9, color);
        let ranges: Vec<_> = out.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, [2..4, 4..6, 6..8, 8..9, 9..10]);
        let selected: Vec<_> = out
            .iter()
            .map(|(_, s)| s.background_color.is_some())
            .collect();
        assert_eq!(selected, [false, true, true, true, false]);
        assert_eq!(out[1].1.font_weight, Some(gpui::FontWeight::BOLD));

        let plain = overlay(Vec::new(), 1..3, color);
        assert_eq!(plain.len(), 1);
        assert_eq!(plain[0].0, 1..3);
    }
}
