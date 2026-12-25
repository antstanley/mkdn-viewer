//! Lays out and rasterizes HTML and CSS with Blitz. There is no script engine, so
//! `<script>` content never runs, and `<iframe>`s are not loaded.
//!
//! A [`Page`] knows nothing about GPUI elements. It exposes a size, pixels for any region,
//! its text as ordered [`Segment`]s for selection, and its clickable [`Area`]s. All of its
//! coordinates are logical pixels from the top left of the page.
mod load;

pub use load::Loader;

use crate::ui::selection::Sep;
use anyrender::{PaintScene as _, render_to_buffer};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::node::TextLayout;
use blitz_dom::{
    DocumentConfig, FontContext, Node, NodeId, QualName, UserAgentStylesheet, local_name, ns,
};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use gpui::SharedString;
use parley::{Affinity, Cursor, PositionedLayoutItem, Selection};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

/// Larger sources are not laid out. Layout blocks the window, for up to about two seconds at
/// this size.
pub const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
/// Style, layout and painting recurse over the tree, so its depth is limited and they get a
/// stack that fits the deepest page allowed.
const MAX_DEPTH: usize = 256;
const STACK_BYTES: usize = 64 * 1024 * 1024;
/// Blitz does not load iframes in documents nested this deep.
const NO_IFRAMES: usize = usize::MAX;

/// Runs engine code, turning a panic into `None`.
pub(super) fn guard<R>(f: impl FnOnce() -> R) -> Option<R> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

/// [`guard`] for calls that recurse over the document.
fn guard_deep<R>(f: impl FnOnce() -> R) -> Option<R> {
    stacker::grow(STACK_BYTES, || guard(f))
}

/// System fonts plus the bundled code fonts. Discovery is slow, so it happens once.
static FONTS: LazyLock<FontContext> = LazyLock::new(|| {
    let mut fonts = FontContext::new();
    for data in crate::fonts::bundled() {
        fonts
            .collection
            .register_fonts(Vec::from(data).into(), None);
    }
    // List and disclosure markers.
    fonts
        .collection
        .register_fonts(blitz_dom::BULLET_FONT.to_vec().into(), None);
    fonts
});

/// Loads the shared font list. Call from a background thread before the first page.
pub fn warm_up() {
    LazyLock::force(&FONTS);
}

/// Decodes an HTML file the way browsers do: UTF-8, or else the declared encoding.
pub fn decode(bytes: Vec<u8>) -> String {
    let bytes = match String::from_utf8(bytes) {
        Ok(mut text) => {
            if text.starts_with('\u{feff}') {
                text.remove(0);
            }
            return text;
        }
        Err(err) => err.into_bytes(),
    };
    static CHARSET: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
        regex::bytes::Regex::new(r#"(?i-u)<meta[^>]+charset\s*=\s*["']?([a-z0-9_:.-]+)"#).unwrap()
    });
    let head = &bytes[..bytes.len().min(4096)];
    let encoding = CHARSET
        .captures(head)
        .and_then(|c| encoding_rs::Encoding::for_label(&c[1]))
        .unwrap_or(encoding_rs::WINDOWS_1252);
    // A byte order mark overrides the declaration.
    encoding.decode(&bytes).0.into_owned()
}

/// The area a page is laid out for, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub width: f32,
    /// Height of `100vh`. The page itself is as tall as its content.
    pub height: f32,
    /// Device pixels per logical pixel.
    pub scale: f32,
    /// Magnification of the page's CSS pixels.
    pub zoom: f32,
    pub dark: bool,
}

impl View {
    /// Device pixels per CSS pixel.
    fn density(self) -> f32 {
        self.scale * self.zoom
    }

    fn viewport(self) -> Viewport {
        let px = |n: f32| (n * self.scale).round().clamp(1.0, 32_000.0) as u32;
        Viewport::new(
            px(self.width),
            px(self.height),
            self.density(),
            if self.dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            },
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One run of selectable text: a paragraph, a table cell or a list item.
pub struct Segment {
    pub text: SharedString,
    pub sep: Sep,
    pub bounds: Rect,
    node: NodeId,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// The `href` as written in the page.
    Link(String),
    /// Opens or closes a `<details>` element.
    Toggle(NodeId),
}

pub struct Area {
    pub bounds: Rect,
    pub action: Action,
}

pub struct Page {
    doc: HtmlDocument,
    view: View,
    /// Paint on white, like a browser, instead of leaving the background transparent.
    opaque: bool,
    arrived: Arc<AtomicBool>,
    /// Counts changes to the document itself, as opposed to its view.
    epoch: u64,
    size: (f32, f32),
    /// Sizes in other views, since finding the layout of a window tries several widths.
    sizes: Vec<(View, (f32, f32))>,
    segments: Vec<Segment>,
    areas: Vec<Area>,
}

impl Page {
    /// Parses and lays out `source`. `path` is the file that relative URLs refer to, and
    /// `theme` is an extra user-agent stylesheet that the page's own styles override.
    pub fn new(
        source: &str,
        path: Option<&Path>,
        theme: Option<UserAgentStylesheet>,
        opaque: bool,
        view: View,
        loader: &Loader,
    ) -> Result<Self, String> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err("This page is too large to preview.".into());
        }
        let net = loader.for_page();
        let arrived = net.arrived.clone();
        guard_deep(|| {
            let mut sheets = vec![UserAgentStylesheet::default_sheet()];
            sheets.extend(theme);
            let doc = HtmlDocument::from_html(
                source,
                DocumentConfig {
                    base_url: path
                        .and_then(|p| url::Url::from_file_path(p).ok())
                        .map(String::from),
                    net_provider: Some(Arc::new(net)),
                    viewport: Some(view.viewport()),
                    ua_stylesheets: sheets,
                    font_ctx: Some(FONTS.clone()),
                    subdocument_depth: NO_IFRAMES,
                    // Incremental layout keeps the old overflow when only the width changes.
                    incremental: Some(false),
                    ..Default::default()
                },
            );
            if too_deep(&doc) {
                return Err("This page is nested too deeply to preview.".to_string());
            }
            let mut page = Self {
                doc,
                view,
                opaque,
                arrived,
                epoch: 0,
                size: (0.0, 0.0),
                sizes: Vec::new(),
                segments: Vec::new(),
                areas: Vec::new(),
            };
            page.layout();
            Ok(page)
        })
        .unwrap_or_else(|| Err("The HTML engine could not render this page.".into()))
    }

    /// Lays the page out again if `view` changed or a resource arrived. Returns `None`
    /// when the engine fails, after which the page must not be used.
    pub fn update(&mut self, view: View) -> Option<()> {
        let arrived = self.arrived.swap(false, Ordering::AcqRel);
        if view == self.view && !arrived {
            return Some(());
        }
        guard_deep(|| {
            if arrived {
                self.changed();
            }
            if view != self.view {
                self.view = view;
                self.doc.set_viewport(view.viewport());
            }
            self.layout();
        })
    }

    /// The size the page has in `view`. May leave the page in that view.
    pub fn measure(&mut self, view: View) -> Option<(f32, f32)> {
        if !self.arrived.load(Ordering::Acquire)
            && let Some((_, size)) = self.sizes.iter().find(|(v, _)| *v == view)
        {
            return Some(*size);
        }
        self.update(view)?;
        Some(self.size)
    }

    fn changed(&mut self) {
        self.epoch += 1;
        self.sizes.clear();
    }

    /// Runs a click on `areas()[index]` that the page handles itself.
    pub fn toggle(&mut self, details: NodeId) -> Option<()> {
        guard_deep(|| {
            let name = QualName::new(None, ns!(), local_name!("open"));
            let open = self
                .doc
                .get_node(details)
                .is_some_and(|n| n.attr(local_name!("open")).is_some());
            let mut mutator = self.doc.mutate();
            if open {
                mutator.clear_attribute(details, name);
            } else {
                mutator.set_attribute(details, name, "");
            }
            drop(mutator);
            self.changed();
            self.layout();
        })
    }

    /// Identifies the page's pixels: equal versions of a page look the same.
    pub fn version(&self) -> u64 {
        let View {
            width,
            height,
            scale,
            zoom,
            dark,
        } = self.view;
        let mut hasher = DefaultHasher::new();
        (self.epoch, [width, height, scale, zoom].map(f32::to_bits), dark).hash(&mut hasher);
        hasher.finish()
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn areas(&self) -> &[Area] {
        &self.areas
    }

    /// Distance from the top of the page to the element a `#fragment` refers to.
    pub fn anchor_y(&self, fragment: &str) -> Option<f32> {
        let node = self.doc.get_node(self.doc.get_fragment_target(fragment)?)?;
        Some(node.absolute_position(0.0, 0.0).y * self.view.zoom)
    }

    /// Premultiplied BGRA pixels of a region given in device pixels.
    pub fn render(&mut self, x: u32, y: u32, w: u32, h: u32) -> Option<Vec<u8>> {
        guard_deep(|| {
            let density = f64::from(self.view.density());
            self.doc.set_viewport_scroll(blitz_dom::Point {
                x: f64::from(x) / density,
                y: f64::from(y) / density,
            });
            let opaque = self.opaque;
            let doc = &mut self.doc;
            let mut pixels = render_to_buffer::<VelloCpuImageRenderer, _>(
                |scene| {
                    if opaque {
                        scene.fill(
                            peniko::Fill::NonZero,
                            Default::default(),
                            peniko::Color::WHITE,
                            None,
                            &peniko::kurbo::Rect::new(0.0, 0.0, w.into(), h.into()),
                            anyrender::AntiAliasing::Enabled,
                        );
                    }
                    blitz_paint::paint_scene(scene, doc, 1.0, w, h, 0, 0);
                },
                w,
                h,
            );
            doc.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 0.0 });
            for px in pixels.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            pixels
        })
    }

    /// Byte offset in a segment's text nearest to a point on the page.
    pub fn offset_at(&self, segment: usize, x: f32, y: f32) -> usize {
        let Some(seg) = self.segments.get(segment) else {
            return 0;
        };
        let zoom = self.view.zoom;
        guard(|| {
            let text = self.text_layout(seg.node)?;
            let scale = text.layout.scale();
            let (x, y) = ((x - seg.bounds.x) / zoom, (y - seg.bounds.y) / zoom);
            Some(Cursor::from_point(&text.layout, x * scale, y * scale).index())
        })
        .flatten()
        .unwrap_or(0)
        .min(seg.text.len())
    }

    /// Rectangles covering `range` of a segment's text.
    pub fn highlight(&self, segment: usize, range: Range<usize>) -> Vec<Rect> {
        let Some(seg) = self.segments.get(segment) else {
            return Vec::new();
        };
        let zoom = self.view.zoom;
        guard(|| {
            let mut out = Vec::new();
            let Some(text) = self.text_layout(seg.node) else {
                return out;
            };
            let layout = &text.layout;
            let k = zoom / layout.scale();
            Selection::new(
                Cursor::from_byte_index(layout, range.start, Affinity::Downstream),
                Cursor::from_byte_index(layout, range.end, Affinity::Upstream),
            )
            .geometry_with(layout, |b, _| {
                out.push(Rect {
                    x: seg.bounds.x + b.x0 as f32 * k,
                    y: seg.bounds.y + b.y0 as f32 * k,
                    w: (b.x1 - b.x0) as f32 * k,
                    h: (b.y1 - b.y0) as f32 * k,
                })
            });
            out
        })
        .unwrap_or_default()
    }

    fn text_layout(&self, node: NodeId) -> Option<&TextLayout> {
        self.doc
            .get_node(node)?
            .element_data()?
            .inline_layout_data
            .as_deref()
    }

    fn layout(&mut self) {
        self.doc.resolve_at_frame_time();
        if self.unpin_fixed_elements() {
            self.doc.resolve_at_frame_time();
        }
        self.find_size();
        if self.sizes.len() >= 8 {
            self.sizes.remove(0);
        }
        self.sizes.push((self.view, self.size));
        self.collect_text_and_areas();
    }

    /// Pages are painted in tiles rather than in a scrolling viewport, so a fixed element
    /// would repeat in every tile. Place it once, where it is before any scrolling.
    fn unpin_fixed_elements(&mut self) -> bool {
        let fixed: Vec<NodeId> = self
            .descendants()
            .filter(|n| n.element_data().is_some())
            .filter(|n| format!("{:?}", n.position()) == "Fixed")
            .map(|n| n.id)
            .collect();
        let mut mutator = self.doc.mutate();
        for &id in &fixed {
            mutator.set_style_property(id, "position", "absolute");
        }
        !fixed.is_empty()
    }

    fn find_size(&mut self) {
        let zoom = self.view.zoom;
        let Some(root) = self.doc.try_root_element() else {
            self.size = (0.0, 0.0);
            return;
        };
        let box_size = root.final_layout().size;
        let overflow = *root.scrollable_overflow();
        let density = f64::from(self.view.density());
        let extent = |content: f32, overflow: f64| {
            // Tolerate sub-pixel overflow, and ignore absurd sizes from hostile styles.
            let overflow = (overflow / density) as f32;
            let css = if overflow > content + 1.0 { overflow } else { content };
            (css * zoom).clamp(0.0, 2_000_000.0)
        };
        self.size = (
            extent(box_size.width, overflow.x1),
            extent(box_size.height, overflow.y1),
        );
    }

    fn descendants(&self) -> impl Iterator<Item = &Node> {
        let mut stack: Vec<NodeId> = self.doc.try_root_element().map(|n| n.id).into_iter().collect();
        std::iter::from_fn(move || {
            loop {
                let node = self.doc.get_node(stack.pop()?);
                if let Some(node) = node {
                    stack.extend(node.children.iter().rev());
                    return Some(node);
                }
            }
        })
    }

    fn ancestors<'a>(&'a self, node: &'a Node) -> impl Iterator<Item = &'a Node> {
        std::iter::successors(Some(node), |n| self.doc.get_node(n.parent?))
    }

    fn collect_text_and_areas(&mut self) {
        let zoom = self.view.zoom;
        let columns = self.table_columns();
        let mut segments = Vec::new();
        let mut areas: Vec<Area> = Vec::new();
        let mut previous: Option<Place> = None;

        // Anonymous boxes exist only in the layout tree, so walk that.
        let mut stack: Vec<NodeId> = self.doc.try_root_element().map(|n| n.id).into_iter().collect();
        while let Some(node) = stack.pop().and_then(|id| self.doc.get_node(id)) {
            match &*node.layout_children.borrow() {
                Some(children) => stack.extend(children.iter().rev()),
                None => stack.extend(node.children.iter().rev()),
            }
            let Some(element) = node.element_data() else {
                continue;
            };
            let boxed = node.final_layout();
            let at = node.absolute_position(0.0, 0.0);
            let replaced = matches!(&*element.name.local, "img" | "svg" | "canvas" | "button");
            if replaced && boxed.size.width > 0.0 && let Some(action) = self.action(node) {
                areas.push(Area {
                    bounds: Rect {
                        x: at.x * zoom,
                        y: at.y * zoom,
                        w: boxed.size.width * zoom,
                        h: boxed.size.height * zoom,
                    },
                    action,
                });
            }
            let Some(text) = element.inline_layout_data.as_deref() else {
                continue;
            };
            if !node.flags.is_inline_root() {
                continue;
            }
            let layout = &text.layout;
            let scale = layout.scale();
            let x = at.x + boxed.padding.left + boxed.border.left + text.content_box_subpixel_offset.x;
            let y = at.y
                + boxed.padding.top
                + boxed.border.top
                + text.block_offset
                + text.content_box_subpixel_offset.y;

            for line in layout.lines() {
                let metrics = line.metrics();
                let (top, bottom) = (metrics.block_min_coord, metrics.block_max_coord);
                for item in line.items() {
                    let PositionedLayoutItem::GlyphRun(run) = item else {
                        continue;
                    };
                    let Some(action) = self
                        .doc
                        .get_node(run.style().brush.id)
                        .and_then(|n| self.action(n))
                    else {
                        continue;
                    };
                    areas.push(Area {
                        bounds: Rect {
                            x: (x + run.offset() / scale) * zoom,
                            y: (y + top / scale) * zoom,
                            w: run.advance() / scale * zoom,
                            h: (bottom - top) / scale * zoom,
                        },
                        action,
                    });
                }
            }

            if text.text.chars().all(|c| c.is_whitespace() || c == INLINE_BOX) {
                continue;
            }
            let place = self.place(node, &columns);
            let inset = boxed.padding.left + boxed.padding.right + boxed.border.left + boxed.border.right;
            segments.push(Segment {
                text: text.text.clone().into(),
                sep: place.separator(previous.as_ref()),
                bounds: Rect {
                    x: x * zoom,
                    y: y * zoom,
                    w: (boxed.size.width - inset).max(layout.width() / scale) * zoom,
                    h: layout.height() / scale * zoom,
                },
                node: node.id,
            });
            previous = Some(place);
        }
        self.segments = segments;
        self.areas = areas;
    }

    /// What clicking on `node` does.
    fn action(&self, node: &Node) -> Option<Action> {
        self.ancestors(node).find_map(|n| {
            let name = &n.element_data()?.name.local;
            if *name == local_name!("a") {
                return n.attr(local_name!("href")).map(|h| Action::Link(h.into()));
            }
            if *name == local_name!("summary") {
                let details = self.doc.get_node(n.parent?)?;
                let is_details = details.element_data()?.name.local == local_name!("details");
                return is_details.then_some(Action::Toggle(details.id));
            }
            None
        })
    }

    /// The row and first column of every table cell, accounting for spans.
    fn table_columns(&self) -> HashMap<NodeId, (NodeId, u16)> {
        let mut columns = HashMap::new();
        let named = |id: &NodeId, names: &[&str]| {
            self.doc
                .get_node(*id)
                .and_then(|n| n.element_data())
                .is_some_and(|e| names.contains(&&*e.name.local))
        };
        for table in self.descendants() {
            if !named(&table.id, &["table"]) {
                continue;
            }
            let mut rows: Vec<NodeId> = Vec::new();
            for child in &table.children {
                if named(child, &["tr"]) {
                    rows.push(*child);
                } else if named(child, &["thead", "tbody", "tfoot"])
                    && let Some(group) = self.doc.get_node(*child)
                {
                    rows.extend(group.children.iter().filter(|c| named(c, &["tr"])));
                }
            }
            // Rows each column is still covered for by a cell above.
            let mut covered: Vec<u16> = Vec::new();
            for row in rows {
                let mut next = vec![0; covered.len()];
                for (n, c) in next.iter_mut().zip(&covered) {
                    *n = c.saturating_sub(1);
                }
                let mut col = 0usize;
                let Some(row_node) = self.doc.get_node(row) else {
                    continue;
                };
                for cell in row_node.children.iter().filter(|c| named(c, &["td", "th"])) {
                    while covered.get(col).is_some_and(|&c| c > 0) {
                        col += 1;
                    }
                    let span = |name| {
                        self.doc
                            .get_node(*cell)
                            .and_then(|n| n.attr(name))
                            .and_then(|v| v.trim().parse::<u16>().ok())
                            .unwrap_or(1)
                    };
                    let width = usize::from(span(local_name!("colspan")).clamp(1, 1000));
                    // `rowspan="0"` reaches the end of the table.
                    let height = match span(local_name!("rowspan")) {
                        0 => u16::MAX,
                        n => n,
                    };
                    columns.insert(*cell, (row, col as u16));
                    if next.len() < col + width {
                        next.resize(col + width, 0);
                    }
                    next[col..col + width].fill(height - 1);
                    col += width;
                }
                covered = next;
            }
        }
        columns
    }

    fn place(&self, node: &Node, columns: &HashMap<NodeId, (NodeId, u16)>) -> Place {
        let mut block = None;
        for n in self.ancestors(node) {
            if let Some(&(row, column)) = columns.get(&n.id) {
                let table = self
                    .ancestors(n)
                    .find(|n| n.element_data().is_some_and(|e| &*e.name.local == "table"))
                    .map(|n| n.id);
                return Place {
                    cell: Some((table, row, n.id, column)),
                    block,
                };
            }
            if block.is_none()
                && let Some(e) = n.element_data()
                && matches!(
                    &*e.name.local,
                    "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "blockquote" | "caption"
                )
            {
                block = Some(n.id);
            }
        }
        Place { cell: None, block }
    }
}

/// Stands for an image or other box inside text.
const INLINE_BOX: char = blitz_dom::node::INLINE_BOX_CHAR;

/// Where a segment sits, used to separate it from the previous one when copied.
struct Place {
    /// Table, row, cell and column.
    cell: Option<(Option<NodeId>, NodeId, NodeId, u16)>,
    /// The nearest paragraph-like ancestor.
    block: Option<NodeId>,
}

impl Place {
    fn separator(&self, previous: Option<&Place>) -> Sep {
        let Some(prev) = previous else {
            return Sep::Block;
        };
        match (self.cell, prev.cell) {
            (Some((table, row, cell, col)), Some((prev_table, prev_row, prev_cell, prev_col))) => {
                if cell == prev_cell {
                    Sep::Line
                } else if row == prev_row {
                    Sep::Cells(col.saturating_sub(prev_col).max(1))
                } else if table == prev_table {
                    Sep::Row(col)
                } else {
                    Sep::Block
                }
            }
            (None, None) if self.block.is_none() && prev.block.is_none() => Sep::Line,
            _ => Sep::Block,
        }
    }
}

fn too_deep(doc: &HtmlDocument) -> bool {
    let mut stack = vec![(doc.root_node().id, 0)];
    while let Some((id, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            return true;
        }
        if let Some(node) = doc.get_node(id) {
            stack.extend(node.children.iter().map(|c| (*c, depth + 1)));
        }
    }
    false
}

/// The text an HTML fragment would copy as, for blocks that have not been rendered.
pub fn plain_text(source: &str) -> Option<String> {
    let view = View {
        width: 1000.0,
        height: 800.0,
        scale: 1.0,
        zoom: 1.0,
        dark: false,
    };
    let page = Page::new(source, None, None, false, view, &Loader::offline()).ok()?;
    let mut out = String::new();
    for seg in page.segments() {
        if !out.is_empty() {
            seg.sep.push_to(&mut out);
        }
        out.push_str(&seg.text);
    }
    out.retain(|c| c != INLINE_BOX);
    Some(out)
}

#[cfg(test)]
mod tests;
