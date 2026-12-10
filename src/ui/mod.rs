pub mod blocks;
pub mod content;
pub mod sidebar;
pub mod toolbar;

use gpui::{
    App, ClipboardItem, Context, ExternalPaths, FocusHandle, Focusable, PathPromptOptions,
    ScrollHandle, Window, WindowAppearance, actions, div, font, point, prelude::*, px,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cli::{CliArgs, ThemeArg};
use crate::file_tree::{FileKind, FileTree, classify_path};
use crate::markdown::{ParsedDocument, parse_markdown};
use crate::markdown::inline::LinkTarget;
use crate::svg_render::{RenderedSvg, render_svg_file};
use crate::theme::{ContentWidth, FontStyleMode, ThemeMode, palette};
use crate::watcher::FileWatcher;

actions!(
    mkdn_viewer,
    [
        ToggleSidebar,
        ToggleTheme,
        ToggleFontStyle,
        SetWidthNarrow,
        SetWidthRegular,
        SetWidthWide,
        SetWidthFull,
        OpenFile,
        ReloadFile,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        QuitApp,
    ]
);

/// Thread-safe queue used to deliver macOS `application:openURLs:` file open requests
/// from the platform callback into the active GPUI window.
pub type PendingOpenQueue = Arc<Mutex<Vec<PathBuf>>>;

pub enum ActiveDocument {
    Markdown {
        path: PathBuf,
        parsed: ParsedDocument,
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
    Image {
        path: PathBuf,
    },
    PlainText {
        path: PathBuf,
        raw: String,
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
    pub font_style: FontStyleMode,
    pub content_width: ContentWidth,
    pub sidebar_open: bool,
    pub font_size: f32,

    pub file_tree: FileTree,
    pub active_file: Option<PathBuf>,
    pub document: ActiveDocument,
    pub frontmatter_expanded: bool,
    /// Tracks toggled interactive blocks (foldable callouts, `<details>`, Mermaid/SVG source toggles).
    pub toggled_blocks: HashSet<String>,
    /// Tracks the last copied code block ID and timestamp for brief "Copied ✓" feedback.
    pub copied_block: Option<(String, Instant)>,
    /// Optional transient status message (e.g. broken wikilink or reload feedback).
    pub status_toast: Option<(String, Instant)>,

    pub sidebar_scroll: ScrollHandle,
    pub content_scroll: ScrollHandle,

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
            font_style: FontStyleMode::Handcrafted,
            content_width,
            sidebar_open: !args.no_sidebar,
            font_size: 16.0,
            file_tree,
            active_file: None,
            document: ActiveDocument::Empty,
            frontmatter_expanded: true,
            toggled_blocks: HashSet::new(),
            copied_block: None,
            status_toast: None,
            sidebar_scroll: ScrollHandle::new(),
            content_scroll: ScrollHandle::new(),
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
                cx.notify();
            })
            .detach();
        }

        // Periodic lightweight poller (150ms) for live file changes, macOS openURLs events, and toast expiry
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let still_alive = this
                    .update_in(cx, |view, window, cx| {
                        view.tick_background_events(window, cx);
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
                needs_notify = true;
            }
            if active_changed {
                if let Some(path) = self.active_file.clone() {
                    self.load_file_contents(&path, false);
                    needs_notify = true;
                }
            }
        }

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
        self.toggled_blocks.clear();
        self.load_file_contents(&canonical, true);
        self.watcher = FileWatcher::new(&self.file_tree.root, Some(&canonical));
        self.update_window_title(window);
        cx.notify();
    }

    fn load_file_contents(&mut self, path: &Path, reset_scroll: bool) {
        if reset_scroll {
            self.content_scroll.set_offset(point(px(0.), px(0.)));
        }

        match classify_path(path) {
            FileKind::Markdown => match std::fs::read_to_string(path) {
                Ok(raw) => {
                    let parsed = parse_markdown(&raw);
                    let mut heading_indices = HashMap::new();
                    let fm_offset = if parsed.frontmatter.is_some() { 1 } else { 0 };
                    for (idx, block) in parsed.blocks.iter().enumerate() {
                        if let crate::markdown::Block::Heading { slug, .. } = block {
                            heading_indices.entry(slug.clone()).or_insert(idx + fm_offset);
                        }
                    }
                    self.document = ActiveDocument::Markdown {
                        path: path.to_path_buf(),
                        parsed,
                        heading_indices,
                    };
                }
                Err(err) => {
                    self.document = ActiveDocument::Error {
                        path: path.to_path_buf(),
                        message: format!("Could not read file: {err}"),
                    };
                }
            },
            FileKind::Svg => match std::fs::read_to_string(path) {
                Ok(raw) => {
                    let rendered = render_svg_file(path, self.theme_mode)
                        .map_err(|e| e.to_string());
                    let (rendered_light, rendered_dark) = match self.theme_mode {
                        ThemeMode::Light => (Some(rendered), None),
                        ThemeMode::Dark => (None, Some(rendered)),
                    };
                    self.document = ActiveDocument::Svg {
                        path: path.to_path_buf(),
                        raw,
                        rendered_light,
                        rendered_dark,
                        show_source: false,
                    };
                }
                Err(err) => {
                    self.document = ActiveDocument::Error {
                        path: path.to_path_buf(),
                        message: format!("Could not read SVG: {err}"),
                    };
                }
            },
            FileKind::Image => {
                self.document = ActiveDocument::Image {
                    path: path.to_path_buf(),
                };
            }
            FileKind::Other | FileKind::Directory => match std::fs::read_to_string(path) {
                Ok(raw) => {
                    self.document = ActiveDocument::PlainText {
                        path: path.to_path_buf(),
                        raw,
                    };
                }
                Err(_) => {
                    self.document = ActiveDocument::Error {
                        path: path.to_path_buf(),
                        message: "Binary or unreadable file format.".to_string(),
                    };
                }
            },
        }
    }

    pub fn ensure_svg_rendered_for_theme(&mut self) {
        if let ActiveDocument::Svg {
            path,
            rendered_light,
            rendered_dark,
            ..
        } = &mut self.document
        {
            match self.theme_mode {
                ThemeMode::Light if rendered_light.is_none() => {
                    *rendered_light =
                        Some(render_svg_file(path, ThemeMode::Light).map_err(|e| e.to_string()));
                }
                ThemeMode::Dark if rendered_dark.is_none() => {
                    *rendered_dark =
                        Some(render_svg_file(path, ThemeMode::Dark).map_err(|e| e.to_string()));
                }
                _ => {}
            }
        }
    }

    pub fn navigate_link(&mut self, target: LinkTarget, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            LinkTarget::External(url) => {
                cx.open_url(&url);
            }
            LinkTarget::HeadingAnchor(anchor) => {
                let slug = crate::markdown::obsidian::slugify_heading(&anchor);
                if let ActiveDocument::Markdown {
                    heading_indices, ..
                } = &self.document
                {
                    if let Some(&idx) = heading_indices.get(&slug).or_else(|| heading_indices.get(&anchor)) {
                        self.content_scroll.scroll_to_item(idx);
                        cx.notify();
                    }
                }
            }
            LinkTarget::LocalFile(rel) => {
                let (path_part, anchor_opt) = match rel.split_once('#') {
                    Some((p, a)) => (p, Some(a.to_string())),
                    None => (rel.as_str(), None),
                };
                let decoded = url::form_urlencoded::parse(path_part.as_bytes())
                    .next()
                    .map(|(k, _)| k.into_owned())
                    .unwrap_or_else(|| path_part.replace("%20", " "));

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

    pub fn set_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        self.status_toast = Some((msg, Instant::now()));
        cx.notify();
    }

    pub fn prompt_open_file_or_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Open Markdown, SVG, or Folder".into()),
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

    fn on_toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<Self>) {
        self.theme_mode = self.theme_mode.toggle();
        self.ensure_svg_rendered_for_theme();
        cx.notify();
    }

    fn on_toggle_font_style(&mut self, _: &ToggleFontStyle, _: &mut Window, cx: &mut Context<Self>) {
        self.font_style = self.font_style.toggle();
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
            self.load_file_contents(&path, false);
            self.set_toast("Reloaded".to_string(), cx);
        }
        cx.notify();
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.font_size = (self.font_size + 1.5).min(28.0);
        cx.notify();
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.font_size = (self.font_size - 1.5).max(11.0);
        cx.notify();
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.font_size = 16.0;
        cx.notify();
    }

    fn on_quit(&mut self, _: &QuitApp, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }
}

impl Render for ViewerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = palette(self.theme_mode, self.font_style);
        let max_width_px = self.max_content_width_px(window, &pal);

        div()
            .id("mkdn-viewer-root")
            .key_context("MkdnViewer")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_toggle_font_style))
            .on_action(cx.listener(Self::on_set_width_narrow))
            .on_action(cx.listener(Self::on_set_width_regular))
            .on_action(cx.listener(Self::on_set_width_wide))
            .on_action(cx.listener(Self::on_set_width_full))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_reload_file))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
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
