use super::*;

fn view(width: f32) -> View {
    View {
        width,
        height: 600.0,
        scale: 2.0,
        zoom: 1.0,
        dark: false,
    }
}

fn page(source: &str, width: f32) -> Page {
    Page::new(source, None, None, false, view(width), &Loader::offline()).unwrap()
}

fn copied(page: &Page) -> String {
    let mut out = String::new();
    for (i, seg) in page.segments().iter().enumerate() {
        if i > 0 {
            seg.sep.push_to(&mut out);
        }
        out.push_str(&seg.text);
    }
    out
}

/// The BGRA value of the pixel at a logical position.
fn pixel(page: &mut Page, x: f32, y: f32) -> [u8; 4] {
    let scale = page.view().scale;
    let px = page
        .render((x * scale) as u32, (y * scale) as u32, 1, 1)
        .unwrap();
    px.try_into().unwrap()
}

#[test]
fn copies_tables_with_tabs_and_accounts_for_spans() {
    let page = page(
        "<table><tr><th>A</th><th>B</th><th>C</th></tr>\
         <tr><td rowspan=2>1</td><td colspan=2>2</td></tr>\
         <tr><td></td><td><p>x</p><p>y</p></td></tr></table><p>After</p>",
        600.0,
    );
    assert_eq!(copied(&page), "A\tB\tC\n1\t2\n\t\tx\ny\n\nAfter");
}

#[test]
fn relayout_follows_the_width_and_reports_overflow() {
    let mut page = page("<p>one two three four five six seven eight nine ten</p>", 600.0);
    let wide = page.size();
    page.update(view(100.0)).unwrap();
    assert!(page.size().1 > wide.1);

    // Measuring other widths must not look like a change to the page.
    let version = page.version();
    let size = page.size();
    assert_ne!(page.measure(view(300.0)).unwrap(), size);
    assert_ne!(page.version(), version);
    assert_eq!(page.measure(view(100.0)).unwrap(), size);
    page.update(view(100.0)).unwrap();
    assert_eq!((page.version(), page.size()), (version, size));

    let page = self::page("<div style='width: 900px; height: 10px'></div>", 300.0);
    assert!(page.size().0 >= 900.0, "{:?}", page.size());
}

#[test]
fn zoom_scales_layout() {
    let page = Page::new(
        "<body style='margin:0'><div style='height: 100px'></div>",
        None,
        None,
        true,
        View { zoom: 2.0, ..view(400.0) },
        &Loader::offline(),
    )
    .unwrap();
    assert_eq!(page.size(), (400.0, 200.0));
}

#[test]
fn paints_any_region_without_repeating_fixed_elements() {
    let mut page = page(
        "<style>body{margin:0}.f{position:fixed;top:0;left:0;width:20px;height:20px;background:#f00}\
         .tall{height:3000px}.end{height:20px;background:#00f}</style>\
         <div class=f></div><div class=tall></div><div class=end></div>",
        300.0,
    );
    assert_eq!(pixel(&mut page, 5.0, 5.0), [0, 0, 255, 255]);
    assert_eq!(pixel(&mut page, 5.0, 1505.0), [0, 0, 0, 0]);
    assert_eq!(pixel(&mut page, 5.0, 3010.0), [255, 0, 0, 255]);
}

#[test]
fn scripts_and_iframes_do_nothing() {
    let page = page(
        "<p id=a>static</p><script>document.getElementById('a').textContent='ran'</script>\
         <iframe srcdoc='<p>framed</p>'></iframe>",
        300.0,
    );
    assert_eq!(copied(&page), "static");
}

#[test]
fn finds_links_and_toggles_details() {
    let mut page = page(
        "<p>See <a href='other.md#x'>the <b>docs</b></a>.</p>\
         <details><summary>More</summary><p>Hidden</p></details>",
        400.0,
    );
    assert!(
        page.areas()
            .iter()
            .any(|a| a.action == Action::Link("other.md#x".into()) && a.bounds.w > 0.0)
    );
    assert!(!copied(&page).contains("Hidden"));
    let details = page
        .areas()
        .iter()
        .find_map(|a| match a.action {
            Action::Toggle(id) => Some(id),
            _ => None,
        })
        .unwrap();
    let version = page.version();
    page.toggle(details).unwrap();
    assert!(copied(&page).contains("Hidden"));
    assert_ne!(page.version(), version);
    page.toggle(details).unwrap();
    assert!(!copied(&page).contains("Hidden"));
}

#[test]
fn hit_testing_and_highlights_agree() {
    let page = page("<body style='margin:20px'><p>Hello wide world</p>", 400.0);
    let seg = &page.segments()[0];
    let rects = page.highlight(0, 6..10);
    assert_eq!(rects.len(), 1);
    let r = rects[0];
    let y = r.y + r.h * 0.5;
    assert_eq!(page.offset_at(0, r.x + 1.0, y), 6);
    assert_eq!(page.offset_at(0, r.x + r.w - 1.0, y), 10);
    assert_eq!(page.offset_at(0, 5000.0, y), seg.text.len());
    assert!(r.x >= seg.bounds.x && r.x + r.w <= seg.bounds.x + seg.bounds.w);
}

#[test]
fn anchors_have_positions() {
    let page = page("<div style='height:500px'></div><h2 id=here>Here</h2>", 400.0);
    assert!(page.anchor_y("here").unwrap() >= 500.0);
    assert!(page.anchor_y("missing").is_none());
}

#[test]
fn hostile_nesting_and_size_are_refused() {
    let deep = "<div>".repeat(5000);
    assert!(Page::new(&deep, None, None, false, view(300.0), &Loader::offline()).is_err());
    let big = " ".repeat(MAX_SOURCE_BYTES + 1);
    assert!(Page::new(&big, None, None, false, view(300.0), &Loader::offline()).is_err());
}

/// The deepest page that is accepted must fit in a worker thread's 2 MiB stack, which is
/// smaller than the main thread's.
#[test]
fn deepest_accepted_pages_do_not_overflow_the_stack() {
    for (open, item) in [
        ("<div>", "x"),
        ("<span>", "x"),
        ("<div style='display:flex'>", "x"),
        ("<div style='display:grid'>", "x"),
        ("<table><tr><td>", "x"),
        ("<ul><li>", "x"),
    ] {
        let tags = open.matches('<').count() + usize::from(open.starts_with("<table"));
        let source = open.repeat((MAX_DEPTH - 6) / tags) + item;
        let mut page = page(&source, 800.0);
        assert!(page.render(0, 0, 64, 64).is_some(), "{open}");
    }
}

#[test]
fn local_images_load_relative_to_the_file() {
    let dir = std::env::temp_dir().join(format!("mkdn-html-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 255, 0, 255]))
        .save(dir.join("green.png"))
        .unwrap();
    std::fs::write(dir.join("style.css"), "body{margin:0} img{display:block;width:50px}").unwrap();
    let mut page = Page::new(
        "<link rel=stylesheet href=style.css><img src=green.png>",
        Some(&dir.join("page.html")),
        None,
        false,
        view(300.0),
        &Loader::offline(),
    )
    .unwrap();
    page.update(view(300.0)).unwrap();
    let color = pixel(&mut page, 25.0, 25.0);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(color, [0, 255, 0, 255]);
}

/// `MKDN_FILE=<file.md> cargo test --config profile.dev.opt-level=2 time_blocks -- --nocapture --ignored`
#[test]
#[ignore = "manual tool"]
fn time_blocks() {
    let path = std::env::var_os("MKDN_FILE").expect("MKDN_FILE");
    warm_up();
    let source = std::fs::read_to_string(path).unwrap();
    let (mut new, mut again, mut paint) = (Vec::new(), Vec::new(), Vec::new());
    let time = |out: &mut Vec<f64>, f: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        f();
        out.push(start.elapsed().as_secs_f64() * 1000.0);
    };
    for block in crate::markdown::parse_markdown(&source).blocks {
        let crate::markdown::Block::Html { source, .. } = block else {
            continue;
        };
        let mut made = None;
        time(&mut new, &mut || made = Some(page(&source, 900.0)));
        let mut page = made.unwrap();
        time(&mut again, &mut || page.update(view(800.0)).unwrap());
        let h = (page.size().1 * 2.0) as u32;
        time(&mut paint, &mut || {
            page.render(0, 0, 2048, h.clamp(1, 1024)).unwrap();
        });
    }
    for (name, mut times) in [("open", new), ("relayout", again), ("tile", paint)] {
        times.sort_by(f64::total_cmp);
        println!(
            "{name}: n={} median={:.1}ms max={:.1}ms",
            times.len(),
            times[times.len() / 2],
            times[times.len() - 1]
        );
    }
}

#[test]
fn shrinking_does_not_leave_a_stale_width() {
    let mut page = page("<style>body{margin:0}</style><p>Short</p>", 600.0);
    assert_eq!(page.size().0, 600.0);
    page.update(view(400.0)).unwrap();
    assert_eq!(page.size().0, 400.0);
}

#[test]
fn decodes_legacy_encodings() {
    assert_eq!(decode("\u{feff}café".into()), "café");
    assert_eq!(decode(b"caf\xe9 \x80".to_vec()), "café €");
    let mut greek = b"<meta http-equiv=x content='text/html; charset=iso-8859-7'>".to_vec();
    greek.push(0xe1);
    assert!(decode(greek).ends_with('α'));
}

/// `cargo test --config profile.dev.opt-level=2 time_big_pages -- --ignored --nocapture`
#[test]
#[ignore = "manual tool"]
fn time_big_pages() {
    warm_up();
    let para = "<p>Some <b>bold</b> text with a <a href=x>link</a> and more words to wrap.</p>\n";
    let row = "<tr><td>one</td><td>two words</td><td><code>three</code></td></tr>\n";
    for mib in [1, 2, 3] {
        for (name, part) in [("paragraphs", para), ("table", row)] {
            let source = part.repeat(mib * 1024 * 1024 / part.len() - 10);
            let source = if name == "table" { format!("<table>{source}") } else { source };
            let start = std::time::Instant::now();
            let page = Page::new(&source, None, None, true, view(1000.0), &Loader::offline());
            println!("{name} {mib} MiB: {:?} ok={}", start.elapsed(), page.is_ok());
        }
    }
}
