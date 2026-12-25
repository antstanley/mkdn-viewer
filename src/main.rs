mod cli;
mod file_input;
mod file_tree;
mod fonts;
mod frontmatter;
mod highlight;
mod html;
mod markdown;
mod mermaid;
mod native_image;
mod remote;
mod svg_render;
mod theme;
mod ui;
mod video;
mod video_kind;
mod table_data;
mod watcher;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, point,
    prelude::*, px, size,
};
use gpui_platform::application;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use url::Url;

use cli::CliArgs;
use ui::{
    OpenFile, PendingOpenQueue, QuitApp, ReloadFile, SetWidthFull, SetWidthNarrow, SetWidthRegular,
    SetWidthWide, ToggleRawView, ToggleSidebar, ToggleTheme, ViewerView, ZoomIn, ZoomOut,
    ZoomReset, ZoomToFit, CopyText, SelectAllText, ClearSelection,
};

fn decode_macos_url(raw: &str) -> Option<PathBuf> {
    if let Ok(url) = Url::parse(raw) {
        if url.scheme() == "file" {
            return url.to_file_path().ok();
        }
    }
    let direct = PathBuf::from(raw);
    direct.exists().then_some(direct)
}

fn main() {
    let args = CliArgs::parse_macos_safe();

    if let Some(ref spec) = args.build_icns {
        let input = PathBuf::from(&spec[0]);
        let output = PathBuf::from(&spec[1]);
        if let Err(err) = svg_render::build_macos_icns(&input, &output) {
            eprintln!("Error building macOS .icns icon: {err:#}");
            std::process::exit(1);
        }
        return;
    }

    let pending_opens: PendingOpenQueue = Arc::new(Mutex::new(Vec::new()));

    let app = application().with_http_client(Arc::new(remote::NsUrlSessionHttpClient::new()));

    // Handle macOS Finder double-click, "Open With", `open -a MkdnViewer`, and Dock drop URLs
    {
        let queue = pending_opens.clone();
        app.on_open_urls(move |urls: Vec<String>| {
            if let Ok(mut guard) = queue.lock() {
                for raw in urls {
                    if let Some(path) = decode_macos_url(&raw) {
                        guard.push(path);
                    }
                }
            }
        });
    }

    // Reopen a window when the user clicks the Dock icon with no open windows
    {
        let args_reopen = args.clone();
        let queue_reopen = pending_opens.clone();
        app.on_reopen(move |cx: &mut App| {
            if cx.windows().is_empty() {
                open_main_window(&args_reopen, queue_reopen.clone(), cx);
            } else {
                cx.activate(true);
            }
        });
    }

    app.run(move |cx: &mut App| {
        fonts::load_bundled_fonts(cx);
        register_keybindings_and_menus(cx);
        open_main_window(&args, pending_opens.clone(), cx);
        cx.activate(true);
    });
}

fn open_main_window(args: &CliArgs, pending_opens: PendingOpenQueue, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1240.0), px(840.0)), cx);
    let args_owned = args.clone();

    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(640.0), px(420.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("mkdn-viewer".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.0), px(14.0))),
            }),
            focus: true,
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| ViewerView::new(&args_owned, pending_opens, window, cx)),
    )
    .detach_and_log_err(cx);
}

fn register_keybindings_and_menus(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-\\", ToggleSidebar, None),
        KeyBinding::new("cmd-e", ToggleRawView, None),
        KeyBinding::new("cmd-shift-t", ToggleTheme, None),
        KeyBinding::new("cmd-1", SetWidthNarrow, None),
        KeyBinding::new("cmd-2", SetWidthRegular, None),
        KeyBinding::new("cmd-3", SetWidthWide, None),
        KeyBinding::new("cmd-4", SetWidthFull, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("cmd-r", ReloadFile, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("cmd-9", ZoomToFit, None),
        KeyBinding::new("cmd-c", CopyText, None),
        KeyBinding::new("cmd-a", SelectAllText, None),
        KeyBinding::new("escape", ClearSelection, None),
        KeyBinding::new("cmd-q", QuitApp, None),
    ]);

    cx.set_menus(vec![
        Menu {
            name: "mkdn-viewer".into(),
            items: vec![MenuItem::action("Quit mkdn-viewer", QuitApp)],
            disabled: false,
        },
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("Open File or Folder…", OpenFile),
                MenuItem::action("Reload", ReloadFile),
            ],
            disabled: false,
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::action("Copy", CopyText),
                MenuItem::action("Select All", SelectAllText),
            ],
            disabled: false,
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Toggle Sidebar", ToggleSidebar),
                MenuItem::action("Toggle Raw Markdown", ToggleRawView),
                MenuItem::separator(),
                MenuItem::action("Narrow Width (80 chars)", SetWidthNarrow),
                MenuItem::action("Regular Width (100 chars)", SetWidthRegular),
                MenuItem::action("Wide Width (120 chars)", SetWidthWide),
                MenuItem::action("Full Width", SetWidthFull),
                MenuItem::separator(),
                MenuItem::action("Switch Paper / Blackboard Theme", ToggleTheme),
                MenuItem::separator(),
                MenuItem::action("Zoom In", ZoomIn),
                MenuItem::action("Zoom Out", ZoomOut),
                MenuItem::action("Actual Size", ZoomReset),
                MenuItem::action("Zoom to Fit", ZoomToFit),
            ],
            disabled: false,
        },
    ]);
}
