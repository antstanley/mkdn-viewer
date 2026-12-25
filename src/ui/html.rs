//! Shows [`Page`]s as GPUI elements: paints them in tiles, scrolls wide content sideways,
//! highlights selected text, and handles clicks.
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Context, Corners, CursorStyle,
    DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, RenderImage, Rgba, ScrollEvent, Style, WeakEntity,
    Window, div, fill, point, prelude::*, px, relative, size,
};
use blitz_dom::UserAgentStylesheet;
use image::{Frame, RgbaImage};
use smallvec::SmallVec;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::selection::{self, HtmlSegments};
use crate::html::{Action, Loader, Page, Rect, View};
use crate::markdown::inline::{LinkTarget, classify_link_target};
use crate::theme::{ThemeMode, ThemePalette, TypeScale};
use crate::ui::ViewerView;

/// Tile size in device pixels.
const TILE_W: u32 = 2048;
const TILE_H: u32 = 1024;
const MAX_TILE_BYTES: usize = 128 * 1024 * 1024;
const MAX_PAGES: usize = 64;
/// Height reserved below content that is wider than its column.
const SCROLLBAR_H: f32 = 12.0;

/// A laid-out page and its view state.
pub struct HtmlPage {
    id: u64,
    /// `None` once the engine has failed on this page.
    page: RefCell<Option<Page>>,
    /// How far a Markdown block that is wider than its column is scrolled.
    scroll_x: Cell<Pixels>,
    /// The action under the last mouse press, run if the button is released on it.
    pressed: RefCell<Option<Action>>,
    /// Mouse position and scroll offset when a scrollbar drag began.
    scroll_drag: Cell<Option<(Pixels, Pixels)>>,
}

impl HtmlPage {
    pub fn new(page: Page) -> Rc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Rc::new(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            page: RefCell::new(Some(page)),
            scroll_x: Default::default(),
            pressed: Default::default(),
            scroll_drag: Default::default(),
        })
    }

    pub fn failed(&self) -> bool {
        self.page.borrow().is_none()
    }

    pub fn offset_at(&self, segment: usize, at: Point<Pixels>) -> usize {
        self.page
            .borrow()
            .as_ref()
            .map_or(0, |p| p.offset_at(segment, at.x.into(), at.y.into()))
    }

    pub fn anchor_y(&self, fragment: &str) -> Option<f32> {
        self.page.borrow().as_ref()?.anchor_y(fragment)
    }

    /// Runs an engine call that returns `None` on failure, and retires the page then.
    fn with<R>(&self, f: impl FnOnce(&mut Page) -> Option<R>) -> Option<R> {
        let mut page = self.page.borrow_mut();
        let result = f(page.as_mut()?);
        if result.is_none() {
            *page = None;
        }
        result
    }

    fn action_at(&self, at: Point<Pixels>) -> Option<Action> {
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        self.page
            .borrow()
            .as_ref()?
            .areas()
            .iter()
            .rev()
            .find(|a| {
                let b = a.bounds;
                x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h
            })
            .map(|a| a.action.clone())
    }
}

struct CachedPage {
    page: Rc<HtmlPage>,
    source: String,
    style: (ThemeMode, u32),
    used: u64,
}

struct Tile {
    image: Arc<RenderImage>,
    bytes: usize,
    used: u64,
}

/// Page, page version, column and row.
type TileKey = (u64, u64, u32, u32);

/// Pages and tiles of the open document.
#[derive(Default)]
pub struct HtmlCache {
    pages: RefCell<HashMap<String, CachedPage>>,
    tiles: RefCell<HashMap<TileKey, Tile>>,
    sheet: RefCell<Option<((ThemeMode, u32), UserAgentStylesheet)>>,
    any_arrived: Arc<AtomicBool>,
    frame: Cell<u64>,
    scale: Cell<Option<f32>>,
}

impl HtmlCache {
    pub fn begin_frame(&self) {
        self.frame.set(self.frame.get() + 1);
    }

    pub fn loader(&self, cx: &App) -> Loader {
        Loader::new(
            cx.http_client(),
            cx.background_executor().clone(),
            self.any_arrived.clone(),
        )
    }

    /// True once after an image, font or stylesheet has loaded.
    pub fn take_arrived(&self) -> bool {
        self.any_arrived.swap(false, Ordering::AcqRel)
    }

    /// Frees the textures. Call before dropping the cache.
    pub fn release(&self, cx: &mut App) {
        for (_, tile) in self.tiles.borrow_mut().drain() {
            cx.drop_image(tile.image, None);
        }
    }

    /// The page for a Markdown HTML block, or `None` if it can't be rendered.
    fn page(
        &self,
        id: &str,
        source: &str,
        width: f32,
        base: Option<&Path>,
        pal: &ThemePalette,
        scale: TypeScale,
        cx: &App,
    ) -> Option<Rc<HtmlPage>> {
        let style = (pal.mode, scale.base.to_bits());
        let mut pages = self.pages.borrow_mut();
        if let Some(cached) = pages.get_mut(id)
            && cached.style == style
            && cached.source == source
        {
            cached.used = self.frame.get();
            return (!cached.page.failed()).then(|| cached.page.clone());
        }
        let mut sheet = self.sheet.borrow_mut();
        if sheet.as_ref().is_none_or(|(s, _)| *s != style) {
            *sheet = Some((style, UserAgentStylesheet::parse(&stylesheet(pal, scale))));
        }
        let page = Page::new(
            source,
            base,
            sheet.as_ref().map(|(_, s)| s.clone()),
            false,
            View {
                width,
                height: 800.0,
                scale: self.scale.get().unwrap_or(2.0),
                zoom: 1.0,
                dark: pal.mode == ThemeMode::Dark,
            },
            &self.loader(cx),
        )
        .ok()?;
        let page = HtmlPage::new(page);
        if pages.len() >= MAX_PAGES
            && let Some(oldest) = pages
                .iter()
                .min_by_key(|(_, p)| p.used)
                .map(|(id, _)| id.clone())
        {
            pages.remove(&oldest);
        }
        pages.insert(
            id.to_owned(),
            CachedPage {
                page: page.clone(),
                source: source.to_owned(),
                style,
                used: self.frame.get(),
            },
        );
        Some(page)
    }

    /// Paints the part of `page` inside the content mask.
    fn paint(&self, page: &HtmlPage, bounds: Bounds<Pixels>, window: &mut Window) {
        let visible = window.content_mask().bounds.intersect(&bounds);
        if visible.is_empty() {
            return;
        }
        let scale = window.scale_factor();
        let frame = self.frame.get();
        let device = |p: Pixels| f32::from(p) * scale;
        let (page_w, page_h) = (
            device(bounds.size.width).ceil() as u32,
            device(bounds.size.height).ceil() as u32,
        );
        // Tiles must land on whole device pixels to stay sharp.
        let snap = |p: Pixels| px(device(p).round() / scale);
        let origin = point(snap(bounds.origin.x), snap(bounds.origin.y));
        let range = |from: Pixels, to: Pixels, tile: u32, len: u32| {
            let first = (device(from).max(0.0) as u32) / tile;
            let last = (device(to).max(0.0).ceil() as u32).min(len).div_ceil(tile);
            first..last
        };
        let columns = range(
            visible.left() - origin.x,
            visible.right() - origin.x,
            TILE_W,
            page_w,
        );
        let rows = range(
            visible.top() - origin.y,
            visible.bottom() - origin.y,
            TILE_H,
            page_h,
        );
        let mut tiles = self.tiles.borrow_mut();
        for row in rows {
            for column in columns.clone() {
                let (x, y) = (column * TILE_W, row * TILE_H);
                let (w, h) = (TILE_W.min(page_w - x), TILE_H.min(page_h - y));
                let Some(version) = page.page.borrow().as_ref().map(Page::version) else {
                    return window.request_animation_frame();
                };
                let key = (page.id, version, column, row);
                if !tiles.contains_key(&key) {
                    let Some(image) = page
                        .with(|p| p.render(x, y, w, h))
                        .and_then(|pixels| RgbaImage::from_raw(w, h, pixels))
                    else {
                        return window.request_animation_frame();
                    };
                    let image = RenderImage::new(SmallVec::from_const([Frame::new(image)]));
                    tiles.insert(
                        key,
                        Tile {
                            image: Arc::new(image),
                            bytes: w as usize * h as usize * 4,
                            used: frame,
                        },
                    );
                }
                let Some(tile) = tiles.get_mut(&key) else {
                    continue;
                };
                tile.used = frame;
                let place = Bounds {
                    origin: origin + point(px(x as f32 / scale), px(y as f32 / scale)),
                    size: size(px(w as f32 / scale), px(h as f32 / scale)),
                };
                let _ = window.paint_image(
                    place,
                    place,
                    Corners::default(),
                    tile.image.clone(),
                    0,
                    false,
                );
            }
        }
        // Keep everything on screen, even when it exceeds the budget.
        let mut total: usize = tiles.values().map(|t| t.bytes).sum();
        while total > MAX_TILE_BYTES {
            let Some(key) = tiles
                .iter()
                .filter(|(_, t)| t.used != frame)
                .min_by_key(|(_, t)| t.used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(tile) = tiles.remove(&key) {
                total -= tile.bytes;
                let _ = window.drop_image(tile.image);
            }
        }
    }
}

/// Renders an HTML block of a Markdown document, or `None` if the engine can't.
#[allow(clippy::too_many_arguments)]
pub fn render_html_block(
    id: &str,
    source: &str,
    cache: &Rc<HtmlCache>,
    width: f32,
    base: Option<&Path>,
    pal: &ThemePalette,
    scale: TypeScale,
    cx: &mut Context<ViewerView>,
) -> Option<AnyElement> {
    let page = cache.page(id, source, width, base, pal, scale, cx)?;
    Some(HtmlElement::new(&page, cache, 1.0, None, pal, cx).into_any_element())
}

const TOOLBAR_H: f32 = 42.0;

/// Size of the area beside the sidebar and below the toolbar.
pub fn pane_size(window: &Window, sidebar: Option<f32>) -> gpui::Size<Pixels> {
    let window = window.viewport_size();
    size(
        (window.width - px(sidebar.unwrap_or(0.0))).max(px(1.0)),
        (window.height - px(TOOLBAR_H)).max(px(1.0)),
    )
}

/// Text zoom also magnifies standalone pages.
fn standalone_zoom(font_size: f32) -> f32 {
    font_size / 17.0
}

pub fn standalone_view(
    pane: gpui::Size<Pixels>,
    scale: f32,
    font_size: f32,
    mode: ThemeMode,
) -> View {
    View {
        width: pane.width.into(),
        height: pane.height.into(),
        scale,
        zoom: standalone_zoom(font_size),
        dark: mode == ThemeMode::Dark,
    }
}

/// Renders an HTML file, filling the content pane.
pub fn render_html_page(
    page: &Rc<HtmlPage>,
    viewer: &ViewerView,
    pal: &ThemePalette,
    cx: &mut Context<ViewerView>,
) -> AnyElement {
    let element = selection::row(0, || {
        let zoom = standalone_zoom(viewer.font_size);
        let sidebar = viewer.sidebar_open.then_some(viewer.sidebar_width);
        HtmlElement::new(page, &viewer.render_cache.html, zoom, Some(sidebar), pal, cx)
    });
    div()
        .id("html-page")
        .flex()
        .flex_col()
        .items_start()
        .size_full()
        .overflow_scroll()
        .track_scroll(&viewer.content_scroll)
        .child(element)
        .into_any_element()
}

/// Where a link in an HTML page leads. Scripts and unknown schemes lead nowhere.
fn link_target(href: &str) -> Option<LinkTarget> {
    let href = href.trim();
    if let Some(rest) = href.strip_prefix("//") {
        return Some(LinkTarget::External(format!("https://{rest}")));
    }
    let scheme = href
        .split_once(':')
        .map(|(scheme, _)| scheme)
        .filter(|s| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)));
    match scheme.map(str::to_ascii_lowercase).as_deref() {
        Some("http" | "https" | "mailto" | "tel" | "obsidian") => {
            Some(LinkTarget::External(href.to_string()))
        }
        Some("file") => {
            let url = url::Url::parse(href).ok()?;
            let fragment = url.fragment().map(|f| format!("#{f}")).unwrap_or_default();
            Some(LinkTarget::LocalFile(format!("{}{fragment}", url.path())))
        }
        Some(_) => None,
        None => Some(match classify_link_target(href) {
            LinkTarget::LocalFile(path) => {
                // Local files have no query string.
                let (file, fragment) = path.split_once('#').unwrap_or((&path, ""));
                let file = file.split('?').next().unwrap_or(file);
                match (file, fragment) {
                    ("", anchor) => LinkTarget::HeadingAnchor(anchor.to_string()),
                    (file, "") => LinkTarget::LocalFile(file.to_string()),
                    (file, anchor) => LinkTarget::LocalFile(format!("{file}#{anchor}")),
                }
            }
            target => target,
        }),
    }
}

pub struct HtmlElement {
    page: Rc<HtmlPage>,
    cache: Rc<HtmlCache>,
    zoom: f32,
    /// For a standalone page, which fills its pane, the width of the sidebar beside it.
    standalone: Option<Option<f32>>,
    dark: bool,
    scrollbar_color: Hsla,
    text: Option<HtmlSegments>,
    viewer: WeakEntity<ViewerView>,
}

impl HtmlElement {
    pub fn new(
        page: &Rc<HtmlPage>,
        cache: &Rc<HtmlCache>,
        zoom: f32,
        standalone: Option<Option<f32>>,
        pal: &ThemePalette,
        cx: &mut Context<ViewerView>,
    ) -> Self {
        let text = page
            .page
            .borrow()
            .as_ref()
            .and_then(|p| selection::html(p.segments()));
        Self {
            page: page.clone(),
            cache: cache.clone(),
            zoom,
            standalone,
            dark: pal.mode == ThemeMode::Dark,
            scrollbar_color: pal.border_strong,
            text,
            viewer: cx.weak_entity(),
        }
    }

    fn pane(&self, window: &Window) -> Option<gpui::Size<Pixels>> {
        self.standalone.map(|sidebar| pane_size(window, sidebar))
    }

    fn view(&self, width: Pixels, window: &Window) -> View {
        View {
            width: f32::max(width.into(), 1.0),
            height: self.pane(window).map_or(800.0, |p| p.height.into()),
            scale: window.scale_factor(),
            zoom: self.zoom,
            dark: self.dark,
        }
    }

    /// How a page of `width` sits in an element with these `bounds`.
    fn placement(&self, bounds: Bounds<Pixels>) -> Placement {
        let width = self
            .page
            .page
            .borrow()
            .as_ref()
            .map_or(bounds.size.width, |p| px(p.size().0));
        let mut content = bounds;
        content.size.width = content.size.width.max(width);
        if self.standalone.is_some() || !overflows(width, bounds.size.width) {
            return Placement {
                content,
                visible: bounds,
                scrollbar: None,
            };
        }
        content.size.height -= px(SCROLLBAR_H);
        let hidden = width - bounds.size.width;
        // The column may have become wider since the last scroll.
        let scroll = self.page.scroll_x.get().clamp(px(0.0), hidden);
        self.page.scroll_x.set(scroll);
        content.origin.x -= scroll;
        let track = Bounds {
            origin: point(bounds.left(), content.bottom()),
            size: size(bounds.size.width, px(SCROLLBAR_H)),
        };
        let thumb_w = (track.size.width * (track.size.width / width)).max(px(32.0));
        let travel = track.size.width - thumb_w;
        let thumb = Bounds {
            origin: point(track.left() + travel * (scroll / hidden), track.top() + px(5.0)),
            size: size(thumb_w, px(6.0)),
        };
        let mut visible = bounds;
        visible.size.height = content.size.height;
        Placement {
            content,
            visible,
            scrollbar: Some(Scrollbar {
                track,
                thumb,
                hidden,
            }),
        }
    }
}

fn overflows(content: Pixels, column: Pixels) -> bool {
    content > column + px(1.0)
}

#[derive(Clone, Copy)]
struct Placement {
    /// The whole page, including parts scrolled out of view.
    content: Bounds<Pixels>,
    /// The part of the element that shows the page.
    visible: Bounds<Pixels>,
    scrollbar: Option<Scrollbar>,
}

#[derive(Clone, Copy)]
struct Scrollbar {
    track: Bounds<Pixels>,
    thumb: Bounds<Pixels>,
    /// Width of the page that doesn't fit in the column.
    hidden: Pixels,
}

fn to_window(rect: Rect, origin: Point<Pixels>) -> Bounds<Pixels> {
    Bounds {
        origin: origin + point(px(rect.x), px(rect.y)),
        size: size(px(rect.w), px(rect.h)),
    }
}

/// Regions that change the mouse cursor.
pub struct Hitboxes {
    placement: Placement,
    page: Hitbox,
    cursors: Vec<(Hitbox, CursorStyle)>,
}

impl Element for HtmlElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitboxes;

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
        _: &mut App,
    ) -> (LayoutId, ()) {
        self.cache.scale.set(Some(window.scale_factor()));
        let page = self.page.clone();
        let pane = self.pane(window);
        let base = self.view(px(0.0), window);
        let mut style = Style {
            flex_shrink: 0.0,
            ..Default::default()
        };
        if pane.is_none() {
            style.size.width = relative(1.0).into();
        }
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let measured = page.with(|page| {
                let width = match (pane, known.width, available.width) {
                    (Some(pane), ..) => pane.width.into(),
                    (_, Some(w), _) | (_, _, AvailableSpace::Definite(w)) => f32::from(w).max(1.0),
                    _ => page.view().width,
                };
                Some((width, page.measure(View { width, ..base })?))
            });
            let Some((column, (w, h))) = measured else {
                window.request_animation_frame();
                return size(px(0.0), px(0.0));
            };
            match pane {
                Some(pane) => size(px(w).max(pane.width), px(h).max(pane.height)),
                None if overflows(px(w), px(column)) => size(px(column), px(h + SCROLLBAR_H)),
                None => size(px(column), px(h)),
            }
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitboxes {
        // Measuring may have left the page laid out for another width.
        let column = self.pane(window).map_or(bounds.size.width, |p| p.width);
        let view = self.view(column, window);
        if self.page.with(|p| p.update(view)).is_none() {
            window.request_animation_frame();
        }
        let placement = self.placement(bounds);
        let origin = placement.content.origin;
        let page_box = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let visible = window.content_mask().bounds.intersect(&placement.visible);
        let mut cursors = Vec::new();
        if let Some(page) = self.page.page.borrow().as_ref() {
            if let Some(text) = &self.text {
                for (i, seg) in page.segments().iter().enumerate() {
                    let area = to_window(seg.bounds, origin);
                    if area.intersects(&visible) {
                        text.painted(&self.page, i, origin, area.intersect(&visible));
                        cursors.push((area.intersect(&visible), CursorStyle::IBeam));
                    }
                }
            }
            for area in page.areas() {
                let area = to_window(area.bounds, origin);
                if area.intersects(&visible) {
                    cursors.push((area.intersect(&visible), CursorStyle::PointingHand));
                }
            }
        }
        if let Some(bar) = placement.scrollbar {
            cursors.push((bar.track, CursorStyle::Arrow));
        }
        Hitboxes {
            placement,
            page: page_box,
            cursors: cursors
                .into_iter()
                .map(|(b, c)| (window.insert_hitbox(b, HitboxBehavior::Normal), c))
                .collect(),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        hitboxes: &mut Hitboxes,
        window: &mut Window,
        _: &mut App,
    ) {
        for (hitbox, cursor) in &hitboxes.cursors {
            window.set_cursor_style(*cursor, hitbox);
        }
        let Placement {
            content,
            visible,
            scrollbar,
        } = hitboxes.placement;
        let origin = content.origin;
        window.with_content_mask(Some(ContentMask { bounds: visible }), |window| {
            self.cache.paint(&self.page, content, window);
            let page = self.page.page.borrow();
            let (Some(text), Some(page)) = (&self.text, page.as_ref()) else {
                return;
            };
            let visible = window.content_mask().bounds;
            for (i, seg) in page.segments().iter().enumerate() {
                if to_window(seg.bounds, origin).intersects(&visible)
                    && let Some(range) = text.selected(i, seg.text.len())
                {
                    for rect in page.highlight(i, range) {
                        window.paint_quad(fill(to_window(rect, origin), text.color));
                    }
                }
            }
        });

        if let Some(bar) = scrollbar {
            let color = self.scrollbar_color.opacity(0.7);
            window.paint_quad(fill(bar.thumb, color).corner_radii(px(3.0)));

            let page = self.page.clone();
            let hitbox = hitboxes.page.clone();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                    return;
                }
                let delta = event.delta.pixel_delta(window.line_height());
                // Mostly vertical movement scrolls the document.
                if delta.x.abs() <= delta.y.abs() {
                    return;
                }
                let x = (page.scroll_x.get() - delta.x).clamp(px(0.0), bar.hidden);
                page.scroll_x.set(x);
                window.refresh();
                cx.stop_propagation();
            });
        }

        let page = self.page.clone();
        let hitbox = hitboxes.page.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            page.pressed.take();
            if !hitbox.is_hovered(window) {
                return;
            }
            if let Some(bar) = scrollbar.filter(|b| b.track.contains(&event.position)) {
                if !bar.thumb.contains(&event.position) {
                    // Center the thumb on a click in the track.
                    let travel = bar.track.size.width - bar.thumb.size.width;
                    let at = event.position.x - bar.track.left() - bar.thumb.size.width * 0.5;
                    page.scroll_x.set(bar.hidden * (at / travel).clamp(0.0, 1.0));
                    window.refresh();
                }
                page.scroll_drag
                    .set(Some((event.position.x, page.scroll_x.get())));
                cx.stop_propagation();
                return;
            }
            *page.pressed.borrow_mut() = page.action_at(event.position - origin);
        });

        let page = self.page.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let Some((start, scroll)) = page.scroll_drag.get() else {
                return;
            };
            let Some(bar) = scrollbar.filter(|_| event.dragging()) else {
                return page.scroll_drag.set(None);
            };
            let travel = (bar.track.size.width - bar.thumb.size.width).max(px(1.0));
            let x = scroll + (event.position.x - start) * (bar.hidden / travel);
            page.scroll_x.set(x.clamp(px(0.0), bar.hidden));
            window.refresh();
            cx.stop_propagation();
        });

        let page = self.page.clone();
        let view = self.viewer.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            page.scroll_drag.set(None);
            let Some(pressed) = page.pressed.take() else {
                return;
            };
            if page.action_at(event.position - origin).as_ref() != Some(&pressed) {
                return;
            }
            let _ = view.update(cx, |view, cx| {
                // A drag that ends where it began still selects text.
                if view.selection.has_selection() {
                    return;
                }
                match pressed {
                    Action::Link(href) => {
                        if let Some(target) = link_target(&href) {
                            view.navigate_link(target, window, cx);
                        }
                    }
                    Action::Toggle(details) => {
                        page.with(|p| p.toggle(details));
                        cx.notify();
                    }
                }
            });
        });
    }
}

fn css(color: Hsla) -> String {
    let c = Rgba::from(color);
    let byte = |n: f32| (n * 255.0).round() as u8;
    format!("rgba({},{},{},{:.3})", byte(c.r), byte(c.g), byte(c.b), c.a)
}

/// Makes HTML blocks look like the Markdown around them. This is a user-agent sheet, so
/// attributes such as `align` and the block's own styles override it.
///
/// Tables use separate borders: Blitz 0.3 draws collapsed borders through cells that span
/// rows or columns.
fn stylesheet(pal: &ThemePalette, scale: TypeScale) -> String {
    let base = scale.base;
    let mut out = format!(
        r#"
html {{ font: {base}px/{line}px -apple-system, system-ui, sans-serif; color: {text}; }}
body {{ margin: 0; }}
body > :first-child {{ margin-top: 0; }}
body > :last-child {{ margin-bottom: 0; }}
p, ul, ol, dl, blockquote, pre, table, figure, details {{ margin: 0 0 {gap}px; }}
a[href] {{ color: {link}; text-decoration: underline; }}
code, kbd, samp, tt {{ font-family: "{inline_code}", Menlo, monospace; font-size: 1em;
  color: {code}; background: {code_bg}; border-radius: 4px; padding: 1px 4px; }}
kbd {{ border: 1px solid {border}; }}
pre {{ font: {code_size}px/{code_line}px "{mono}", Menlo, monospace; background: {pre_bg};
  border: 1px solid {border}; border-radius: 9px; padding: 12px 14px; overflow: hidden; }}
pre code {{ font: inherit; color: inherit; background: none; padding: 0; }}
mark {{ background: {mark_bg}; color: {mark}; }}
blockquote {{ background: {quote_bg}; border-left: 4px solid {quote_bar}; padding: 12px 16px;
  color: {secondary}; font-style: italic; }}
hr {{ border: none; border-top: 1px solid {border}; margin: {rule}px 0; }}
img, svg {{ max-width: 100%; }}
img {{ height: auto; }}
summary {{ color: {heading}; font-weight: 600; }}
table {{ font-size: {cell}px; line-height: 1.5; border-collapse: separate; border-spacing: 0;
  border: 0 solid {border}; border-width: 1px 0 0 1px; background: {card}; }}
th, td {{ border: 0 solid {border}; border-width: 0 1px 1px 0; padding: 8px 12px;
  vertical-align: top; }}
ul, ol {{ padding-left: 1.6em; }}
td > :first-child, th > :first-child, li > :first-child {{ margin-top: 0; }}
td > :last-child, th > :last-child, li > :last-child, dd > :last-child, blockquote > :last-child {{
  margin-bottom: 0; }}
th {{ background: {table_head}; color: {heading}; font-weight: 600; }}
"#,
        line = scale.body_lh,
        text = css(pal.text_primary),
        gap = scale.paragraph_gap,
        link = css(pal.text_link),
        inline_code = pal.inline_code_font,
        code = css(pal.text_inline_code),
        code_bg = css(pal.bg_inline_code),
        border = css(pal.border),
        code_size = scale.code_block,
        code_line = scale.code_block_lh,
        mono = pal.mono_font,
        pre_bg = css(pal.surface_code),
        mark_bg = css(pal.bg_highlight),
        mark = css(pal.text_highlight),
        quote_bg = css(pal.blockquote_bg),
        quote_bar = css(pal.blockquote_bar),
        secondary = css(pal.text_secondary),
        rule = base * 1.5,
        heading = css(pal.text_heading),
        cell = (base * 0.90).max(14.0),
        card = css(pal.surface_card),
        table_head = css(pal.surface_table_header),
    );
    for level in 1..=6u8 {
        let (font, line, top, bottom) = scale.heading(level);
        out += &format!(
            "h{level} {{ font-size: {font}px; line-height: {line}px; margin: {top}px 0 {bottom}px; \
             color: {}; font-weight: {}; }}\n",
            css(pal.text_heading),
            if level <= 3 { 700 } else { 600 },
        );
    }
    out
}
