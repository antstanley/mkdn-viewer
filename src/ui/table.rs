use super::{ActiveDocument, ViewerView};
use crate::table_data::records::{Records, Row};
use crate::table_data::{Data, query::Order};
use crate::theme::ThemePalette;
use gpui::{
    ClipboardItem, Context, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ScrollHandle, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

#[cfg(test)]
use std::io::Read;
use std::sync::Arc;
use std::{ops::Range, time::Instant};

const MIN_WIDTH: f32 = 110.;
const FILTER_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linejoin="round"><path d="M3 4h18l-7 9v6l-4 2v-8z"/></svg>"#;
const HIDE_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round"><path d="M3 3l18 18M9 5.5Q16 3 22 12l-3 4M6 7l-4 5q5 9 14 6M10 10a3 3 0 0 0 4 4"/></svg>"#;

struct Resize {
    column: usize,
    origin: f32,
    width: f32,
}

#[derive(Clone, Copy)]
struct Scrollbar {
    thumb: f32,
    travel: f32,
    overflow: f32,
}

impl Scrollbar {
    fn new(pane: f32, total: f32) -> Option<Self> {
        // Ignore rounding error when equal-width columns exactly fill the pane.
        if total - pane < 0.5 || pane <= 0. {
            return None;
        }
        let thumb = (pane * pane / total).max(36.).min(pane - 0.5);
        Some(Self {
            thumb,
            travel: pane - thumb,
            overflow: total - pane,
        })
    }

    fn position(self, left: f32) -> f32 {
        (left / self.overflow).clamp(0., 1.) * self.travel
    }

    fn offset(self, position: f32) -> f32 {
        (position / self.travel).clamp(0., 1.) * self.overflow
    }
}

struct ScrollDrag {
    bar: Scrollbar,
    origin: f32,
}

fn display_value(value: &str) -> String {
    value.replace(['\n', '\r', '\t'], " ")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Cell(usize, usize),
    Row(usize),
    Column(usize),
    All,
}

#[derive(Clone)]
struct Selection {
    anchor: Target,
    rows: Range<usize>,
    cols: Range<usize>,
}

fn span(a: usize, b: usize) -> Range<usize> {
    a.min(b)..a.max(b) + 1
}

pub struct Table {
    headers: Vec<String>,
    records: Arc<Records>,
    order: Order,
    pending: Option<gpui::Task<()>>,
    sizing: std::collections::HashMap<usize, gpui::Task<()>>,
    dirty: bool,
    numeric: Vec<bool>,
    widths: Vec<Option<f32>>,
    resizing: Option<Resize>,
    scrolling: Option<ScrollDrag>,
    show_filters: bool,
    filter_transition: Option<(Instant, f32)>,
    // Selection coordinates index these two projections, never the source records.
    rows: Vec<usize>,
    cols: Vec<usize>,
    sort: Option<(usize, bool)>,
    filters: Vec<String>,
    editing: Option<usize>,
    selection: Option<Selection>,
    dragging: bool,
    vertical: UniformListScrollHandle,
    horizontal: ScrollHandle,
}

fn fit_width<'a>(
    records: impl Iterator<Item = Row<'a>>,
    c: usize,
    name: &str,
    measure: impl Fn(&str, bool) -> f32,
) -> f32 {
    let header = measure(name, true) + 80.;
    records
        .filter_map(|r| r.get(c))
        .map(|v| measure(v, false) + 18.)
        .fold(header.max(MIN_WIDTH), f32::max)
        .ceil()
}

impl Table {
    fn width(&self, c: usize, default: f32) -> f32 {
        self.widths[c].unwrap_or(default)
    }

    pub fn drag_to(&mut self, x: f32) -> bool {
        if let Some(drag) = &self.scrolling {
            let left = drag.bar.offset(x - drag.origin);
            self.horizontal.set_offset(gpui::point(px(-left), px(0.)));
            return true;
        }
        let Some(drag) = &self.resizing else {
            return false;
        };
        self.widths[drag.column] = Some((drag.width + x - drag.origin).max(MIN_WIDTH));
        true
    }

    fn autosize(&mut self, c: usize, cx: &mut Context<ViewerView>) {
        self.resizing = None;
        let records = self.records.clone();
        let header = self.headers[c].clone();
        let fonts = cx.text_system().clone();
        let work = cx.background_executor().spawn(async move {
            let mut width = MIN_WIDTH;
            // The layout cache holds every shaped string until a frame boundary.
            // Give each batch its own cache, independent of the window.
            for start in (0..records.len().max(1)).step_by(512) {
                let batch = records.iter().skip(start).take(512);
                let system = gpui::WindowTextSystem::new(fonts.clone());
                width = width.max(fit_width(batch, c, &header, |value, heading| {
                    let text = display_value(value);
                    if text.is_empty() {
                        return 0.;
                    }
                    let mut font = gpui::font(crate::theme::SF_PRO_FONT);
                    if heading {
                        font.weight = FontWeight::SEMIBOLD;
                    }
                    let run = gpui::TextRun {
                        len: text.len(),
                        font,
                        color: gpui::black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    system.layout_line(text, px(13.), &[run], None).width.into()
                }));
            }
            width
        });
        self.sizing.insert(
            c,
            cx.spawn(async move |view, cx| {
                let width = work.await;
                let _ = view.update(cx, |v, cx| {
                    if let ActiveDocument::Table(t) = &mut v.document {
                        t.widths[c] = Some(width);
                        t.sizing.remove(&c);
                        cx.notify();
                    }
                });
            }),
        );
    }

    fn filter_height(&self) -> f32 {
        let end = if self.show_filters { 30. } else { 0. };
        let Some((start, from)) = self.filter_transition else {
            return end;
        };
        let progress = (start.elapsed().as_secs_f32() / 0.16).min(1.);
        from + (end - from) * progress
    }

    pub fn animate_filters(&mut self, window: &mut Window) {
        if let Some((start, _)) = self.filter_transition {
            if start.elapsed().as_secs_f32() < 0.16 {
                window.request_animation_frame();
            } else {
                self.filter_transition = None;
            }
        }
    }

    fn toggle_filters(&mut self) {
        self.filter_transition = Some((Instant::now(), self.filter_height()));
        self.show_filters = !self.show_filters;
        self.editing = None;
    }

    pub fn end_drag(&mut self) -> bool {
        self.resizing = None;
        self.dragging = false;
        self.scrolling.take().is_some()
    }
}
impl Table {
    #[cfg(test)]
    fn read(input: impl Read, delimiter: u8) -> Result<Self, csv::Error> {
        Data::read(input, delimiter).map(Self::from_data)
    }

    pub(super) fn from_data(data: Data) -> Self {
        let Data {
            headers,
            numeric,
            order,
            records,
        } = data;
        let count = headers.len();
        Self {
            headers,
            numeric,
            order,
            pending: None,
            sizing: Default::default(),
            dirty: false,
            widths: vec![None; count],
            resizing: None,
            scrolling: None,
            show_filters: false,
            filter_transition: None,
            rows: (0..records.len()).collect(),
            records,
            cols: (0..count).collect(),
            sort: None,
            filters: vec![String::new(); count],
            editing: None,
            selection: None,
            dragging: false,
            vertical: Default::default(),
            horizontal: Default::default(),
        }
    }

    pub fn restore_view(&mut self, old: &Self) {
        if self.headers == old.headers {
            self.cols.clone_from(&old.cols);
            self.widths.clone_from(&old.widths);
            self.show_filters = old.show_filters;
            self.sort = old.sort;
            self.filters.clone_from(&old.filters);
            self.editing = old.editing;
            self.refresh();
            self.horizontal = old.horizontal.clone();
            self.vertical = old.vertical.clone();
        }
    }

    fn refresh(&mut self) {
        self.selection = None;
        self.dragging = false;
        self.vertical = Default::default();
        self.pending = None;
        self.dirty = self.records.len() > 2048;
        if !self.dirty {
            self.order = self
                .order
                .sorted(&self.records, self.sort, self.numeric_sort());
            self.rows = self.order.filtered(&self.records, &self.filters);
        }
    }

    fn numeric_sort(&self) -> bool {
        self.sort.is_some_and(|(c, _)| self.numeric[c])
    }

    pub(super) fn update_query(&mut self, cx: &mut Context<ViewerView>) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let records = self.records.clone();
        let order = self.order.clone();
        let sort = self.sort;
        let filters = self.filters.clone();
        let numeric = self.numeric_sort();
        let debounce = self.editing.is_some();
        // Replacing this task cancels the timer or drops the previous result.
        self.pending = Some(cx.spawn(async move |view, cx| {
            if debounce {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(90))
                    .await;
            }
            let (sorted, rows) = cx
                .background_executor()
                .spawn(async move {
                    let sorted = order.sorted(&records, sort, numeric);
                    let rows = sorted.filtered(&records, &filters);
                    (sorted, rows)
                })
                .await;
            let _ = view.update(cx, |v, cx| {
                if let ActiveDocument::Table(t) = &mut v.document {
                    t.order = sorted;
                    t.rows = rows;
                    t.selection = None;
                    t.dragging = false;
                    t.pending = None;
                    cx.notify();
                }
            });
        }));
    }

    fn cycle_sort(&mut self, c: usize) {
        self.editing = None;
        self.sort = match self.sort {
            Some((col, false)) if col == c => Some((c, true)),
            Some((col, true)) if col == c => None,
            _ => Some((c, false)),
        };
        self.refresh();
    }

    fn hide(&mut self, c: usize) {
        if self.cols.len() <= 1 {
            return;
        }
        self.cols.retain(|&col| col != c);
        self.filters[c].clear();
        if self.sort.is_some_and(|(col, _)| col == c) {
            self.sort = None;
        }
        self.editing = None;
        self.refresh();
    }

    fn select(&mut self, target: Target, extend: bool) {
        self.editing = None;
        let mut anchor = target;
        if extend
            && let Some(sel) = &self.selection
            && std::mem::discriminant(&sel.anchor) == std::mem::discriminant(&target)
        {
            anchor = sel.anchor;
        }
        let mut rows = 0..self.rows.len();
        let mut cols = 0..self.cols.len();
        match (anchor, target) {
            (Target::Cell(r, c), Target::Cell(y, x)) => {
                rows = span(r, y);
                cols = span(c, x);
            }
            (Target::Row(r), Target::Row(y)) => rows = span(r, y),
            (Target::Column(c), Target::Column(x)) => cols = span(c, x),
            _ => {}
        }
        self.selection = Some(Selection { anchor, rows, cols });
    }

    pub(super) fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    /// ⌘A: selects the visible table unless a filter field is being edited.
    pub(super) fn select_all(&mut self) {
        if self.editing.is_none() {
            self.select(Target::All, false);
        }
    }

    /// Escape: finishes filter editing and clears the selection.
    pub(super) fn escape(&mut self) {
        self.editing = None;
        self.selection = None;
    }

    /// The selection as TSV, or the whole visible table when nothing is selected.
    pub(super) fn selection_or_all_text(&mut self) -> Option<String> {
        if self.selection.is_some() {
            return self.copied_text();
        }
        self.select(Target::All, false);
        let text = self.copied_text();
        self.selection = None;
        text
    }

    fn copied_text(&self) -> Option<String> {
        let sel = self.selection.as_ref()?;
        if sel.cols.is_empty() {
            return None;
        }
        let mut writer = csv::WriterBuilder::new()
            .delimiter(b'\t')
            .from_writer(Vec::new());
        let columns = &self.cols[sel.cols.clone()];
        if matches!(sel.anchor, Target::Column(_) | Target::All) {
            writer
                .write_record(columns.iter().map(|&c| &self.headers[c]))
                .ok()?;
        }
        for &i in &self.rows[sel.rows.clone()] {
            writer
                .write_record(
                    columns
                        .iter()
                        .map(|&c| self.records.row(i).get(c).unwrap_or("")),
                )
                .ok()?;
        }
        let mut text = String::from_utf8(writer.into_inner().ok()?).ok()?;
        text.pop(); // Remove the writer's final record separator.
        Some(text)
    }
}

impl ViewerView {
    pub(super) fn copy_table(&mut self, cx: &mut Context<Self>) {
        if let ActiveDocument::Table(t) = &self.document
            && let Some(text) = t.copied_text()
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.set_toast("Selection copied".into(), cx);
        }
    }

    pub(super) fn table_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ActiveDocument::Table(t) = &mut self.document else {
            return;
        };
        let key = &event.keystroke;
        match (key.modifiers.platform, key.key.as_str()) {
            // ⌘C, ⌘A and Escape arrive as actions (see `ViewerView::on_copy`).
            (false, "enter") => t.editing = None,
            _ => {
                let Some(c) = t.editing else { return };
                let filter = &mut t.filters[c];
                match (key.modifiers.platform, key.key.as_str()) {
                    (true, "v") => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            filter.push_str(text.trim_end_matches(['\r', '\n']));
                        }
                    }
                    (true, "backspace") => filter.clear(),
                    (false, "backspace") => {
                        filter.pop();
                    }
                    (false, "space") => filter.push(' '),
                    (false, _) if !key.modifiers.control => {
                        let Some(ch) = &key.key_char else { return };
                        filter.push_str(ch);
                    }
                    _ => return,
                }
                t.refresh();
            }
        }
        cx.notify();
    }
}

fn button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    pal: &ThemePalette,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_sm()
        .text_xs()
        .text_color(pal.text_link)
        .hover(|el| el.bg(pal.surface_hover))
        .child(label.into())
}

fn icon(
    id: impl Into<gpui::ElementId>,
    data: &[u8],
    pal: &ThemePalette,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .cursor_pointer()
        .p_1()
        .rounded_sm()
        .hover(|el| el.bg(pal.surface_hover))
        .child(
            gpui::svg()
                .data(data)
                .size(px(16.))
                .text_color(pal.text_link),
        )
}

fn selectable(
    target: Target,
    selected: bool,
    pal: &ThemePalette,
    cx: &Context<ViewerView>,
) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .h_full()
        .flex_none()
        .px_2()
        .overflow_hidden()
        .border_r_1()
        .border_color(pal.border_subtle)
        .when(selected, |el| {
            el.bg(pal.surface_active).text_color(pal.text_link)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, e: &MouseDownEvent, _, cx| {
                if let ActiveDocument::Table(t) = &mut view.document {
                    if e.click_count == 2
                        && let Target::Column(x) = target
                    {
                        t.autosize(t.cols[x], cx);
                        cx.notify();
                        return;
                    }
                    t.select(target, e.modifiers.shift);
                    t.dragging = true;
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(cx.listener(move |view, e: &MouseMoveEvent, _, cx| {
            if e.dragging()
                && let ActiveDocument::Table(t) = &mut view.document
                && t.dragging
                && let Some(s) = &t.selection
                && std::mem::discriminant(&s.anchor) == std::mem::discriminant(&target)
            {
                t.select(target, true);
                cx.notify();
            }
        }))
}

const GUTTER: f32 = 66.0;

impl Table {
    fn header(
        &self,
        x: usize,
        width: f32,
        pal: &ThemePalette,
        cx: &Context<ViewerView>,
    ) -> gpui::Div {
        let c = self.cols[x];
        let width = self.width(c, width);
        let arrow = match self.sort {
            Some((col, desc)) if col == c => {
                if desc {
                    "↓"
                } else {
                    "↑"
                }
            }
            _ => "↕",
        };
        let selected = self.selection.as_ref().is_some_and(|s| s.cols.contains(&x));
        let active = self.editing == Some(c);
        let query = &self.filters[c];
        let label = if active {
            format!("{query}│")
        } else if query.is_empty() {
            "Filter…".into()
        } else {
            query.clone()
        };
        div()
            .flex()
            .flex_col()
            .w(px(width))
            .flex_none()
            .border_r_1()
            .border_color(pal.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(33.0))
                    .child(
                        selectable(Target::Column(x), selected, pal, cx)
                            .flex_1()
                            .min_w(px(0.))
                            .cursor_pointer()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().truncate().child(self.headers[c].clone())),
                    )
                    .child(button(("sort", c), arrow, pal).on_click(cx.listener(
                        move |v, _, _, cx| {
                            if let ActiveDocument::Table(t) = &mut v.document {
                                t.cycle_sort(c);
                                cx.notify();
                            }
                        },
                    )))
                    .when(self.cols.len() > 1, |el| {
                        el.child(icon(("hide", c), HIDE_ICON, pal).on_click(cx.listener(
                            move |v, _, _, cx| {
                                if let ActiveDocument::Table(t) = &mut v.document {
                                    t.hide(c);
                                    cx.notify();
                                }
                            },
                        )))
                    })
                    .child(
                        div()
                            .id(("resize", c))
                            .h_full()
                            .w(px(8.))
                            .flex_none()
                            .cursor(gpui::CursorStyle::ResizeLeftRight)
                            .hover(|el| el.bg(pal.surface_active))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                                    if let ActiveDocument::Table(t) = &mut v.document {
                                        if e.click_count == 2 {
                                            t.autosize(c, cx);
                                        } else {
                                            t.sizing.remove(&c);
                                            t.resizing = Some(Resize {
                                                column: c,
                                                origin: e.position.x.into(),
                                                width,
                                            });
                                        }
                                        cx.notify();
                                    }
                                }),
                            ),
                    ),
            )
            .when(self.filter_height() > 0., |el| {
                el.child(
                    div().h(px(self.filter_height())).overflow_hidden().child(
                        div()
                            .flex()
                            .items_center()
                            .mx_1()
                            .mb_1()
                            .h(px(25.))
                            .bg(pal.canvas_bg)
                            .rounded_sm()
                            .border_1()
                            .border_color(if active {
                                pal.active_accent
                            } else {
                                pal.border
                            })
                            .child(
                                div()
                                    .id(("filter", c))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .px_2()
                                    .text_xs()
                                    .cursor_text()
                                    .text_color(if query.is_empty() && !active {
                                        pal.text_muted
                                    } else {
                                        pal.text_primary
                                    })
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if let ActiveDocument::Table(t) = &mut v.document {
                                            t.editing = Some(c);
                                            t.selection = None;
                                            cx.notify();
                                        }
                                    }))
                                    .child(label),
                            )
                            .when(!query.is_empty(), |el| {
                                el.child(button(("clear", c), "×", pal).on_click(cx.listener(
                                    move |v, _, _, cx| {
                                        if let ActiveDocument::Table(t) = &mut v.document {
                                            t.filters[c].clear();
                                            t.refresh();
                                            cx.notify();
                                        }
                                    },
                                )))
                            }),
                    ),
                )
            })
    }

    fn row(
        &self,
        y: usize,
        width: f32,
        visible: Range<usize>,
        before: f32,
        pal: &ThemePalette,
        cx: &Context<ViewerView>,
    ) -> gpui::Div {
        let i = self.rows[y];
        let selected = self.selection.as_ref().filter(|s| s.rows.contains(&y));
        div()
            .flex()
            .h(px(29.))
            .w_full()
            .border_b_1()
            .border_color(pal.border_subtle)
            .when(y % 2 == 1, |el| el.bg(pal.surface_table_stripe))
            .child(
                selectable(Target::Row(y), selected.is_some(), pal, cx)
                    .w(px(GUTTER))
                    .justify_end()
                    .cursor_pointer()
                    .text_xs()
                    .child((i + 1).to_string()),
            )
            .child(div().flex_none().w(px(before)))
            .children(visible.map(|x| {
                let c = self.cols[x];
                let value = self.records.row(i).get(c).unwrap_or("");
                selectable(
                    Target::Cell(y, x),
                    selected.is_some_and(|s| s.cols.contains(&x)),
                    pal,
                    cx,
                )
                .w(px(self.width(c, width)))
                .when(self.numeric[c], |el| el.justify_end())
                .child(div().truncate().child(display_value(value)))
            }))
    }

    fn scrollbar(
        &self,
        bar: Scrollbar,
        left: f32,
        pal: &ThemePalette,
        cx: &Context<ViewerView>,
    ) -> gpui::Div {
        let position = bar.position(left);
        div()
            .flex_none()
            .relative()
            .w_full()
            .h(px(16.))
            .bg(pal.surface_table_header)
            .border_t_1()
            .border_color(pal.border)
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    if let ActiveDocument::Table(t) = &mut v.document {
                        let x = f32::from(e.position.x);
                        let track = f32::from(t.horizontal.bounds().origin.x);
                        let grab = x - track - position;
                        // Preserve the grab point on the thumb. A track click jumps
                        // to the pointer and can continue as a drag.
                        let grab = if (0.0..=bar.thumb).contains(&grab) {
                            grab
                        } else {
                            bar.thumb / 2.
                        };
                        t.scrolling = Some(ScrollDrag {
                            bar,
                            origin: track + grab,
                        });
                        t.drag_to(x);
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(px(position))
                    .w(px(bar.thumb))
                    .h(px(9.))
                    .rounded(px(5.))
                    .bg(if self.scrolling.is_some() {
                        pal.text_secondary
                    } else {
                        pal.border_strong
                    })
                    .hover(|el| el.bg(pal.text_muted)),
            )
    }

    pub fn render(
        &self,
        pal: &ThemePalette,
        pane: f32,
        cx: &Context<ViewerView>,
    ) -> gpui::AnyElement {
        let width = ((pane - GUTTER) / self.cols.len().max(1) as f32).max(164.);
        let mut offsets = Vec::with_capacity(self.cols.len() + 1);
        offsets.push(0.);
        for &c in &self.cols {
            offsets.push(offsets.last().unwrap() + self.width(c, width));
        }
        let total = GUTTER + offsets[self.cols.len()];
        let left = (-f32::from(self.horizontal.offset().x)).clamp(0., (total - pane).max(0.));
        let visible = offsets
            .partition_point(|&p| p < left - GUTTER)
            .saturating_sub(2)
            ..(offsets.partition_point(|&p| p < left + pane) + 1).min(self.cols.len());
        let before = offsets[visible.start];
        let colors = pal.clone();
        let hidden = self.headers.len() - self.cols.len();
        let preview = self.selection.as_ref().and_then(|sel| {
            if let Target::Cell(y, x) = sel.anchor
                && sel.rows.len() == 1
                && sel.cols.len() == 1
            {
                self.records.row(self.rows[y]).get(self.cols[x])
            } else {
                None
            }
        });
        let summary = format!("{} of {} rows", self.rows.len(), self.records.len());
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .bg(pal.canvas_bg)
            .font_family(pal.ui_font)
            .text_size(px(13.))
            .text_color(pal.text_primary)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .flex_none()
                    .border_b_1()
                    .border_color(pal.border)
                    .text_xs()
                    .text_color(pal.text_secondary)
                    .child(
                        icon("toggle-filters", FILTER_ICON, pal)
                            .when(
                                self.show_filters || self.filters.iter().any(|f| !f.is_empty()),
                                |el| el.bg(pal.surface_active),
                            )
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let ActiveDocument::Table(t) = &mut v.document {
                                    t.toggle_filters();
                                    cx.notify();
                                }
                            })),
                    )
                    .child(summary)
                    .when(self.pending.is_some() || !self.sizing.is_empty(), |el| {
                        el.child("Updating…")
                    })
                    .when(hidden > 0, |el| {
                        el.child(
                            button("restore", format!("Show {hidden} hidden"), pal).on_click(
                                cx.listener(|v, _, _, cx| {
                                    if let ActiveDocument::Table(t) = &mut v.document {
                                        t.cols = (0..t.headers.len()).collect();
                                        t.selection = None;
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                    })
                    .when(self.filters.iter().any(|s| !s.is_empty()), |el| {
                        el.child(
                            button("clear-all", "Clear filters", pal).on_click(cx.listener(
                                |v, _, _, cx| {
                                    if let ActiveDocument::Table(t) = &mut v.document {
                                        t.filters.fill(String::new());
                                        t.editing = None;
                                        t.refresh();
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                    })
                    .child(div().id("cell-preview").flex_1().min_w(px(0.)).when_some(
                        preview,
                        |el, text| {
                            el.overflow_x_scroll()
                                .whitespace_nowrap()
                                .text_color(pal.text_primary)
                                .child(text.replace(['\n', '\r'], " ↵ "))
                        },
                    ))
                    .when_some(self.selection.as_ref(), |el, s| {
                        el.child(format!("{} × {}", s.rows.len(), s.cols.len()))
                            .child(
                                button("copy-table", "Copy  ⌘C", pal)
                                    .bg(pal.surface_active)
                                    .on_click(cx.listener(|v, _, _, cx| v.copy_table(cx))),
                            )
                    })
                    .when(self.selection.is_none(), |el| {
                        el.child(if self.editing.is_some() {
                            "Type to filter · Enter to finish"
                        } else {
                            "Select a header, row number or cell · Shift-click to extend"
                        })
                    }),
            )
            .child(
                div()
                    .id("table-x")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.horizontal)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(px(total))
                            .h_full()
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .bg(pal.surface_table_header)
                                    .border_b_1()
                                    .border_color(pal.border)
                                    .child(
                                        div()
                                            .w(px(GUTTER))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(button("select-all", "All", pal).on_click(
                                                cx.listener(|v, _, _, cx| {
                                                    if let ActiveDocument::Table(t) =
                                                        &mut v.document
                                                    {
                                                        t.select(Target::All, false);
                                                        cx.notify();
                                                    }
                                                }),
                                            )),
                                    )
                                    .child(div().flex_none().w(px(before)))
                                    .children(
                                        visible.clone().map(|x| self.header(x, width, pal, cx)),
                                    ),
                            )
                            .when(self.rows.is_empty(), |el| {
                                el.child(div().p_4().text_color(pal.text_muted).child(
                                    if self.records.is_empty() {
                                        "No data rows"
                                    } else {
                                        "No matching rows"
                                    },
                                ))
                            })
                            .child(
                                uniform_list(
                                    "table-rows",
                                    self.rows.len(),
                                    cx.processor(move |v, range: Range<usize>, _, cx| {
                                        let ActiveDocument::Table(t) = &v.document else {
                                            return Vec::new();
                                        };
                                        range
                                            .map(|y| {
                                                t.row(
                                                    y,
                                                    width,
                                                    visible.clone(),
                                                    before,
                                                    &colors,
                                                    cx,
                                                )
                                            })
                                            .collect()
                                    }),
                                )
                                .map(|mut list| {
                                    list.style().restrict_scroll_to_axis = Some(true);
                                    list
                                })
                                .track_scroll(&self.vertical)
                                .flex_1()
                                .min_h(px(0.))
                                .w_full(),
                            ),
                    ),
            )
            .when_some(Scrollbar::new(pane, total), |el, bar| {
                el.child(self.scrollbar(bar, left, pal, cx))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Table {
        Table::read(
            "City,Name,Count\nCape Town,Ada,10\nParis,Ben,5\nCape Town,Bea,2\n".as_bytes(),
            b',',
        )
        .unwrap()
    }

    #[test]
    fn horizontal_bar_only_appears_for_overflow_and_reaches_both_edges() {
        assert!(Scrollbar::new(800., 500.).is_none());
        assert!(Scrollbar::new(800., 800.).is_none());
        for total in [801., 1600., 100_000.] {
            let bar = Scrollbar::new(800., total).unwrap();
            assert!(bar.thumb >= 36.);
            assert_eq!(bar.position(total), 800. - bar.thumb);
            assert_eq!(bar.offset(-50.), 0.);
            assert_eq!(bar.offset(800.), total - 800.);
            assert_eq!(
                bar.offset(bar.position(bar.overflow / 2.)),
                bar.overflow / 2.
            );
        }
    }

    #[test]
    fn dragging_scrollbar_moves_shared_table_offset_until_mouse_up() {
        let mut t = sample();
        t.scrolling = Some(ScrollDrag {
            bar: Scrollbar::new(400., 800.).unwrap(),
            origin: 300.,
        });
        assert!(t.drag_to(400.));
        assert_eq!(t.horizontal.offset().x, px(-200.));
        assert!(t.drag_to(900.));
        assert_eq!(t.horizontal.offset().x, px(-400.));
        assert!(t.end_drag());
        assert!(!t.end_drag());
        assert!(!t.drag_to(300.));
        assert_eq!(t.horizontal.offset().x, px(-400.));
    }

    #[test]
    fn manual_width_survives_hiding_other_columns_and_reload() {
        let mut t = sample();
        t.resizing = Some(Resize {
            column: 1,
            origin: 350.,
            width: 160.,
        });
        assert!(t.drag_to(0.));
        assert_eq!(t.width(1, 200.), MIN_WIDTH);
        t.drag_to(450.);
        t.end_drag();
        assert!(!t.drag_to(600.));
        t.hide(0);
        let mut updated = sample();
        updated.restore_view(&t);
        assert_eq!(updated.width(updated.cols[0], 200.), 260.);
        assert_eq!(updated.width(2, 200.), 200.);
    }

    #[test]
    fn autosize_uses_widest_value_even_when_filtered_out() {
        let mut t = sample();
        t.filters[0] = "Paris".to_string();
        t.refresh();
        assert_eq!(
            fit_width(t.records.iter(), 0, &t.headers[0], |v, _| v.len() as f32
                * 20.),
            198.
        );
        assert_eq!(
            fit_width(t.records.iter(), 1, &t.headers[1], |_, header| if header {
                60.
            } else {
                10.
            }),
            140.
        );
    }

    #[test]
    fn collapsing_filters_preserves_query_and_ends_editing() {
        let mut t = sample();
        assert_eq!(t.filter_height(), 0.);
        t.toggle_filters();
        assert!(t.show_filters);
        t.editing = Some(0);
        t.filters[0] = "Paris".into();
        t.refresh();
        t.toggle_filters();
        assert!(!t.show_filters);
        assert_eq!(t.editing, None);
        assert_eq!(t.rows, [1]);
        assert_eq!(t.filters[0], "Paris");
    }

    #[test]
    fn sorts_numerically_then_restores_file_order() {
        let mut t = sample();
        t.cycle_sort(2);
        assert_eq!(t.rows, [2, 1, 0]);
        t.cycle_sort(2);
        assert_eq!(t.rows, [0, 1, 2]);
        t.cycle_sort(2);
        assert!(t.sort.is_none());
        t.cycle_sort(0);
        assert_eq!(t.rows, [0, 2, 1]);
        t.cycle_sort(0);
        assert_eq!(t.rows, [1, 0, 2]);
    }

    #[test]
    fn filters_combine_and_hidden_columns_are_excluded_from_copy() {
        let mut t = sample();
        t.filters[0] = "caPE".into();
        t.filters[1] = "BE".into();
        t.refresh();
        assert_eq!(t.rows, [2]);
        t.hide(1);
        t.cycle_sort(2);
        t.select(Target::Column(1), false);
        assert_eq!(t.copied_text().unwrap(), "Count\n2\n10");
        t.select(Target::Column(0), true);
        assert_eq!(
            t.copied_text().unwrap(),
            "City\tCount\nCape Town\t2\nCape Town\t10"
        );
        t.select(Target::Row(0), false);
        t.select(Target::Row(1), true);
        assert_eq!(t.copied_text().unwrap(), "Cape Town\t2\nCape Town\t10");
        t.select(Target::Cell(1, 1), false);
        t.select(Target::Cell(0, 1), true);
        assert_eq!(t.copied_text().unwrap(), "2\n10");
        t.hide(0);
        assert!(t.selection.is_none());
        t.hide(2);
        assert_eq!(t.cols, [2]);
    }

    #[test]
    fn quoted_fields_ragged_rows_and_multiline_clipboard() {
        let mut t = Table::read(
            b"\xef\xbb\xbfA,B\r\n\"a,b\",\"a\"\"b\",extra\r\n\"two\nlines\"\r\n".as_slice(),
            b',',
        )
        .unwrap();
        assert_eq!(t.headers, ["A", "B", "Column 3"]);
        t.select(Target::Cell(1, 1), false);
        t.select(Target::Cell(0, 0), true);
        assert_eq!(
            t.copied_text().unwrap(),
            "a,b\t\"a\"\"b\"\n\"two\nlines\"\t"
        );
    }

    #[test]
    fn opens_compressed_csv_and_tab_separated_files() {
        use crate::file_tree::{FileKind, classify_path};
        for (suffix, body) in [
            (".csv.gz", "Name,Value\nAlice,\"x,y\"\n"),
            (".TSV.GZ", "Name\tValue\nAlice\tx,y\n"),
            (".tsv.gz", "Name\tValue\nAlice\tx,y\n"),
        ] {
            let file = crate::file_input::gzip_fixture(suffix, &[body.as_bytes()]);
            assert_eq!(classify_path(file.path()), FileKind::Table);
            let mut t = Table::from_data(
                Data::open(file.path(), crate::file_input::open(file.path()).unwrap()).unwrap(),
            );
            t.select(Target::All, false);
            assert_eq!(t.copied_text().unwrap(), "Name\tValue\nAlice\tx,y");
        }
    }

    #[test]
    fn tabs_and_empty_tables() {
        let mut t = Table::read(b"name\tnote\nKim\t\"a\tb\"".as_slice(), b'\t').unwrap();
        t.select(Target::All, false);
        assert_eq!(t.copied_text().unwrap(), "name\tnote\nKim\t\"a\tb\"");
        t.filters[0] = "missing".into();
        t.refresh();
        assert!(t.rows.is_empty());
        assert!(Table::read(&b""[..], b',').unwrap().cols.is_empty());
    }
}
