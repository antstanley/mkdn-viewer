#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    External(String),
    LocalFile(String),
    HeadingAnchor(String),
    WikiLink {
        target: String,
        heading: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineNode {
    Text(String),
    Code(String),
    Math(String),
    Strong(Vec<InlineNode>),
    Emphasis(Vec<InlineNode>),
    Strikethrough(Vec<InlineNode>),
    Highlight(Vec<InlineNode>),
    Superscript(Vec<InlineNode>),
    Subscript(Vec<InlineNode>),
    Link {
        target: LinkTarget,
        children: Vec<InlineNode>,
    },
    Tag(String),
    FootnoteRef(String),
    InlineImage {
        alt: String,
        src: String,
    },
    SoftBreak,
    HardBreak,
}

/// Flattens `InlineNode`s into plain text (useful for heading slugs, alt text, and word counts).
pub fn plain_text(nodes: &[InlineNode]) -> String {
    let mut out = String::new();
    collect_plain(nodes, &mut out);
    out
}

fn collect_plain(nodes: &[InlineNode], out: &mut String) {
    for node in nodes {
        match node {
            InlineNode::Text(s) | InlineNode::Code(s) | InlineNode::Math(s) => out.push_str(s),
            InlineNode::Strong(ch)
            | InlineNode::Emphasis(ch)
            | InlineNode::Strikethrough(ch)
            | InlineNode::Highlight(ch)
            | InlineNode::Superscript(ch)
            | InlineNode::Subscript(ch)
            | InlineNode::Link { children: ch, .. } => collect_plain(ch, out),
            InlineNode::Tag(t) => {
                out.push('#');
                out.push_str(t);
            }
            InlineNode::FootnoteRef(id) => {
                out.push('[');
                out.push_str(id);
                out.push(']');
            }
            InlineNode::InlineImage { alt, .. } => out.push_str(alt),
            InlineNode::SoftBreak => out.push(' '),
            InlineNode::HardBreak => out.push('\n'),
        }
    }
}

/// Post-processes raw text segments to recognize Obsidian inline syntax:
/// `==highlights==`, `![[embeds]]`, `[[wikilinks|aliases]]`, and `#tags`.
pub fn parse_obsidian_text_inlines(text: &str, out: &mut Vec<InlineNode>) {
    if !text.contains(['#', '=', '[']) {
        if !text.is_empty() {
            out.push(InlineNode::Text(text.to_owned()));
        }
        return;
    }
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut buf = String::new();

    let flush = |buf: &mut String, out: &mut Vec<InlineNode>| {
        if !buf.is_empty() {
            out.push(InlineNode::Text(std::mem::take(buf)));
        }
    };

    while i < len {
        // 1. Obsidian highlight `==highlighted==`
        if i + 1 < len && bytes[i] == b'=' && bytes[i + 1] == b'=' {
            if let Some(rel_end) = text[i + 2..].find("==") {
                let inner = &text[i + 2..i + 2 + rel_end];
                if !inner.is_empty() && !inner.starts_with(' ') && !inner.ends_with(' ') {
                    flush(&mut buf, out);
                    let mut inner_nodes = Vec::new();
                    parse_obsidian_text_inlines(inner, &mut inner_nodes);
                    out.push(InlineNode::Highlight(inner_nodes));
                    i = i + 2 + rel_end + 2;
                    continue;
                }
            }
        }

        // 2. Obsidian wikilink `[[Target|Alias]]` or `[[Target#Heading]]`
        //    (when pulldown-cmark didn't already convert it, e.g. with aliases or inside highlights)
        if i + 1 < len && bytes[i] == b'[' && bytes[i + 1] == b'[' {
            if let Some(rel_end) = text[i + 2..].find("]]") {
                let raw = &text[i + 2..i + 2 + rel_end];
                if !raw.is_empty() && !raw.contains('\n') {
                    flush(&mut buf, out);
                    out.push(make_wikilink_node(raw));
                    i = i + 2 + rel_end + 2;
                    continue;
                }
            }
        }

        // 3. Obsidian inline `#tag` (must be at start or preceded by whitespace/open paren, and start with a letter)
        if bytes[i] == b'#' {
            let valid_before = i == 0
                || matches!(
                    text[..i].chars().next_back(),
                    Some(' ' | '\t' | '\n' | '(' | '[' | ',' | ';' | ':')
                );
            if valid_before && i + 1 < len {
                let rest = &text[i + 1..];
                let mut end_rel = 0usize;
                let mut has_alpha = false;
                for ch in rest.chars() {
                    if ch.is_alphanumeric() || matches!(ch, '_' | '-' | '/') {
                        if ch.is_alphabetic() {
                            has_alpha = true;
                        }
                        end_rel += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if end_rel > 0 && has_alpha {
                    let tag = &rest[..end_rel];
                    if !tag.ends_with('/') {
                        flush(&mut buf, out);
                        out.push(InlineNode::Tag(tag.to_string()));
                        i = i + 1 + end_rel;
                        continue;
                    }
                }
            }
        }

        let ch = text[i..].chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }

    flush(&mut buf, out);
}

pub fn make_wikilink_node(raw: &str) -> InlineNode {
    let (target_part, alias) = match raw.split_once('|') {
        Some((t, a)) => (t.trim(), Some(a.trim())),
        None => (raw.trim(), None),
    };
    let (note_target, heading) = match target_part.split_once('#') {
        Some((n, h)) => (n.trim().to_string(), Some(h.trim().to_string())),
        None => (target_part.to_string(), None),
    };
    let display = alias
        .filter(|a| !a.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            if let Some(ref h) = heading {
                if note_target.is_empty() {
                    h.clone()
                } else {
                    format!("{note_target} › {h}")
                }
            } else {
                note_target.clone()
            }
        });

    InlineNode::Link {
        target: LinkTarget::WikiLink {
            target: note_target,
            heading,
        },
        children: vec![InlineNode::Text(display)],
    }
}

pub fn classify_link_target(dest: &str) -> LinkTarget {
    let trimmed = dest.trim();
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("obsidian://")
    {
        LinkTarget::External(trimmed.to_string())
    } else if let Some(anchor) = trimmed.strip_prefix('#') {
        LinkTarget::HeadingAnchor(anchor.to_string())
    } else {
        LinkTarget::LocalFile(trimmed.to_string())
    }
}
