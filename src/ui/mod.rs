pub mod blocks;
pub mod content;
pub mod diagram;
pub mod sidebar;
mod table;
mod styled;
mod loading;
mod images;
pub(crate) mod selection;
mod html;
#[cfg(test)]
mod html_tests;
mod file_icons;
mod language_icons;
pub mod toolbar;
pub mod video_player;

use gpui::{
    App, Bounds, ClipboardItem, Context, ExternalPaths, FocusHandle, Focusable, MouseButton,
    MouseDownEvent, MouseMoveEvent, PathPromptOptions, Pixels, Point, ScrollHandle, Window,
    WindowAppearance, actions, div, font, point, prelude::*, px,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cli::{CliArgs, ThemeArg};
use crate::file_input::{self, MediaPath};
use crate::file_tree::{FileKind, FileTree, classify_path};
use crate::markdown::inline::LinkTarget;
use crate::markdown::ParsedDocument;
use crate::svg_render::{RenderedSvg, render_svg_bytes};
use crate::theme::{ContentWidth, ThemeMode, palette};
use crate::ui::diagram::{
    ActiveDiagramDrag, DiagramViewportState, MAX_ZOOM, MIN_ZOOM, clamp_pan, compute_fit_zoom,
    compute_initial_layout, resolve_effective_viewport,
};
use crate::ui::video_player::{ActiveVideoScrub, resolve_video_source};
use crate::video::{InlineVideoPlayer, VideoSource};
use crate::watcher::FileWatcher;

actions!(
    mkdn_viewer,
    [
        ToggleSidebar,
        ToggleRawView,
        ToggleTheme,
        SetWidthNarrow,
        SetWidthRegular,
        SetWidthWide,
        SetWidthFull,
        OpenFile,
        ReloadFile,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ZoomToFit,
        CopyText,
        SelectAllText,
        ClearSelection,
        QuitApp,
    ]
);

pub const TOOLBAR_COPY_ID: &str = "toolbar-copy";

/// Thread-safe queue used to deliver macOS `application:openURLs:` file open requests
/// from the platform callback into the active GPUI window.
pub type PendingOpenQueue = Arc<Mutex<Vec<PathBuf>>>;

pub enum ActiveDocument {
    Table(Box<table::Table>),
    Markdown {
        path: PathBuf,
        raw: String,
        parsed: ParsedDocument,
        /// Each virtual row identifies its source block and first list item.
        rows: Vec<(usize, usize)>,
        /// Maps heading slugs to child block index in the content container for `#anchor` jumps.
        heading_indices: HashMap<String, usize>,
    },
    Svg {
        path: PathBuf,
        raw: String,
        rendered_light: Option<Result<Arc<RenderedSvg>, String>>,
        rendered_dark: Option<Result<Arc<RenderedSvg>, String>>,
        show_source: bool,
    },
    Html {
        path: PathBuf,
        raw: String,
        /// Built when the preview is first shown.
        page: Option<Result<std::rc::Rc<html::HtmlPage>, String>>,
    },
    Image {
        path: MediaPath,
        /// Natural pixel size, when the header could be read.
        size: Option<(f32, f32)>,
    },
    Video {
        path: MediaPath,
    },
    PlainText {
        path: PathBuf,
        raw: Arc<str>,
    },
    Empty,
    Error {
        path: PathBuf,
        message: String,
    },
}

pub struct ViewerView {
    pub focus_handle: FocusHandle,
    pub theme_mode: ThemeMode,
    pub content_width: ContentWidth,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    /// Active drag of the sidebar's right edge.
    pub sidebar_resize: Option<sidebar::SidebarResize>,
    pub show_raw: bool,
    pub font_size: f32,

    pub file_tree: FileTree,
    pub active_file: Option<PathBuf>,
    pub document: ActiveDocument,
    pub frontmatter_expanded: bool,
    /// Tracks toggled interactive blocks (foldable callouts, `<details>`, Mermaid/SVG source toggles).
    pub toggled_blocks: HashSet<String>,
    /// Per-diagram zoom/pan/expand state keyed by block ID (cleared on file switch).
    pub diagram_states: HashMap<String, DiagramViewportState>,
    /// Active mouse-pan drag on a Mermaid or SVG viewport canvas.
    pub active_diagram_drag: Option<ActiveDiagramDrag>,
    /// Active inline AVFoundation video players keyed by block ID (paused & dropped on file switch).
    pub video_players: HashMap<String, InlineVideoPlayer>,
    /// Active timeline scrub drag on a video player scrub bar.
    pub active_video_scrub: Option<ActiveVideoScrub>,
    /// Tracks the last copied code block ID and timestamp for brief "Copied ✓" feedback.
    pub copied_block: Option<(String, Instant)>,
    /// Optional transient status message (e.g. broken wikilink or reload feedback).
    pub status_toast: Option<(String, Instant)>,
    /// Text selection in Markdown previews, source views and Markdown tables.
    pub selection: selection::TextSelection,
    /// Identifies what the selection's rows refer to; a change clears the selection.
    selection_surface: (u64, bool, bool),

    pub sidebar_scroll: gpui::UniformListScrollHandle,
    pub content_scroll: ScrollHandle,
    markdown_list: gpui::ListState,
    render_cache: blocks::DocumentCache,
    images: gpui::Entity<images::Images>,
    markdown_layout: Option<(f32, f32)>,

    load: Option<gpui::Task<()>>,
    generation: u64,
    pending_anchor: Option<String>,
    watcher: Option<FileWatcher>,
    pending_opens: PendingOpenQueue,
}

impl Focusable for ViewerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ViewerView {
    pub fn new(
        args: &CliArgs,
        pending_opens: PendingOpenQueue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let system_is_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let theme_mode = ThemeMode::from_cli(args.theme, system_is_dark);
        let content_width = ContentWidth::from_cli(args.width);

        // Check if macOS delivered a file URL before window construction completed
        let mut initial_path = args.path.clone();
        if let Ok(mut queue) = pending_opens.lock() {
            if let Some(first) = queue.drain(..).next() {
                initial_path = Some(first);
            }
        }

        let (root_dir, target_file) = resolve_initial_target(initial_path);
        let file_tree = FileTree::new(root_dir.clone(), target_file.as_deref());
        let active_file = target_file.or_else(|| file_tree.find_initial_file());

        let mut view = Self {
            focus_handle: cx.focus_handle(),
            theme_mode,
            content_width,
            sidebar_open: !args.no_sidebar,
            sidebar_width: sidebar::DEFAULT_WIDTH,
            sidebar_resize: None,
            show_raw: false,
            // Webaloha typography guide recommends 16–18px body text; 17px sits right in the sweet spot.
            font_size: 17.0,
            file_tree,
            active_file: None,
            document: ActiveDocument::Empty,
            frontmatter_expanded: true,
            toggled_blocks: HashSet::new(),
            diagram_states: HashMap::new(),
            active_diagram_drag: None,
            video_players: HashMap::new(),
            active_video_scrub: None,
            copied_block: None,
            status_toast: None,
            selection: Default::default(),
            selection_surface: (0, false, false),
            sidebar_scroll: Default::default(),
            content_scroll: ScrollHandle::new(),
            markdown_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(320.)),
            render_cache: Default::default(),
            images: images::Images::new(cx),
            markdown_layout: None,
            load: None,
            generation: 0,
            pending_anchor: None,
            watcher: None,
            pending_opens,
        };

        if let Some(file) = active_file {
            view.open_path(file, false, window, cx);
        } else {
            view.watcher = FileWatcher::new(&root_dir, None);
            view.update_window_title(window);
        }

        // Observe OS appearance changes if launched with `--theme system`
        if args.theme == ThemeArg::System {
            cx.observe_window_appearance(window, |this, window, cx| {
                let dark = matches!(
                    window.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                );
                this.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
                this.ensure_svg_rendered_for_theme();
                cx.notify();
            })
            .detach();
        }

        // Adaptive poller: 16ms (~60fps) while any inline video is playing/scrubbing,
        // dropping back to an idle 150ms for file-watching, openURLs, and toast expiry.
        cx.spawn_in(window, async move |this, cx| {
            let mut last_bg_poll = Instant::now();
            loop {
                let fast_tick = this
                    .read_with(cx, |view, _| view.any_video_needs_fast_tick())
                    .unwrap_or(false);
                let delay = if fast_tick {
                    Duration::from_millis(16)
                } else {
                    Duration::from_millis(150)
                };
                cx.background_executor().timer(delay).await;

                let run_bg = last_bg_poll.elapsed() >= Duration::from_millis(145);
                if run_bg {
                    last_bg_poll = Instant::now();
                }

                let still_alive = this
                    .update_in(cx, |view, window, cx| {
                        view.tick_video_frames(cx);
                        if run_bg {
                            view.tick_background_events(window, cx);
                        }
                    })
                    .is_ok();
                if !still_alive {
                    break;
                }
            }
        })
        .detach();

        view.focus_handle.focus(window, cx);
        view
    }

    fn sync_watches(&mut self) {
        if let Some(watcher) = &mut self.watcher {
            watcher.sync_dirs(&self.file_tree.root, &self.file_tree.expanded);
        }
    }

    fn tick_background_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut needs_notify = false;

        // 1. Drain any macOS Finder "Open With" / double-click URLs
        let queued: Vec<PathBuf> = self
            .pending_opens
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();
        if let Some(path) = queued.into_iter().last() {
            self.open_path(path, true, window, cx);
            window.activate_window();
            return;
        }

        // 2. Poll live filesystem watcher for edits to open file or directory entries
        if let Some(ref mut watcher) = self.watcher {
            let (active_changed, tree_changed) = watcher.poll();
            if tree_changed {
                self.file_tree.refresh();
                self.render_cache.clear_embeds();
                self.sync_watches();
                needs_notify = true;
            }
            if active_changed {
                if let Some(path) = self.active_file.clone() {
                    self.load_file_contents(&path, false, cx);
                    needs_notify = true;
                }
            }
        }

        needs_notify |= self.render_cache.html.take_arrived();

        // 3. Expire temporary UI toasts / copy badges
        let now = Instant::now();
        if let Some((_, ts)) = self.copied_block {
            if now.duration_since(ts) > Duration::from_secs(2) {
                self.copied_block = None;
                needs_notify = true;
            }
        }
        if let Some((_, ts)) = self.status_toast {
            if now.duration_since(ts) > Duration::from_secs(3) {
                self.status_toast = None;
                needs_notify = true;
            }
        }

        if needs_notify {
            cx.notify();
        }
    }

    pub fn open_path(
        &mut self,
        path: PathBuf,
        may_retarget_root: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let canonical = std::fs::canonicalize(&path).unwrap_or(path);
        if canonical.is_dir() {
            self.file_tree.set_root(canonical.clone(), None);
            if let Some(initial) = self.file_tree.find_initial_file() {
                self.open_path(initial, false, window, cx);
            } else {
                self.retire_document(cx);
                self.active_file = None;
                self.document = ActiveDocument::Empty;
                self.watcher = FileWatcher::new(&self.file_tree.root, None);
                self.update_window_title(window);
                cx.notify();
            }
            return;
        }

        if may_retarget_root && !canonical.starts_with(&self.file_tree.root) {
            if let Some(parent) = canonical.parent() {
                self.file_tree
                    .set_root(parent.to_path_buf(), Some(&canonical));
            }
        } else {
            self.file_tree.reveal_file(&canonical);
        }

        self.active_file = Some(canonical.clone());
        self.show_raw = false;
        self.toggled_blocks.clear();
        self.diagram_states.clear();
        self.active_diagram_drag = None;
        self.load_file_contents(&canonical, true, cx);
        self.watcher = FileWatcher::new(&self.file_tree.root, Some(&canonical));
        self.sync_watches();
        self.update_window_title(window);
        cx.notify();
    }

    pub fn ensure_svg_rendered_for_theme(&mut self) {
        if let ActiveDocument::Svg {
            path,
            raw,
            rendered_light,
            rendered_dark,
            ..
        } = &mut self.document
        {
            let rendered = match self.theme_mode {
                ThemeMode::Light => rendered_light,
                ThemeMode::Dark => rendered_dark,
            };
            rendered.get_or_insert_with(|| {
                render_svg_bytes(raw.as_bytes(), self.theme_mode, path.parent())
                    .map_err(|err| err.to_string())
            });
        }
    }

    pub fn navigate_link(&mut self, target: LinkTarget, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            LinkTarget::External(url) => {
                cx.open_url(&url);
            }
            LinkTarget::HeadingAnchor(anchor) => {
                if self.load.is_some() {
                    self.pending_anchor = Some(anchor);
                    return;
                }
                self.jump_to_heading(&anchor);
                cx.notify();
            }
            LinkTarget::LocalFile(rel) => {
                let (path_part, anchor_opt) = match rel.split_once('#') {
                    Some((p, a)) => (p, Some(a.to_string())),
                    None => (rel.as_str(), None),
                };
                let decoded = decode_local_path(path_part);

                let candidate = self
                    .active_file
                    .as_deref()
                    .and_then(|f| f.parent())
                    .map(|dir| dir.join(&decoded))
                    .filter(|p| p.exists())
                    .or_else(|| {
                        let root_cand = self.file_tree.root.join(&decoded);
                        root_cand.exists().then_some(root_cand)
                    });

                if let Some(found) = candidate {
                    self.open_path(found, false, window, cx);
                    if let Some(anchor) = anchor_opt {
                        self.navigate_link(LinkTarget::HeadingAnchor(anchor), window, cx);
                    }
                } else {
                    self.set_toast(format!("File not found: {decoded}"), cx);
                }
            }
            LinkTarget::WikiLink { target, heading } => {
                if target.is_empty() {
                    if let Some(h) = heading {
                        self.navigate_link(LinkTarget::HeadingAnchor(h), window, cx);
                    }
                    return;
                }
                if let Some(found) = self
                    .file_tree
                    .resolve_wikilink(&target, self.active_file.as_deref())
                {
                    self.open_path(found, false, window, cx);
                    if let Some(h) = heading {
                        self.navigate_link(LinkTarget::HeadingAnchor(h), window, cx);
                    }
                } else {
                    self.set_toast(format!("Note not found in folder: [[{target}]]"), cx);
                }
            }
        }
    }

    pub fn copy_code(&mut self, block_id: String, code: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(code));
        self.copied_block = Some((block_id, Instant::now()));
        cx.notify();
    }

    pub fn toggle_block_key(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.toggled_blocks.remove(&key) {
            self.toggled_blocks.insert(key);
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn diagram_mouse_down(
        &mut self,
        diagram_id: &str,
        event: &MouseDownEvent,
        bounds: Bounds<Pixels>,
        dw: f32,
        dh: f32,
        fallback_vw: f32,
        cx: &mut Context<Self>,
    ) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        if f32::from(bounds.size.width) > 10.0 {
            state.last_bounds.set(bounds);
        }
        let eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);

        // Double-click toggles between 100% (anchored on clicked point) and Fit
        if event.click_count == 2 {
            self.active_diagram_drag = None;
            let anchor = Point {
                x: f32::from(event.position.x - bounds.origin.x),
                y: f32::from(event.position.y - bounds.origin.y),
            };
            if (eff.zoom - 1.0).abs() > 0.08 {
                let target_zoom = 1.0;
                let world_x = (anchor.x - eff.pan.x) / eff.zoom;
                let world_y = (anchor.y - eff.pan.y) / eff.zoom;
                let new_pan = Point {
                    x: anchor.x - world_x * target_zoom,
                    y: anchor.y - world_y * target_zoom,
                };
                state.zoom = Some(target_zoom);
                state.pan = clamp_pan(new_pan, dw, dh, target_zoom, eff.viewport_w, eff.viewport_h);
                state.user_controlled = true;
            } else if eff.fit_zoom < 0.95 {
                let target_zoom = eff.fit_zoom;
                state.zoom = Some(target_zoom);
                state.pan = Point {
                    x: (eff.viewport_w - dw * target_zoom) * 0.5,
                    y: (eff.viewport_h - dh * target_zoom) * 0.5,
                };
                state.user_controlled = true;
            } else {
                // Small diagram already at 100%: double-click zooms in to 175% at cursor
                let target_zoom = 1.75;
                let world_x = (anchor.x - eff.pan.x) / eff.zoom;
                let world_y = (anchor.y - eff.pan.y) / eff.zoom;
                let new_pan = Point {
                    x: anchor.x - world_x * target_zoom,
                    y: anchor.y - world_y * target_zoom,
                };
                state.zoom = Some(target_zoom);
                state.pan = clamp_pan(new_pan, dw, dh, target_zoom, eff.viewport_w, eff.viewport_h);
                state.user_controlled = true;
            }
            cx.notify();
            return;
        }

        state.zoom = Some(eff.zoom);
        state.pan = eff.pan;
        state.user_controlled = true;
        self.active_diagram_drag = Some(ActiveDiagramDrag {
            diagram_id: diagram_id.to_string(),
            start_mouse: event.position,
            start_pan: eff.pan,
            diagram_w: dw,
            diagram_h: dh,
            viewport_w: eff.viewport_w,
            viewport_h: eff.viewport_h,
            zoom: eff.zoom,
        });
        cx.notify();
    }

    pub fn diagram_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.active_diagram_drag.clone() else {
            return;
        };
        if !event.dragging() {
            self.active_diagram_drag = None;
            cx.notify();
            return;
        }
        let dx = f32::from(event.position.x - drag.start_mouse.x);
        let dy = f32::from(event.position.y - drag.start_mouse.y);
        let next_pan = clamp_pan(
            Point {
                x: drag.start_pan.x + dx,
                y: drag.start_pan.y + dy,
            },
            drag.diagram_w,
            drag.diagram_h,
            drag.zoom,
            drag.viewport_w,
            drag.viewport_h,
        );
        if let Some(state) = self.diagram_states.get_mut(&drag.diagram_id) {
            state.pan = next_pan;
            state.user_controlled = true;
        }
        cx.notify();
    }

    pub fn diagram_mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.active_diagram_drag.take().is_some() {
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn diagram_zoom_by(
        &mut self,
        diagram_id: &str,
        factor: f32,
        anchor_local: Option<Point<f32>>,
        measured_bounds: Option<Bounds<Pixels>>,
        dw: f32,
        dh: f32,
        fallback_vw: f32,
        cx: &mut Context<Self>,
    ) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        if let Some(bounds) = measured_bounds {
            if f32::from(bounds.size.width) > 10.0 {
                state.last_bounds.set(bounds);
            }
        }
        let eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);
        let new_zoom = (eff.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if (new_zoom - eff.zoom).abs() < 0.0005 {
            return;
        }

        let anchor = anchor_local.unwrap_or(Point {
            x: eff.viewport_w * 0.5,
            y: eff.viewport_h * 0.5,
        });
        let world_x = (anchor.x - eff.pan.x) / eff.zoom;
        let world_y = (anchor.y - eff.pan.y) / eff.zoom;
        let raw_pan = Point {
            x: anchor.x - world_x * new_zoom,
            y: anchor.y - world_y * new_zoom,
        };

        state.zoom = Some(new_zoom);
        state.user_controlled = true;
        let next_eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);
        state.pan = clamp_pan(raw_pan, dw, dh, new_zoom, next_eff.viewport_w, next_eff.viewport_h);
        cx.notify();
    }

    pub fn diagram_reset_100(
        &mut self,
        diagram_id: &str,
        dw: f32,
        dh: f32,
        fallback_vw: f32,
        cx: &mut Context<Self>,
    ) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        let eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);
        let target_zoom = 1.0;
        let pan = if dw <= eff.viewport_w && dh <= eff.viewport_h {
            Point {
                x: (eff.viewport_w - dw) * 0.5,
                y: (eff.viewport_h - dh) * 0.5,
            }
        } else {
            let cx_world = (eff.viewport_w * 0.5 - eff.pan.x) / eff.zoom;
            let cy_world = (eff.viewport_h * 0.5 - eff.pan.y) / eff.zoom;
            clamp_pan(
                Point {
                    x: eff.viewport_w * 0.5 - cx_world * target_zoom,
                    y: eff.viewport_h * 0.5 - cy_world * target_zoom,
                },
                dw,
                dh,
                target_zoom,
                eff.viewport_w,
                eff.viewport_h,
            )
        };
        state.zoom = Some(target_zoom);
        state.pan = pan;
        state.user_controlled = true;
        cx.notify();
    }

    pub fn diagram_fit(
        &mut self,
        diagram_id: &str,
        dw: f32,
        dh: f32,
        fallback_vw: f32,
        cx: &mut Context<Self>,
    ) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        let eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);
        let (_, base_vh, _) = compute_initial_layout(dw, dh, eff.viewport_w, state.expanded);
        let vh = if state.expanded || state.fill {
            eff.viewport_h
        } else {
            base_vh
        };
        let fit_z = compute_fit_zoom(dw, dh, eff.viewport_w, vh);
        state.zoom = Some(fit_z);
        state.pan = Point {
            x: (eff.viewport_w - dw * fit_z) * 0.5,
            y: (vh - dh * fit_z) * 0.5,
        };
        state.user_controlled = true;
        cx.notify();
    }

    /// Zooms to `zoom` around the viewport center.
    pub fn diagram_set_zoom(
        &mut self,
        diagram_id: &str,
        zoom: f32,
        dw: f32,
        dh: f32,
        fallback_vw: f32,
        cx: &mut Context<Self>,
    ) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        let eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);
        self.diagram_zoom_by(diagram_id, zoom / eff.zoom, None, None, dw, dh, fallback_vw, cx);
    }

    /// Steps to the next preset zoom level in or out.
    pub fn diagram_step_zoom(
        &mut self,
        diagram_id: &str,
        zoom_in: bool,
        dw: f32,
        dh: f32,
        fallback_vw: f32,
        cx: &mut Context<Self>,
    ) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        let eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);
        let target = diagram::next_preset(eff.zoom, zoom_in);
        self.diagram_set_zoom(diagram_id, target, dw, dh, fallback_vw, cx);
    }

    /// Pans by a scroll delta.
    pub fn diagram_pan_by(
        &mut self,
        diagram_id: &str,
        delta: Point<f32>,
        dw: f32,
        dh: f32,
        fallback_vw: f32,
        cx: &mut Context<Self>,
    ) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        let eff = resolve_effective_viewport(Some(state), dw, dh, fallback_vw);
        let pan = clamp_pan(
            point(eff.pan.x + delta.x, eff.pan.y + delta.y),
            dw,
            dh,
            eff.zoom,
            eff.viewport_w,
            eff.viewport_h,
        );
        if pan != eff.pan || state.zoom.is_none() {
            state.zoom = Some(eff.zoom);
            state.pan = pan;
            state.user_controlled = true;
            cx.notify();
        }
    }

    pub fn diagram_toggle_expand(&mut self, diagram_id: &str, cx: &mut Context<Self>) {
        let state = self.diagram_states.entry(diagram_id.to_string()).or_default();
        state.expanded = !state.expanded;
        cx.notify();
    }

    // Inline AVFoundation video player controls
    fn any_video_needs_fast_tick(&self) -> bool {
        self.active_video_scrub.is_some()
            || self.video_players.values().any(|p| p.needs_fast_tick())
    }

    fn tick_video_frames(&mut self, cx: &mut Context<Self>) {
        let mut any_changed = false;
        for player in self.video_players.values_mut() {
            let playing = player.is_playing;
            let time_bucket = (player.current_time * 4.) as u64;
            let duration = player.duration;
            if player.poll_frame() {
                any_changed |= player.update_surface(cx)
                    || playing != player.is_playing
                    || duration != player.duration
                    || time_bucket != (player.current_time * 4.) as u64;
            }
        }
        if any_changed {
            cx.notify();
        }
    }

    fn ensure_video_player(
        &mut self,
        video_id: &str,
        source: &VideoSource,
        init_muted: bool,
        init_loop: bool,
    ) -> Option<&mut InlineVideoPlayer> {
        if !self.video_players.contains_key(video_id) {
            match InlineVideoPlayer::open_source(source, init_muted, init_loop, false) {
                Ok(player) => {
                    self.video_players.insert(video_id.to_string(), player);
                }
                Err(_) => return None,
            }
        }
        self.video_players.get_mut(video_id)
    }

    pub fn video_toggle_play(
        &mut self,
        video_id: &str,
        source: &VideoSource,
        init_muted: bool,
        init_loop: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = self.ensure_video_player(video_id, source, init_muted, init_loop) {
            player.toggle_play();
            cx.notify();
        }
    }

    pub fn video_toggle_mute(
        &mut self,
        video_id: &str,
        source: &VideoSource,
        init_muted: bool,
        init_loop: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = self.ensure_video_player(video_id, source, init_muted, init_loop) {
            player.toggle_mute();
            cx.notify();
        }
    }

    pub fn video_toggle_loop(
        &mut self,
        video_id: &str,
        source: &VideoSource,
        init_muted: bool,
        init_loop: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(player) = self.ensure_video_player(video_id, source, init_muted, init_loop) {
            player.toggle_loop();
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn video_scrub_mouse_down(
        &mut self,
        video_id: &str,
        source: &VideoSource,
        event: &MouseDownEvent,
        track_bounds: Bounds<Pixels>,
        duration: f64,
        init_muted: bool,
        init_loop: bool,
        cx: &mut Context<Self>,
    ) {
        let track_w = f32::from(track_bounds.size.width).max(1.0);
        let frac = (f32::from(event.position.x - track_bounds.origin.x) / track_w).clamp(0.0, 1.0);
        if let Some(player) = self.ensure_video_player(video_id, source, init_muted, init_loop) {
            let eff_dur = if player.duration > 0.0 {
                player.duration
            } else {
                duration
            };
            player.seek_to(frac as f64 * eff_dur);
            self.active_video_scrub = Some(ActiveVideoScrub {
                video_id: video_id.to_string(),
                track_bounds,
                duration: eff_dur,
            });
            cx.notify();
        }
    }

    pub fn video_scrub_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(scrub) = self.active_video_scrub.clone() else {
            return;
        };
        if !event.dragging() {
            self.active_video_scrub = None;
            cx.notify();
            return;
        }
        let track_w = f32::from(scrub.track_bounds.size.width).max(1.0);
        let frac =
            (f32::from(event.position.x - scrub.track_bounds.origin.x) / track_w).clamp(0.0, 1.0);
        if let Some(player) = self.video_players.get_mut(&scrub.video_id) {
            player.seek_to(frac as f64 * scrub.duration);
        }
        cx.notify();
    }

    pub fn video_scrub_mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.active_video_scrub.take().is_some() {
            cx.notify();
        }
    }

    pub fn set_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        self.status_toast = Some((msg, Instant::now()));
        cx.notify();
    }

    pub fn prompt_open_file_or_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Open File or Folder".into()),
        });

        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(first) = paths.into_iter().next() {
                    let _ = this.update_in(cx, |view, window, cx| {
                        view.open_path(first, true, window, cx);
                    });
                }
            }
        })
        .detach();
    }

    /// Computes exact pixel max-width for Narrow (80ch), Regular (100ch), Wide (120ch), or Full
    /// by measuring the live advance width of `'0'` for the current reading font and zoom level.
    pub fn max_content_width_px(&self, window: &Window, theme_pal: &crate::theme::ThemePalette) -> Option<f32> {
        let chars = self.content_width.chars()?;
        let body_font = font(theme_pal.prose_font);
        let font_id = window.text_system().resolve_font(&body_font);
        let ch_px = window
            .text_system()
            .advance(font_id, px(self.font_size), '0')
            .map(|sz| f32::from(sz.width))
            .unwrap_or(self.font_size * 0.56)
            .clamp(self.font_size * 0.48, self.font_size * 0.72);
        Some(chars as f32 * ch_px)
    }

    pub fn update_window_title(&self, window: &mut Window) {
        let title = match &self.active_file {
            Some(p) => {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "mkdn-viewer".to_string());
                format!("{name} — mkdn-viewer")
            }
            None => {
                let folder = self
                    .file_tree
                    .root
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "mkdn-viewer".to_string());
                format!("{folder} — mkdn-viewer")
            }
        };
        window.set_window_title(&title);
    }

    // Action handlers
    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    /// Whether the document has separate Preview and Raw views.
    pub fn has_raw_view(&self) -> bool {
        matches!(
            self.document,
            ActiveDocument::Markdown { .. } | ActiveDocument::Html { .. }
        )
    }

    fn on_toggle_raw_view(&mut self, _: &ToggleRawView, _: &mut Window, cx: &mut Context<Self>) {
        if self.has_raw_view() {
            self.show_raw = !self.show_raw;
            cx.notify();
        } else if let ActiveDocument::Svg { show_source, .. } = &mut self.document {
            *show_source = !*show_source;
            cx.notify();
        }
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<Self>) {
        self.theme_mode = self.theme_mode.toggle();
        self.ensure_svg_rendered_for_theme();
        cx.notify();
    }

    fn on_set_width_narrow(&mut self, _: &SetWidthNarrow, _: &mut Window, cx: &mut Context<Self>) {
        self.content_width = ContentWidth::Narrow;
        cx.notify();
    }

    fn on_set_width_regular(&mut self, _: &SetWidthRegular, _: &mut Window, cx: &mut Context<Self>) {
        self.content_width = ContentWidth::Regular;
        cx.notify();
    }

    fn on_set_width_wide(&mut self, _: &SetWidthWide, _: &mut Window, cx: &mut Context<Self>) {
        self.content_width = ContentWidth::Wide;
        cx.notify();
    }

    fn on_set_width_full(&mut self, _: &SetWidthFull, _: &mut Window, cx: &mut Context<Self>) {
        self.content_width = ContentWidth::Full;
        cx.notify();
    }

    fn on_open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_open_file_or_folder(window, cx);
    }

    fn on_reload_file(&mut self, _: &ReloadFile, _: &mut Window, cx: &mut Context<Self>) {
        self.file_tree.refresh();
        if let Some(path) = self.active_file.clone() {
            self.load_file_contents(&path, false, cx);
        }
        cx.notify();
    }

    /// The zoomable standalone graphic (SVG or image) and its natural size, if one is shown.
    fn standalone_graphic(&self) -> Option<(&'static str, f32, f32)> {
        match &self.document {
            ActiveDocument::Svg {
                show_source: false,
                rendered_light,
                rendered_dark,
                ..
            } => {
                let rendered = match self.theme_mode {
                    ThemeMode::Light => rendered_light,
                    ThemeMode::Dark => rendered_dark,
                };
                let svg = rendered.as_ref()?.as_ref().ok()?;
                Some((diagram::STANDALONE_SVG, svg.logical_width, svg.logical_height))
            }
            ActiveDocument::Image {
                size: Some((w, h)), ..
            } => Some((diagram::STANDALONE_IMAGE, *w, *h)),
            _ => None,
        }
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, dw, dh)) = self.standalone_graphic() {
            let vw = self.pane_width(window);
            return self.diagram_step_zoom(id, true, dw, dh, vw, cx);
        }
        self.font_size = (self.font_size + 1.5).min(28.0);
        cx.notify();
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, dw, dh)) = self.standalone_graphic() {
            let vw = self.pane_width(window);
            return self.diagram_step_zoom(id, false, dw, dh, vw, cx);
        }
        self.font_size = (self.font_size - 1.5).max(11.0);
        cx.notify();
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, dw, dh)) = self.standalone_graphic() {
            let vw = self.pane_width(window);
            return self.diagram_reset_100(id, dw, dh, vw, cx);
        }
        self.font_size = 17.0;
        cx.notify();
    }

    fn on_zoom_to_fit(&mut self, _: &ZoomToFit, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, dw, dh)) = self.standalone_graphic() {
            let vw = self.pane_width(window);
            self.diagram_fit(id, dw, dh, vw, cx);
        }
    }

    fn pane_width(&self, window: &Window) -> f32 {
        (f32::from(window.viewport_size().width)
            - if self.sidebar_open { self.sidebar_width } else { 0.0 })
        .max(320.0)
    }

    // Text selection and copying

    pub fn selection_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(pos) = self.selection.hit(event.position, true) else {
            if self.selection.anchor.is_some() {
                self.selection.clear();
                cx.notify();
            }
            return;
        };
        if event.modifiers.shift && self.selection.anchor.is_some() {
            self.selection.head = Some(pos);
        } else {
            let (anchor, head) = match event.click_count {
                2 => self.selection.word_at(pos),
                n if n >= 3 => self.selection.segment_at(pos),
                _ => None,
            }
            .unwrap_or((pos, pos));
            self.selection.anchor = Some(anchor);
            self.selection.head = Some(head);
        }
        self.selection.dragging = event.click_count < 2;
        cx.notify();
    }

    fn selection_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.selection.dragging {
            return;
        }
        if !event.dragging() {
            self.selection.dragging = false;
            return;
        }
        // Scroll the preview when dragging past its top or bottom edge.
        let pane = self.selection.viewport.get();
        if self.has_raw_view() && !self.show_raw && f32::from(pane.size.height) > 0.0 {
            let y = event.position.y;
            let past = if y < pane.top() {
                y - pane.top()
            } else {
                (y - pane.bottom()).max(px(0.0))
            };
            if past != px(0.0) {
                if matches!(self.document, ActiveDocument::Html { .. }) {
                    let mut offset = self.content_scroll.offset();
                    let end = -self.content_scroll.max_offset().y;
                    offset.y = (offset.y - past).clamp(end, px(0.0));
                    self.content_scroll.set_offset(offset);
                    cx.notify();
                } else {
                    self.markdown_list.scroll_by(past);
                }
            }
        }
        if let Some(pos) = self.selection.hit(event.position, false)
            && self.selection.head != Some(pos)
        {
            self.selection.head = Some(pos);
            cx.notify();
        }
    }

    /// Text of the current selection in reading order.
    fn selected_text(&self) -> Option<String> {
        let source = |raw: &str| {
            let lines: Vec<&str> = raw.lines().collect();
            self.selection
                .text(lines.len(), selection::Sep::Line, |row| {
                    lines.get(row).map(|l| l.to_string())
                })
        };
        match &self.document {
            ActiveDocument::Markdown { raw, .. } | ActiveDocument::Html { raw, .. }
                if self.show_raw =>
            {
                source(raw)
            }
            // The whole page is one row, and always rendered.
            ActiveDocument::Html { .. } => {
                self.selection.text(1, selection::Sep::Block, |_| None)
            }
            ActiveDocument::Markdown { parsed, rows, .. } => {
                let offset = usize::from(parsed.frontmatter.is_some());
                let count = rows.len() + offset + 1;
                self.selection.text(count, selection::Sep::Block, |row| {
                    let row = row.checked_sub(offset)?;
                    match rows.get(row) {
                        Some(&(idx, first)) => Some(selection::block_text(
                            &parsed.blocks[idx],
                            Some(first..first + blocks::LIST_CHUNK),
                        )),
                        None => Some(
                            parsed
                                .footnotes
                                .iter()
                                .flat_map(|f| &f.blocks)
                                .map(|b| selection::block_text(b, None))
                                .collect::<Vec<_>>()
                                .join("\n"),
                        ),
                    }
                })
            }
            ActiveDocument::PlainText { raw, .. } => source(raw),
            ActiveDocument::Svg {
                raw,
                show_source: true,
                ..
            } => source(raw),
            _ => None,
        }
    }

    /// The whole document's text, copied by the toolbar button when nothing is selected.
    fn document_text(&self) -> Option<String> {
        match &self.document {
            ActiveDocument::Markdown { raw, .. }
            | ActiveDocument::Svg { raw, .. }
            | ActiveDocument::Html { raw, .. } => Some(raw.clone()),
            ActiveDocument::PlainText { raw, .. } => Some(raw.to_string()),
            _ => None,
        }
    }

    pub fn can_copy(&self) -> bool {
        matches!(
            self.document,
            ActiveDocument::Markdown { .. }
                | ActiveDocument::Svg { .. }
                | ActiveDocument::Html { .. }
                | ActiveDocument::PlainText { .. }
                | ActiveDocument::Table(_)
        )
    }

    pub fn has_selection(&self) -> bool {
        match &self.document {
            ActiveDocument::Table(t) => t.has_selection(),
            _ => self.selection.has_selection(),
        }
    }

    /// Toolbar Copy: the selection, or the whole document when nothing is selected.
    pub fn copy_from_toolbar(&mut self, cx: &mut Context<Self>) {
        let text = match &mut self.document {
            ActiveDocument::Table(t) => t.selection_or_all_text(),
            _ => self.selected_text().or_else(|| self.document_text()),
        };
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.copied_block = Some((TOOLBAR_COPY_ID.to_string(), Instant::now()));
            cx.notify();
        }
    }

    fn on_copy(&mut self, _: &CopyText, _: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.document, ActiveDocument::Table(_)) {
            return self.copy_table(cx);
        }
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.set_toast("Selection copied".into(), cx);
        }
    }

    fn on_select_all(&mut self, _: &SelectAllText, _: &mut Window, cx: &mut Context<Self>) {
        match &mut self.document {
            ActiveDocument::Table(t) => t.select_all(),
            ActiveDocument::Markdown { .. }
            | ActiveDocument::PlainText { .. }
            | ActiveDocument::Html { .. }
            | ActiveDocument::Svg {
                show_source: true, ..
            } => self.selection.select_all(),
            _ => return,
        }
        cx.notify();
    }

    fn on_clear_selection(&mut self, _: &ClearSelection, _: &mut Window, cx: &mut Context<Self>) {
        if let ActiveDocument::Table(t) = &mut self.document {
            t.escape();
        } else {
            self.selection.clear();
        }
        cx.notify();
    }

    fn on_quit(&mut self, _: &QuitApp, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }
}

impl Render for ViewerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = palette(self.theme_mode);
        let surface = (
            self.generation,
            self.show_raw,
            matches!(
                self.document,
                ActiveDocument::Svg {
                    show_source: true,
                    ..
                }
            ),
        );
        if self.selection_surface != surface {
            self.selection_surface = surface;
            self.selection.reset();
        }
        self.selection.begin_frame(pal.text_link.opacity(0.28));
        for id in [diagram::STANDALONE_SVG, diagram::STANDALONE_IMAGE] {
            self.diagram_states
                .entry(id.to_string())
                .or_insert_with(DiagramViewportState::filling)
                .fill = true;
        }
        if let ActiveDocument::Table(t) = &mut self.document {
            t.update_query(cx);
            t.animate_filters(window);
        }
        let max_width_px = self.max_content_width_px(window, &pal);
        let available_pane_px = (f32::from(window.viewport_size().width)
            - if self.sidebar_open { self.sidebar_width } else { 0.0 })
            .max(320.0);

        let pane = html::pane_size(window, self.sidebar_open.then_some(self.sidebar_width));
        self.ensure_html_page(pane, window.scale_factor(), cx);

        self.images.update(cx, |images, _| images.begin_frame());
        self.render_cache.html.begin_frame();
        let layout = (
            max_width_px
                .unwrap_or(available_pane_px)
                .min(available_pane_px - 80.),
            self.font_size,
        );
        if self.markdown_layout.replace(layout) != Some(layout) {
            self.markdown_list.remeasure();
        }

        div()
            .image_cache(self.images.clone())
            .id("mkdn-viewer-root")
            .key_context("MkdnViewer")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::table_key))
            .when(self.sidebar_resize.is_some(), |el| {
                el.cursor(gpui::CursorStyle::ResizeLeftRight)
            })
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if let Some(drag) = this.sidebar_resize {
                    if !event.dragging() {
                        this.sidebar_resize = None;
                    } else {
                        let x = f32::from(event.position.x);
                        this.sidebar_width = sidebar::clamp_width(
                            drag.start_width + x - drag.start_x,
                            f32::from(window.viewport_size().width),
                        );
                    }
                    cx.notify();
                    return;
                }
                if let ActiveDocument::Table(t) = &mut this.document
                    && event.dragging() && t.drag_to(event.position.x.into())
                {
                    cx.notify();
                }
                this.diagram_mouse_move(event, cx);
                this.video_scrub_mouse_move(event, cx);
                this.selection_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let ActiveDocument::Table(t) = &mut this.document
                        && t.end_drag()
                    {
                        cx.notify();
                    }
                    this.diagram_mouse_up(cx);
                    this.video_scrub_mouse_up(cx);
                    this.selection.dragging = false;
                    if this.sidebar_resize.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_raw_view))
            .on_action(cx.listener(Self::on_toggle_theme))
            .when(matches!(self.document, ActiveDocument::Markdown { .. }), |el| {
                el.on_action(cx.listener(Self::on_set_width_narrow))
                    .on_action(cx.listener(Self::on_set_width_regular))
                    .on_action(cx.listener(Self::on_set_width_wide))
                    .on_action(cx.listener(Self::on_set_width_full))
            })
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_reload_file))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_zoom_to_fit))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_clear_selection))
            .on_action(cx.listener(Self::on_quit))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(first) = paths.paths().first().cloned() {
                    this.open_path(first, true, window, cx);
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(pal.canvas_bg)
            .text_color(pal.text_primary)
            .font_family(pal.ui_font)
            // Integrated macOS titlebar + toolbar
            .child(toolbar::render_toolbar(self, &pal, cx))
            // Main 2-pane split body
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    // Left collapsible file-tree sidebar
                    .when(self.sidebar_open, |el| {
                        el.child(sidebar::render_sidebar(self, &pal, cx))
                    })
                    // Right Markdown / SVG content pane
                    .child(content::render_content_pane(
                        self,
                        &pal,
                        max_width_px,
                        available_pane_px,
                        cx,
                    )),
            )
            // Subtle floating toast notification
            .when_some(self.status_toast.as_ref(), |el, (msg, _)| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(16.0))
                        .right(px(20.0))
                        .px_3()
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(pal.surface_card)
                        .border_1()
                        .border_color(pal.border_strong)
                        .text_xs()
                        .text_color(pal.text_heading)
                        .shadow_md()
                        .child(msg.clone()),
                )
            })
    }
}

fn resolve_initial_target(arg: Option<PathBuf>) -> (PathBuf, Option<PathBuf>) {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(path) = arg else {
        return (cwd, None);
    };

    let resolved = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    let canonical = std::fs::canonicalize(&resolved).unwrap_or(resolved);

    if canonical.is_dir() {
        (canonical, None)
    } else if canonical.exists() {
        let dir = canonical
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or(cwd);
        (dir, Some(canonical))
    } else {
        (cwd, Some(canonical))
    }
}

fn decode_local_path(path: &str) -> String {
    percent_encoding::percent_decode_str(path)
        .decode_utf8_lossy()
        .into_owned()
}

#[test]
fn decode_path_keeps_query_punctuation() {
    assert_eq!(decode_local_path("C++/A&B=x%20y.md"), "C++/A&B=x y.md");
}
