//! Line icons for the file tree, chosen by file kind and extension.
//!
//! Each icon is a single-colour 24×24 SVG; GPUI renders it as a mask tinted with the
//! category colour from the active theme.
use gpui::{Hsla, Image};
use std::path::Path;
use std::sync::Arc;

use crate::file_tree::FileKind;
use crate::theme::ThemePalette;

macro_rules! icon {
    ($($body:literal),*) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
            $($body,)*
            "</svg>"
        )
        .as_bytes()
    };
}

/// Page outline with a folded corner, shared by the document-style icons.
macro_rules! page {
    ($extra:literal) => {
        icon!(
            r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>"#,
            $extra
        )
    };
}

const FOLDER: &[u8] =
    icon!(r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>"#);
const FOLDER_OPEN: &[u8] = icon!(
    r#"<path d="M3 16V7a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v1"/><path d="M3.4 18.3 6 11.3A2 2 0 0 1 7.9 10H21l-2.7 7.6a2 2 0 0 1-1.9 1.4H5a2 2 0 0 1-1.6-.7z"/>"#
);
const MARKDOWN: &[u8] = icon!(
    r#"<rect x="2" y="5" width="20" height="14" rx="2.5"/><path d="M6 15V9l2.5 3L11 9v6"/><path d="M16.5 9v6"/><path d="m14.25 12.75 2.25 2.25 2.25-2.25"/>"#
);
const IMAGE: &[u8] = icon!(
    r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><circle cx="8.5" cy="9.5" r="1.5"/><path d="m21 15-4.5-4.5L7 20"/>"#
);
const VECTOR: &[u8] = icon!(
    r#"<path d="M5 19C8 9 16 15 19 5"/><rect x="2.5" y="16.5" width="5" height="5" rx="1"/><rect x="16.5" y="2.5" width="5" height="5" rx="1"/>"#
);
const VIDEO: &[u8] = icon!(
    r#"<rect x="2.5" y="6" width="13.5" height="12" rx="2.5"/><path d="m16 10.5 5.5-3v9l-5.5-3z"/>"#
);
const TABLE: &[u8] = icon!(
    r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 9.5h18M3 14.75h18M9 9.5V20M15 9.5V20"/>"#
);
const AUDIO: &[u8] = icon!(
    r#"<path d="M9 18V6l11-2v12"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="17.5" cy="16" r="2.5"/>"#
);
const TERMINAL: &[u8] = icon!(
    r#"<rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="m7 9.5 3 2.5-3 2.5M12.5 15h4.5"/>"#
);
const CODE: &[u8] = page!(r#"<path d="m10 12.5-2 2 2 2M14 12.5l2 2-2 2"/>"#);
const DATA: &[u8] = page!(
    r#"<path d="M10.5 11.5h-.75a1 1 0 0 0-1 1v1a1 1 0 0 1-1 1 1 1 0 0 1 1 1v1a1 1 0 0 0 1 1h.75M13.5 11.5h.75a1 1 0 0 1 1 1v1a1 1 0 0 0 1 1 1 1 0 0 0-1 1v1a1 1 0 0 1-1 1h-.75"/>"#
);
const TEXT: &[u8] = page!(r#"<path d="M8.5 12.5h7M8.5 16h5"/>"#);
const ARCHIVE: &[u8] = page!(
    r#"<path d="M10 3.5v1.5M12 5.5V7M10 7.5V9M12 9.5V11"/><rect x="9.5" y="13" width="5" height="4.5" rx="1"/>"#
);
const DOCUMENT: &[u8] = page!("");

/// What to draw for a file-tree row.
pub enum RowIcon {
    /// A single-colour line icon and its tint.
    Mono(&'static [u8], Hsla),
    /// A full-colour language icon from vscode-icons.
    Language(Arc<Image>),
}

/// The icon for a file-tree row: a language icon for source files the viewer
/// highlights, otherwise a tinted line icon.
pub fn row_icon(path: &Path, kind: FileKind, expanded: bool, pal: &ThemePalette) -> RowIcon {
    if matches!(kind, FileKind::Other | FileKind::Html)
        && let Some(ext) = crate::file_input::extension(path)
        && let Some(image) = super::language_icons::language_icon(
            ext,
            matches!(pal.mode, crate::theme::ThemeMode::Light),
        )
    {
        return RowIcon::Language(image);
    }
    let (data, tint) = icon_for(path, kind, expanded, pal);
    RowIcon::Mono(data, tint)
}

/// The icon SVG and tint for a file-tree row.
pub fn icon_for(path: &Path, kind: FileKind, expanded: bool, pal: &ThemePalette) -> (&'static [u8], Hsla) {
    match kind {
        FileKind::Directory => (if expanded { FOLDER_OPEN } else { FOLDER }, pal.callout_warning.title),
        FileKind::Markdown => (MARKDOWN, pal.text_link),
        FileKind::Svg => (VECTOR, pal.text_wikilink),
        FileKind::Image => (IMAGE, pal.callout_tip.title),
        FileKind::Video => (VIDEO, pal.callout_danger.title),
        FileKind::Table => (TABLE, pal.callout_note.title),
        FileKind::Html | FileKind::Other => other_icon(path, pal),
    }
}

fn other_icon(path: &Path, pal: &ThemePalette) -> (&'static [u8], Hsla) {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match name.as_str() {
        "dockerfile" | "makefile" | "justfile" | "rakefile" | "gemfile" | "procfile" => {
            return (CODE, pal.callout_quote.title);
        }
        "license" | "licence" | "copying" | "notice" | "authors" => return (TEXT, pal.text_muted),
        n if n.starts_with(".env")
            || n.starts_with(".git")
            || (n.starts_with('.') && n.ends_with("rc")) =>
        {
            return (DATA, pal.text_tag);
        }
        _ => {}
    }
    let ext = crate::file_input::extension(path)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "rs" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "py" | "pyi"
        | "rb" | "go" | "java" | "kt" | "kts" | "swift" | "c" | "h" | "cc" | "cpp" | "cxx"
        | "hpp" | "hh" | "m" | "mm" | "cs" | "fs" | "php" | "lua" | "zig" | "scala" | "hs"
        | "ex" | "exs" | "erl" | "dart" | "vue" | "svelte" | "astro" | "css" | "scss"
        | "sass" | "less" | "html" | "htm" | "sql" | "r" | "jl" | "nim" | "ml" | "clj"
        | "elm" | "gleam" | "proto" | "graphql" | "gql" | "wasm" | "wat" | "typ" | "tex" => {
            (CODE, pal.callout_quote.title)
        }
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" | "nu" => {
            (TERMINAL, pal.text_secondary)
        }
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" | "yaml" | "yml" | "toml" | "xml"
        | "ini" | "cfg" | "conf" | "env" | "lock" | "plist" | "properties" | "editorconfig" => {
            (DATA, pal.text_tag)
        }
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "dmg" | "pkg"
        | "jar" | "whl" => (ARCHIVE, pal.callout_warning.title),
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "oga" | "opus" | "aif" | "aiff"
        | "caf" | "mid" | "midi" => (AUDIO, pal.callout_danger.title),
        "txt" | "text" | "log" | "rst" | "adoc" | "asciidoc" | "org" | "rtf" | "pdf" | "doc"
        | "docx" | "pages" | "tsv" | "srt" | "vtt" => (TEXT, pal.text_muted),
        _ => (DOCUMENT, pal.text_muted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ThemeMode, palette};

    #[test]
    fn icons_are_valid_svg() {
        for data in [
            FOLDER, FOLDER_OPEN, MARKDOWN, IMAGE, VECTOR, VIDEO, TABLE, AUDIO, TERMINAL, CODE,
            DATA, TEXT, ARCHIVE, DOCUMENT,
        ] {
            resvg::usvg::Tree::from_data(
                data,
                &resvg::usvg::Options::default(),
                &resvg::usvg::Resolvers::default(),
            )
                .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(data)));
        }
    }

    #[test]
    fn picks_icons_by_kind_and_extension() {
        let pal = palette(ThemeMode::Light);
        let icon = |p: &str, k| icon_for(Path::new(p), k, false, &pal).0;
        assert_eq!(icon("notes.md", FileKind::Markdown), MARKDOWN);
        assert_eq!(icon("main.rs", FileKind::Other), CODE);
        assert_eq!(icon("Cargo.toml", FileKind::Other), DATA);
        assert_eq!(icon("build.sh", FileKind::Other), TERMINAL);
        assert_eq!(icon("Dockerfile", FileKind::Other), CODE);
        assert_eq!(icon(".gitignore", FileKind::Other), DATA);
        assert_eq!(icon("bundle.zip", FileKind::Other), ARCHIVE);
        assert_eq!(icon("mystery", FileKind::Other), DOCUMENT);
        assert_eq!(icon_for(Path::new("src"), FileKind::Directory, true, &pal).0, FOLDER_OPEN);
    }
}
