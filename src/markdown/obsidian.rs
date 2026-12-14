/// Strips Obsidian `%% ... %%` comments (inline and multi-line) while leaving fenced code blocks
/// and inline code spans untouched.
pub fn strip_obsidian_comments(input: &str) -> std::borrow::Cow<'_, str> {
    if !input.contains("%%") {
        return std::borrow::Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    let mut in_fence = false;
    let mut fence_char: u8 = 0;
    let mut fence_len: usize = 0;
    let mut at_line_start = true;
    let mut inline_code_ticks: usize = 0;
    let mut in_comment = false;

    while i < len {
        // Detect fenced code blocks at line start (when not in an Obsidian comment)
        if at_line_start && !in_comment && inline_code_ticks == 0 {
            let mut j = i;
            let mut spaces = 0usize;
            while j < len && bytes[j] == b' ' && spaces < 3 {
                j += 1;
                spaces += 1;
            }
            if j < len && (bytes[j] == b'`' || bytes[j] == b'~') {
                let ch = bytes[j];
                let mut count = 0usize;
                while j + count < len && bytes[j + count] == ch {
                    count += 1;
                }
                if count >= 3 {
                    let mut should_consume_fence_line = false;
                    if !in_fence {
                        in_fence = true;
                        fence_char = ch;
                        fence_len = count;
                        should_consume_fence_line = true;
                    } else if ch == fence_char && count >= fence_len {
                        // Closing fence must only have trailing whitespace until newline
                        let mut k = j + count;
                        while k < len && (bytes[k] == b' ' || bytes[k] == b'\t' || bytes[k] == b'\r')
                        {
                            k += 1;
                        }
                        if k == len || bytes[k] == b'\n' {
                            in_fence = false;
                            should_consume_fence_line = true;
                        }
                    }
                    if should_consume_fence_line {
                        let line_end = input[i..]
                            .find('\n')
                            .map(|rel| i + rel + 1)
                            .unwrap_or(len);
                        out.push_str(&input[i..line_end]);
                        i = line_end;
                        at_line_start = true;
                        continue;
                    }
                }
            }
        }

        if in_fence {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            at_line_start = ch == '\n';
            i += ch.len_utf8();
            continue;
        }

        // Toggle inline code spans (`...`)
        if !in_comment && bytes[i] == b'`' {
            let mut count = 0usize;
            while i + count < len && bytes[i + count] == b'`' {
                count += 1;
            }
            out.push_str(&input[i..i + count]);
            if inline_code_ticks == 0 {
                inline_code_ticks = count;
            } else if inline_code_ticks == count {
                inline_code_ticks = 0;
            }
            at_line_start = false;
            i += count;
            continue;
        }

        // Handle Obsidian comments `%% ... %%` outside code spans
        if inline_code_ticks == 0 && i + 1 < len && bytes[i] == b'%' && bytes[i + 1] == b'%' {
            in_comment = !in_comment;
            i += 2;
            continue;
        }

        let ch = input[i..].chars().next().unwrap();
        if !in_comment {
            out.push(ch);
        } else if ch == '\n' {
            // Preserve block boundaries across multi-line comments
            out.push('\n');
        }
        at_line_start = ch == '\n';
        i += ch.len_utf8();
    }

    std::borrow::Cow::Owned(out)
}

/// Converts common LaTeX math commands into clean Unicode mathematical symbols for native GPUI display.
pub fn prettify_latex_math(raw: &str) -> String {
    let mut s = raw.trim().to_string();

    let replacements: &[(&str, &str)] = &[
        ("\\leftrightarrow", "↔"),
        ("\\Leftrightarrow", "⇔"),
        ("\\rightarrow", "→"),
        ("\\leftarrow", "←"),
        ("\\Rightarrow", "⇒"),
        ("\\Leftarrow", "⇐"),
        ("\\mapsto", "↦"),
        ("\\infty", "∞"),
        ("\\partial", "∂"),
        ("\\nabla", "∇"),
        ("\\forall", "∀"),
        ("\\exists", "∃"),
        ("\\emptyset", "∅"),
        ("\\subseteq", "⊆"),
        ("\\supseteq", "⊇"),
        ("\\subset", "⊂"),
        ("\\supset", "⊃"),
        ("\\notin", "∉"),
        ("\\approx", "≈"),
        ("\\equiv", "≡"),
        ("\\neq", "≠"),
        ("\\leq", "≤"),
        ("\\geq", "≥"),
        ("\\le", "≤"),
        ("\\ge", "≥"),
        ("\\pm", "±"),
        ("\\mp", "∓"),
        ("\\times", "×"),
        ("\\cdot", "·"),
        ("\\div", "÷"),
        ("\\sum", "∑"),
        ("\\prod", "∏"),
        ("\\int", "∫"),
        ("\\sqrt", "√"),
        ("\\alpha", "α"),
        ("\\beta", "β"),
        ("\\gamma", "γ"),
        ("\\delta", "δ"),
        ("\\epsilon", "ε"),
        ("\\varepsilon", "ε"),
        ("\\zeta", "ζ"),
        ("\\eta", "η"),
        ("\\theta", "θ"),
        ("\\lambda", "λ"),
        ("\\mu", "μ"),
        ("\\nu", "ν"),
        ("\\xi", "ξ"),
        ("\\pi", "π"),
        ("\\rho", "ρ"),
        ("\\sigma", "σ"),
        ("\\tau", "τ"),
        ("\\phi", "φ"),
        ("\\varphi", "φ"),
        ("\\chi", "χ"),
        ("\\psi", "ψ"),
        ("\\omega", "ω"),
        ("\\Gamma", "Γ"),
        ("\\Delta", "Δ"),
        ("\\Theta", "Θ"),
        ("\\Lambda", "Λ"),
        ("\\Pi", "Π"),
        ("\\Sigma", "Σ"),
        ("\\Phi", "Φ"),
        ("\\Psi", "Ψ"),
        ("\\Omega", "Ω"),
        ("\\in", "∈"),
        ("\\cup", "∪"),
        ("\\cap", "∩"),
        ("\\to", "→"),
        ("\\dots", "…"),
        ("\\cdots", "⋯"),
        ("\\ldots", "…"),
    ];

    for (cmd, sym) in replacements {
        s = s.replace(cmd, sym);
    }
    s
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalloutKind {
    Note,
    Abstract,
    Info,
    Todo,
    Tip,
    Success,
    Question,
    Warning,
    Failure,
    Danger,
    Bug,
    Example,
    Quote,
    Important,
    Caution,
}

impl CalloutKind {
    pub fn from_marker(marker: &str) -> Option<Self> {
        match marker.trim().to_ascii_lowercase().as_str() {
            "note" => Some(Self::Note),
            "abstract" | "summary" | "tldr" => Some(Self::Abstract),
            "info" => Some(Self::Info),
            "todo" => Some(Self::Todo),
            "tip" | "hint" => Some(Self::Tip),
            "important" => Some(Self::Important),
            "success" | "check" | "done" => Some(Self::Success),
            "question" | "help" | "faq" => Some(Self::Question),
            "warning" | "attention" => Some(Self::Warning),
            "caution" => Some(Self::Caution),
            "failure" | "fail" | "missing" => Some(Self::Failure),
            "danger" | "error" => Some(Self::Danger),
            "bug" => Some(Self::Bug),
            "example" => Some(Self::Example),
            "quote" | "cite" => Some(Self::Quote),
            _ => None,
        }
    }

    pub fn default_title(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Abstract => "Abstract",
            Self::Info => "Info",
            Self::Todo => "Todo",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Success => "Success",
            Self::Question => "Question",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
            Self::Failure => "Failure",
            Self::Danger => "Danger",
            Self::Bug => "Bug",
            Self::Example => "Example",
            Self::Quote => "Quote",
        }
    }

    pub fn icon_glyph(self) -> &'static str {
        match self {
            Self::Note | Self::Info => "✎",
            Self::Abstract => "▤",
            Self::Todo => "☑",
            Self::Tip | Self::Success => "✦",
            Self::Important => "◈",
            Self::Question => "?",
            Self::Warning | Self::Caution => "▲",
            Self::Failure | Self::Danger => "✕",
            Self::Bug => "⌘",
            Self::Example => "▸",
            Self::Quote => "❝",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCalloutHeader {
    pub kind: CalloutKind,
    pub title: String,
    pub foldable: Option<bool>, // Some(true) = default open (+), Some(false) = default folded (-)
}

/// Parses an Obsidian callout header line like `[!tip]+ Custom Title` or `[!warning]-`.
pub fn parse_callout_header(first_line: &str) -> Option<ParsedCalloutHeader> {
    let trimmed = first_line.trim();
    if !trimmed.starts_with("[!") {
        return None;
    }
    let close_idx = trimmed.find(']')?;
    let marker = &trimmed[2..close_idx];
    let kind = CalloutKind::from_marker(marker)?;
    let mut rest = &trimmed[close_idx + 1..];

    let foldable = if let Some(after) = rest.strip_prefix('+') {
        rest = after;
        Some(true)
    } else if let Some(after) = rest.strip_prefix('-') {
        rest = after;
        Some(false)
    } else {
        None
    };

    let custom_title = rest.trim();
    let title = if custom_title.is_empty() {
        kind.default_title().to_string()
    } else {
        custom_title.to_string()
    };

    Some(ParsedCalloutHeader {
        kind,
        title,
        foldable,
    })
}

/// Generates a GitHub/Obsidian-style URL slug from heading text.
pub fn slugify_heading(text: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                slug.push(lc);
            }
            prev_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    slug.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_obsidian_comments_outside_code() {
        let src = "Hello %%secret%% world\n```\n%%keep in fence%%\n```\n`%%keep inline%%`\n%%\nmultiline\n%%\nAfter";
        let out = strip_obsidian_comments(src);
        assert!(out.contains("Hello  world"));
        assert!(out.contains("%%keep in fence%%"));
        assert!(out.contains("`%%keep inline%%`"));
        assert!(!out.contains("secret"));
        assert!(!out.contains("multiline"));
        assert!(out.contains("After"));
    }

    #[test]
    fn parses_obsidian_callout_headers() {
        let h = parse_callout_header("[!tip]- Hidden Tip").unwrap();
        assert_eq!(h.kind, CalloutKind::Tip);
        assert_eq!(h.title, "Hidden Tip");
        assert_eq!(h.foldable, Some(false));

        let h2 = parse_callout_header("[!WARNING]").unwrap();
        assert_eq!(h2.kind, CalloutKind::Warning);
        assert_eq!(h2.title, "Warning");
        assert_eq!(h2.foldable, None);
    }

    #[test]
    fn prettifies_latex_symbols() {
        assert_eq!(
            prettify_latex_math("\\sum_{i=1}^{\\infty} \\alpha_i \\le \\pi"),
            "∑_{i=1}^{∞} α_i ≤ π"
        );
    }
}
