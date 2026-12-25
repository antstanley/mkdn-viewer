//! Drives the real window contents with simulated input.
//!
//! Set `MKDN_SHOTS=<folder>` to save a picture of every step.
use super::*;
use crate::cli::{ThemeArg, WidthArg};
use gpui::{
    HeadlessAppContext, Modifiers, MouseUpEvent, ScrollDelta, ScrollEvent, TouchPhase, WindowHandle,
};

struct Harness {
    cx: HeadlessAppContext,
    window: WindowHandle<ViewerView>,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn temp_dir() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("mkdn-ui-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

impl Harness {
    /// Opens the first of `files`, which are written to a new folder.
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = temp_dir();
        for (name, content) in files {
            std::fs::write(dir.join(name), content).unwrap();
        }
        let first = dir.join(files[0].0);
        Self::open(first, dir, ThemeArg::Light)
    }

    fn open(path: PathBuf, dir: PathBuf, theme: ThemeArg) -> Self {
        let mut cx = HeadlessAppContext::with_platform(
            Arc::new(gpui_platform_apple::AppleTextSystem::new()),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        cx.update(|cx| crate::fonts::load_bundled_fonts(cx));
        let args = CliArgs {
            path: Some(path),
            theme,
            width: WidthArg::Regular,
            no_sidebar: true,
            build_icns: None,
        };
        let window = cx
            .open_window(gpui::size(px(1000.), px(800.)), |window, cx| {
                cx.new(|cx| ViewerView::new(&args, Default::default(), window, cx))
            })
            .unwrap();
        let mut this = Self { cx, window, dir };
        this.settle();
        this
    }

    /// Runs background work and draws until nothing changes.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.cx.run_until_parked();
            self.with(|_, window, _| window.refresh());
            self.draw();
        }
    }

    fn draw(&mut self) {
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                let _ = window.draw(cx);
            })
            .unwrap();
    }

    fn with<R>(
        &mut self,
        f: impl FnOnce(&mut ViewerView, &mut Window, &mut Context<ViewerView>) -> R,
    ) -> R {
        let window = self.window;
        self.cx.update(|cx| window.update(cx, f)).unwrap()
    }

    fn send(&mut self, event: impl gpui::InputEvent) {
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .unwrap();
        self.settle();
    }

    fn down(&mut self, x: f32, y: f32) {
        self.send(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        self.send(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            click_count: 1,
            ..Default::default()
        });
    }

    fn drag_to(&mut self, x: f32, y: f32) {
        self.send(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
    }

    fn up(&mut self, x: f32, y: f32) {
        self.send(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            click_count: 1,
            ..Default::default()
        });
    }

    fn click(&mut self, x: f32, y: f32) {
        self.down(x, y);
        self.up(x, y);
    }

    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        self.send(ScrollEvent {
            position: point(px(x), px(y)),
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        });
    }

    fn image(&mut self) -> image::RgbaImage {
        self.cx.capture_screenshot(self.window.into()).unwrap()
    }

    fn shot(&mut self, name: &str) {
        if let Some(dir) = std::env::var_os("MKDN_SHOTS") {
            let image = self.image();
            image.save(Path::new(&dir).join(format!("{name}.png"))).unwrap();
        }
    }
}

/// Renders any file, for looking at: `MKDN_SHOTS=<folder> MKDN_FILE=<file> cargo test shoot_file -- --ignored`.
#[test]
#[ignore = "manual tool"]
fn shoot_file() {
    let path = std::env::var_os("MKDN_FILE").expect("MKDN_FILE");
    for (theme, name) in [(ThemeArg::Light, "light"), (ThemeArg::Dark, "dark")] {
        let mut ui = Harness::open(PathBuf::from(&path), temp_dir(), theme);
        for page in 0..5 {
            ui.shot(&format!("{name}-{page}"));
            ui.scroll(500., 400., 0., -700.);
        }
    }
}

#[test]
fn html_tables_render_and_scroll_sideways() {
    let wide = "<td>a wide cell with words</td>".repeat(30).replace("<td>", "<td nowrap>");
    let mut ui = Harness::new(&[(
        "doc.md",
        &format!("Intro\n\n<table><tr>{wide}</tr></table>\n\nOutro\n"),
    )]);
    ui.shot("wide-table");
    let before = ui.image();
    ui.scroll(400., 145., -300., 0.);
    ui.shot("wide-table-scrolled");
    assert!(before != ui.image(), "the table did not scroll");
}

const PAGE: &str = "<!doctype html><title>T</title><style>body{margin:0;background:#0000ff}\
    .red{height:100px;background:#ff0000}.tall{height:3000px}\
    @media (prefers-color-scheme: dark){body{background:#00ff00}}</style>\
    <div class=red></div><div class=tall></div><h2 id=end>End</h2>";

#[test]
fn html_files_open_as_pages_with_a_raw_view() {
    let mut ui = Harness::new(&[("page.html", PAGE)]);
    // Two device pixels per logical pixel, below the 42 px toolbar.
    let at = |ui: &mut Harness, x: u32, y: u32| ui.image().get_pixel(x * 2, y * 2).0;
    ui.shot("page");
    assert_eq!(at(&mut ui, 5, 50), [255, 0, 0, 255]);
    assert_eq!(at(&mut ui, 990, 790), [0, 0, 255, 255]);

    ui.scroll(500., 400., 0., -200.);
    assert_eq!(at(&mut ui, 5, 50), [0, 0, 255, 255]);

    ui.with(|v, window, cx| v.on_toggle_theme(&ToggleTheme, window, cx));
    ui.settle();
    assert_eq!(at(&mut ui, 5, 50), [0, 255, 0, 255]);

    ui.with(|v, window, cx| v.on_toggle_raw_view(&ToggleRawView, window, cx));
    ui.settle();
    ui.shot("page-raw");
    assert!(at(&mut ui, 5, 50) != [0, 255, 0, 255]);
    ui.with(|v, window, cx| {
        v.on_select_all(&SelectAllText, window, cx);
    });
    ui.settle();
    assert_eq!(ui.with(|v, _, _| v.selected_text()).as_deref(), Some(PAGE));
}

#[test]
fn text_zoom_magnifies_pages() {
    let mut ui = Harness::new(&[("page.html", PAGE)]);
    let red_rows = |ui: &mut Harness| {
        let image = ui.image();
        image.rows().filter(|r| r.clone().nth(10).unwrap().0 == [255, 0, 0, 255]).count()
    };
    assert_eq!(red_rows(&mut ui), 200);
    ui.with(|v, _, _| v.font_size = 25.5);
    ui.settle();
    assert_eq!(red_rows(&mut ui), 300);
}
