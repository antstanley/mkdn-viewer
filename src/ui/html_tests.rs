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

impl Harness {
    /// Window position just inside the start of the text segment containing `text`.
    fn start_of(&mut self, text: &str) -> (f32, f32) {
        let bounds = self
            .with(|v, _, _| v.selection.find(text))
            .unwrap_or_else(|| panic!("{text:?} is not on screen"));
        (f32::from(bounds.left()) + 1., f32::from(bounds.center().y))
    }

    fn selected(&mut self) -> String {
        self.with(|v, _, _| v.selected_text()).unwrap_or_default()
    }

    fn file(&mut self) -> String {
        self.with(|v, _, _| {
            let path = v.active_file.clone().unwrap();
            path.file_name().unwrap().to_string_lossy().into_owned()
        })
    }
}

const TABLE: &str = "<table><tr><th>Name</th><th>Size</th></tr>\
    <tr><td>alpha</td><td>1</td></tr><tr><td>beta</td><td>2</td></tr></table>";

#[test]
fn dragging_from_markdown_into_an_html_table_copies_both() {
    let mut ui = Harness::new(&[("doc.md", &format!("Intro words\n\n{TABLE}\n\nOutro\n"))]);
    let (x, y) = ui.start_of("Intro");
    ui.down(x, y);
    let (x, y) = ui.start_of("beta");
    ui.drag_to(x + 200., y);
    ui.up(x + 200., y);
    ui.shot("drag-into-table");
    assert_eq!(ui.selected(), "Intro words\n\nName\tSize\nalpha\t1\nbeta\t2");

    // A click elsewhere clears it.
    ui.click(500., 700.);
    assert_eq!(ui.selected(), "");
}

#[test]
fn double_click_selects_a_word_in_html() {
    let mut ui = Harness::new(&[("doc.md", "<table><tr><td>some words here</td></tr></table>")]);
    let (x, y) = ui.start_of("some words");
    ui.send(MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(x + 5.), px(y)),
        click_count: 2,
        ..Default::default()
    });
    assert_eq!(ui.selected(), "some");
}

#[test]
fn select_all_includes_tables_that_are_off_screen() {
    let filler = "Line\n\n".repeat(200);
    let mut ui = Harness::new(&[("doc.md", &format!("{filler}{TABLE}\n"))]);
    ui.with(|v, window, cx| v.on_select_all(&SelectAllText, window, cx));
    ui.settle();
    assert!(ui.selected().ends_with("Line\n\nName\tSize\nalpha\t1\nbeta\t2"));
}

#[test]
fn links_in_html_open_files_and_jump_to_anchors() {
    let filler = "<p>filler</p>".repeat(200);
    let page = format!("<p><a href='#far'>Down</a></p>{filler}<h2 id=far>Far away</h2>");
    let files: &[(&str, &str)] = &[
        (
            "doc.md",
            "<p><a href='page.html?x=1#far'>To page</a></p>\n\n\
             <p><a href='javascript:alert(1)'>Script</a> <a>None</a></p>\n",
        ),
        ("page.html", &page),
    ];
    let mut ui = Harness::new(files);
    let (x, y) = ui.start_of("Script");
    ui.click(x + 3., y);
    assert_eq!(ui.file(), "doc.md");

    // Dragging across a link selects its text instead of opening it.
    let (x, y) = ui.start_of("To page");
    ui.down(x, y);
    ui.drag_to(x + 30., y);
    ui.up(x + 30., y);
    assert_eq!(ui.file(), "doc.md");
    assert!(!ui.selected().is_empty());

    ui.click(500., 700.);
    ui.click(x + 3., y);
    assert_eq!(ui.file(), "page.html");
    ui.start_of("Far away");

    ui.with(|v, _, _| v.content_scroll.set_offset(point(px(0.), px(0.))));
    ui.settle();
    let (x, y) = ui.start_of("Down");
    ui.click(x + 3., y);
    ui.start_of("Far away");
}

#[test]
fn summaries_open_and_close() {
    let mut ui = Harness::new(&[(
        "page.html",
        "<details><summary>More</summary><p>Hidden text</p></details><p>After</p>",
    )]);
    let hidden = |ui: &mut Harness| ui.with(|v, _, _| v.selection.find("Hidden text").is_none());
    assert!(hidden(&mut ui));
    let (x, y) = ui.start_of("More");
    ui.click(x + 3., y);
    assert!(!hidden(&mut ui));
    ui.shot("details-open");
    ui.click(x + 3., y);
    assert!(hidden(&mut ui));
}

#[test]
fn dragging_past_the_edge_scrolls_a_page() {
    let body: String = (0..300).map(|i| format!("<p>Row {i}.</p>")).collect();
    let mut ui = Harness::new(&[("page.html", &body)]);
    let (x, y) = ui.start_of("Row 0.");
    ui.down(x, y);
    for _ in 0..5 {
        ui.drag_to(400., 900.);
    }
    ui.up(400., 900.);
    ui.shot("page-drag");
    let (offset, max) = ui.with(|v, _, _| (v.content_scroll.offset(), v.content_scroll.max_offset()));
    assert!(offset.y <= px(-400.), "{offset:?} {max:?}");
    let text = ui.selected();
    assert!(text.starts_with("Row 0.\n\nRow 1.") && text.contains("Row 30."), "{text}");

    ui.with(|v, window, cx| v.on_select_all(&SelectAllText, window, cx));
    ui.settle();
    assert!(ui.selected().ends_with("Row 299."));
}

#[test]
fn selection_follows_a_sideways_scrolled_table() {
    let cells: String = (0..40).map(|i| format!("<td nowrap>cell number {i}</td>")).collect();
    let mut ui = Harness::new(&[("doc.md", &format!("<table><tr>{cells}</tr></table>"))]);
    let (_, y) = ui.start_of("number 0");
    ui.scroll(400., y, -2000., 0.);
    let (x, y) = ui.start_of("number 18");
    ui.down(x, y);
    ui.drag_to(x + 300., y);
    ui.up(x + 300., y);
    ui.shot("scrolled-selection");
    assert!(ui.selected().starts_with("cell number 18\tcell number 19"), "{}", ui.selected());

    // The scrollbar moves the table back.
    let bar = y + 32.;
    let thumb = ui.with(|_, window, _| f32::from(window.viewport_size().width) * 0.5);
    ui.down(thumb, bar);
    ui.drag_to(0., bar);
    ui.up(0., bar);
    ui.shot("scrollbar-dragged");
    ui.start_of("number 0");
}

#[test]
fn dragging_past_the_edge_scrolls_markdown() {
    let mut ui = Harness::new(&[("doc.md", &"Line of text\n\n".repeat(200))]);
    let (x, y) = ui.start_of("Line");
    ui.down(x, y);
    for _ in 0..5 {
        ui.drag_to(400., 900.);
    }
    ui.up(400., 900.);
    assert!(ui.with(|v, _, _| v.markdown_list.logical_scroll_top().item_ix) > 5);
}

#[test]
fn large_images_appear_once_loaded_and_missing_ones_do_not_block() {
    let mut ui = Harness::new(&[("empty.md", "")]);
    // Noise doesn't compress, which makes the file too large to load before the first frame.
    let mut seed = 1u32;
    let image = image::RgbImage::from_fn(500, 500, |x, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let n = (seed >> 24) as u8;
        image::Rgb(if x < 50 { [255, 0, 0] } else { [n, n ^ x as u8, 255 - n] })
    });
    image.save(ui.dir.join("big.png")).unwrap();
    assert!(std::fs::metadata(ui.dir.join("big.png")).unwrap().len() > 256 * 1024);
    let page = ui.dir.join("page.html");
    let source = "<style>body{margin:0}</style><img src=big.png style='display:block'>\
        <img src='https://example.com/404.png'><p>After</p>";
    std::fs::write(&page, source).unwrap();
    ui.with(|v, window, cx| v.open_path(page, false, window, cx));
    for _ in 0..3 {
        ui.settle();
        ui.cx.advance_clock(Duration::from_millis(200));
    }
    ui.settle();
    ui.shot("large-image");
    assert_eq!(ui.image().get_pixel(40, 300).0, [255, 0, 0, 255]);
    let (_, y) = ui.start_of("After");
    assert!(y > 500., "text did not move below the image: {y}");
}
