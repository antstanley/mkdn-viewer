use gpui::{FontStyle, FontWeight, HighlightStyle, Hsla, Rgba};
use std::ops::Range;
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle as SynFontStyle, Style as SynStyle, Theme};
use syntect::parsing::SyntaxSet;
use two_face::theme::EmbeddedThemeName;

use crate::theme::ThemeMode;

#[derive(Debug, Clone)]
pub struct HighlightedLine {
    pub text: String,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
}

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static LIGHT_THEME: OnceLock<Theme> = OnceLock::new();
static DARK_THEME: OnceLock<Theme> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(two_face::syntax::extra_newlines)
}

fn syntect_theme(mode: ThemeMode) -> &'static Theme {
    match mode {
        ThemeMode::Light => LIGHT_THEME.get_or_init(|| {
            let themes = two_face::theme::extra();
            // Warm solarized/gruvbox-light style palette fits paper & HB2 pencil beautifully
            themes.get(EmbeddedThemeName::GruvboxLight).clone()
        }),
        ThemeMode::Dark => DARK_THEME.get_or_init(|| {
            let themes = two_face::theme::extra();
            // Soft chalky pastel syntax colors on slate blackboard
            themes.get(EmbeddedThemeName::Nord).clone()
        }),
    }
}

/// Normalizes common Markdown code-fence language identifiers to syntect tokens.
fn normalize_lang(lang: &str) -> &str {
    let token = lang
        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
        .next()
        .unwrap_or("")
        .trim();
    match token.to_ascii_lowercase().as_str() {
        "rs" | "rust" => "rs",
        "ts" | "typescript" => "ts",
        "tsx" => "tsx",
        "js" | "javascript" | "mjs" | "cjs" => "js",
        "jsx" => "jsx",
        "py" | "python" | "py3" => "py",
        "sh" | "bash" | "zsh" | "shell" => "sh",
        "yml" | "yaml" => "yaml",
        "toml" => "toml",
        "json" | "jsonc" => "json",
        "md" | "markdown" => "md",
        "html" | "htm" | "svg" | "xml" => "xml",
        "css" => "css",
        "scss" => "scss",
        "sql" => "sql",
        "go" | "golang" => "go",
        "c" | "h" => "c",
        "cpp" | "c++" | "cxx" | "hpp" => "cpp",
        "objc" | "objective-c" | "m" => "m",
        "swift" => "swift",
        "rb" | "ruby" => "rb",
        "java" => "java",
        "kt" | "kotlin" => "kt",
        "zig" => "zig",
        "nix" => "nix",
        "dockerfile" | "docker" => "Dockerfile",
        "diff" | "patch" => "diff",
        "makefile" | "make" => "Makefile",
        "graphql" | "gql" => "graphql",
        "lua" => "lua",
        "php" => "php",
        _ => token,
    }
}

fn syn_style_to_gpui(style: SynStyle, mode: ThemeMode) -> HighlightStyle {
    let mut r = style.foreground.r as f32 / 255.0;
    let mut g = style.foreground.g as f32 / 255.0;
    let mut b = style.foreground.b as f32 / 255.0;

    // Subtly harmonize pure neutral text with HB2 graphite (light) or white chalk (dark)
    match mode {
        ThemeMode::Light => {
            // Pull very dark blacks slightly toward warm HB2 graphite
            if r < 0.25 && g < 0.25 && b < 0.25 {
                r = r.max(0.23);
                g = g.max(0.22);
                b = b.max(0.20);
            }
        }
        ThemeMode::Dark => {
            // Lift overly dim comments slightly so they read clearly like dusty chalk on blackboard
            let luma = 0.299 * r + 0.587 * g + 0.114 * b;
            if luma < 0.42 {
                r = (r + 0.24).min(0.75);
                g = (g + 0.27).min(0.78);
                b = (b + 0.24).min(0.75);
            }
        }
    }

    let color: Hsla = Rgba { r, g, b, a: 1.0 }.into();

    let font_weight = if style.font_style.contains(SynFontStyle::BOLD) {
        Some(FontWeight::BOLD)
    } else {
        None
    };
    let font_style = if style.font_style.contains(SynFontStyle::ITALIC) {
        Some(FontStyle::Italic)
    } else {
        None
    };

    HighlightStyle {
        color: Some(color),
        font_weight,
        font_style,
        ..Default::default()
    }
}

/// Highlights a fenced code block line-by-line into GPUI `StyledText` highlight spans.
pub fn highlight_code(code: &str, lang: Option<&str>, mode: ThemeMode) -> Vec<HighlightedLine> {
    let ss = syntax_set();
    let theme = syntect_theme(mode);
    let syntax = lang
        .map(normalize_lang)
        .filter(|l| !l.is_empty())
        .and_then(|token| {
            ss.find_syntax_by_token(token)
                .or_else(|| ss.find_syntax_by_extension(token))
                .or_else(|| ss.find_syntax_by_name(token))
        })
        .unwrap_or_else(|| ss.find_syntax_plain_text());

    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut lines = Vec::new();

    // Preserve empty trailing lines sensibly without duplicating a final empty newline
    let raw_lines: Vec<&str> = code.split('\n').collect();
    let count = if raw_lines.len() > 1 && raw_lines.last() == Some(&"") {
        raw_lines.len() - 1
    } else {
        raw_lines.len()
    };

    for raw in raw_lines.into_iter().take(count) {
        let clean = raw.trim_end_matches('\r');
        // Feed line with newline for syntect multiline state tracking
        let with_nl = format!("{clean}\n");
        let ranges = highlighter
            .highlight_line(&with_nl, ss)
            .unwrap_or_default();

        let mut text = String::with_capacity(clean.len());
        let mut highlights = Vec::new();

        for (style, segment) in ranges {
            let seg = segment.trim_end_matches('\n');
            if seg.is_empty() {
                continue;
            }
            let start = text.len();
            text.push_str(seg);
            let end = text.len();
            highlights.push((start..end, syn_style_to_gpui(style, mode)));
        }

        // Keep blank lines visible in layout by giving them a single space
        if text.is_empty() {
            text.push(' ');
        }

        lines.push(HighlightedLine { text, highlights });
    }

    if lines.is_empty() {
        lines.push(HighlightedLine {
            text: " ".to_string(),
            highlights: Vec::new(),
        });
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_and_typescript() {
        let rust_code = "fn main() {\n    let x: i32 = 42;\n    println!(\"{x}\");\n}\n";
        let lines = highlight_code(rust_code, Some("rust"), ThemeMode::Light);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].text.contains("fn main()"));
        assert!(!lines[0].highlights.is_empty());

        let dark_lines = highlight_code("const a: string = 'chalk';", Some("ts"), ThemeMode::Dark);
        assert_eq!(dark_lines.len(), 1);
        assert!(!dark_lines[0].highlights.is_empty());
    }
}
