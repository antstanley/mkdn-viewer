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
