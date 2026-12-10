use clap::{Parser, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ThemeArg {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WidthArg {
    Narrow,
    Regular,
    Wide,
    Full,
}

#[derive(Debug, Parser, Clone)]
#[command(
    name = "mkdn-viewer",
    version,
    about = "A fast, GPU-accelerated macOS Markdown, Mermaid, and SVG viewer built with Rust and GPUI."
)]
pub struct CliArgs {
    /// Markdown file, SVG file, or folder to open (defaults to current directory)
    #[arg(value_name = "PATH")]
    pub path: Option<PathBuf>,

    /// Color theme override (light = Paper & Pencil HB2, dark = Blackboard & Chalk)
    #[arg(short, long, value_enum, default_value_t = ThemeArg::System)]
    pub theme: ThemeArg,

    /// Initial reading width (narrow=80ch, regular=100ch, wide=120ch, full=100%)
    #[arg(short, long, value_enum, default_value_t = WidthArg::Regular)]
    pub width: WidthArg,

    /// Start with the file tree sidebar collapsed
    #[arg(long)]
    pub no_sidebar: bool,

    /// Internal helper used by macos/bundle.sh to compile an SVG directly into a multi-res Apple .icns icon
    #[arg(long, hide = true, num_args = 2, value_names = ["INPUT_SVG", "OUTPUT_ICNS"])]
    pub build_icns: Option<Vec<String>>,
}

impl CliArgs {
    /// Parses CLI arguments cleanly, ignoring macOS Launch Services flags like `-psn_0_12345`.
    pub fn parse_macos_safe() -> Self {
        let filtered: Vec<std::ffi::OsString> = std::env::args_os()
            .enumerate()
            .filter(|(idx, arg)| {
                if *idx == 0 {
                    return true;
                }
                !arg.to_string_lossy().starts_with("-psn_")
            })
            .map(|(_, arg)| arg)
            .collect();
        Self::parse_from(filtered)
    }
}
