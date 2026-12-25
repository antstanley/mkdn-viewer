//! Decides how a raw HTML block in Markdown is shown: as a native media block, by the HTML
//! engine, or not at all.
use super::{
    Block, extract_html_img, extract_html_video, extract_html_video_iframe, extract_svg_block,
};
use regex::Regex;
use std::sync::OnceLock;

macro_rules! regex {
    ($pattern:literal) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new($pattern).unwrap())
    }};
}

pub(super) fn strip_comments(html: &str) -> String {
    // An unclosed comment hides the rest of the block.
    regex!(r"(?s)<!--.*?(?:-->|\z)").replace_all(html, "").into_owned()
}

/// Converts the source of an HTML block, or returns `None` if it shows nothing, such as the
/// lone `<div align="center">` people wrap around Markdown.
pub(super) fn convert(html: &str) -> Option<Block> {
    let html = html.trim();
    let media = regex!(r"(?i)<(?:video|iframe)\b");
    let table = regex!(r"(?i)<table\b");
    // The HTML engine plays no video, so a video is worth more than the text next to it.
    if media.is_match(html)
        && !table.is_match(html)
        && let Some(block) =
            extract_html_video(html).or_else(|| extract_html_video_iframe(html))
    {
        return Some(block);
    }
    let text = visible_text(html);
    if text.is_empty() {
        if regex!(r"(?i)^<hr\s*/?>$").is_match(html) {
            return Some(Block::ThematicBreak);
        }
        let svgs = regex!(r"(?i)<svg\b").find_iter(html).count();
        let images: Vec<_> = regex!(r"(?i)<img\b[^>]*>").find_iter(html).collect();
        let linked = regex!(r"(?i)<a\b").is_match(html);
        let plain = !linked && !table.is_match(html);
        if plain && svgs == 1 && images.is_empty() && let Some(svg) = extract_svg_block(html) {
            return Some(Block::InlineSvg { svg, caption: None });
        }
        let sized = regex!(r"(?i)\s(?:width|height|align|style)\s*=");
        if plain
            && svgs == 0
            && let [image] = images[..]
            && !sized.is_match(image.as_str())
            && let Some(block) = extract_html_img(html)
        {
            return Some(block);
        }
        let shows = regex!(r"(?i)<(?:img|svg|hr|input|progress|meter|table)\b");
        if !shows.is_match(html) {
            return None;
        }
    } else if svg_text_only(html) && let Some(svg) = extract_svg_block(html) {
        return Some(Block::InlineSvg { svg, caption: None });
    }
    Some(Block::Html {
        source: html.to_string(),
        text,
    })
}

/// True when all visible text is inside one `<svg>`.
fn svg_text_only(html: &str) -> bool {
    let svg = regex!(r"(?is)<svg\b.*</svg\s*>");
    svg.is_match(html)
        && regex!(r"(?i)<svg\b").find_iter(html).count() == 1
        && !regex!(r"(?i)<(?:img|a|table)\b").is_match(&svg.replace(html, ""))
        && visible_text(&svg.replace(html, "")).is_empty()
}

/// An approximation of the text HTML shows, for word counts and as a fallback.
fn visible_text(html: &str) -> String {
    let hidden =
        regex!(r"(?is)<(?:style|script|title|template)\b.*?</(?:style|script|title|template)\s*>");
    let html = hidden.replace_all(html, "");
    // Line breaks in the source are only spaces.
    let html = html.replace(['\n', '\r', '\t'], " ");
    let html = regex!(r"(?i)</t[dh]\s*>").replace_all(&html, "\t");
    let html = regex!(r"(?i)<br\b[^>]*>|</(?:tr|p|div|li|dt|dd|h[1-6]|caption|summary|pre)\s*>")
        .replace_all(&html, "\n");
    let text = regex!(r"</?[a-zA-Z!][^>]*>").replace_all(&html, "");
    let text = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    text.lines()
        .map(|line| {
            line.split('\t')
                .map(|cell| cell.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
                .join("\t")
                .trim()
                .to_string()
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Counts how many tables and lists are left open, to find where one that is interrupted by
/// blank lines ends.
#[derive(Default)]
pub(super) struct OpenContainers(i32);

impl OpenContainers {
    pub fn read(&mut self, html: &str) {
        for tag in regex!(r"(?i)<(/?)(?:table|ul|ol|dl)\b[^>]*>").captures_iter(html) {
            self.0 += if tag[1].is_empty() { 1 } else { -1 };
        }
    }

    pub fn any(&self) -> bool {
        self.0 > 0
    }
}

/// Values of `id` attributes, which links can jump to.
pub(super) fn ids(html: &str) -> impl Iterator<Item = &str> {
    regex!(r#"(?i)<[a-z][^>]*?\sid\s*=\s*["']?([^"'\s>]+)"#)
        .captures_iter(html)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str())
}

#[cfg(test)]
mod tests {
    use super::super::{Block, parse_indexed, parse_markdown};

    fn blocks(source: &str) -> Vec<Block> {
        parse_markdown(source).blocks
    }

    #[test]
    fn tables_reach_the_html_engine_whole() {
        let table = "<table>\n<tr><td><img src=\"a.png\"></td><td>Some words</td></tr>\n</table>";
        let doc = parse_markdown(&format!("Before\n\n{table}\n\nAfter"));
        let [Block::Paragraph(_), Block::Html { source, text }, Block::Paragraph(_)] =
            doc.blocks.as_slice()
        else {
            panic!("{:?}", doc.blocks);
        };
        assert_eq!(source, table);
        assert_eq!(text, "Some words");
        assert_eq!(doc.word_count, 4);
    }

    #[test]
    fn a_table_with_blank_lines_is_one_block() {
        let source = "<table>\n\n<tr>\n\n<td>\n\n**bold** <b>x</b>\n\n</td>\n\n</tr>\n\n</table>\n\n# After";
        let parsed = blocks(source);
        let [Block::Html { source, .. }, Block::Heading { .. }] = parsed.as_slice() else {
            panic!("{parsed:?}");
        };
        assert!(source.contains("<strong>bold</strong>"), "{source}");
        assert!(source.trim_end().ends_with("</table>"));
    }

    #[test]
    fn an_unclosed_table_does_not_swallow_the_document() {
        let parsed = blocks("- <table><tr><td>cell\n\n  text\n\n# After\n\nEnd");
        assert!(matches!(
            parsed.as_slice(),
            [Block::List { .. }, Block::Heading { .. }, Block::Paragraph(_)]
        ));
        let parsed = blocks("<table><tr><td>cell\n\n# After\n\nEnd");
        assert!(matches!(
            parsed.as_slice(),
            [Block::Html { .. }, Block::Heading { .. }, Block::Paragraph(_)]
        ));
    }

    #[test]
    fn invisible_html_is_dropped() {
        for source in [
            "<div align=\"center\">",
            "</div>",
            "<!-- note -->",
            "<!-- a -->\n<div>\n<!-- b --></div>",
            "<style>p { color: red }</style>",
            "<script>\nalert(1)\n</script>",
        ] {
            assert!(blocks(source).is_empty(), "{source}");
        }
    }

    #[test]
    fn lone_media_stays_native() {
        let one = |source: &str| blocks(source).into_iter().next();
        assert!(matches!(
            one("<p align=\"center\"><img src=\"a.png\"></p>"),
            Some(Block::Image { .. })
        ));
        assert!(matches!(
            one("<div><svg><text>Label</text></svg></div>"),
            Some(Block::InlineSvg { .. })
        ));
        assert!(matches!(one("<hr />"), Some(Block::ThematicBreak)));
        for source in [
            "<p><img src=\"a.png\" width=\"40\"></p>",
            "<p><a href=\"x\"><img src=\"a.png\"></a></p>",
            "<p><img src=\"a.png\"><img src=\"b.png\"></p>",
            "<p><img src=\"a.png\"> caption</p>",
        ] {
            assert!(matches!(one(source), Some(Block::Html { .. })), "{source}");
        }
    }

    #[test]
    fn details_keep_html_next_to_the_summary() {
        let parsed = blocks(
            "<details><summary>More</summary>\n<table><tr><td>x</td></tr></table>\n\nText\n\n</details>",
        );
        let [Block::Details { body_blocks, .. }] = parsed.as_slice() else {
            panic!("{parsed:?}");
        };
        assert!(matches!(
            body_blocks.as_slice(),
            [Block::Html { .. }, Block::Paragraph(_)]
        ));
    }

    #[test]
    fn links_can_target_ids_in_html() {
        let (_, targets) = parse_indexed("Text\n\n<div id=\"spot\">Here</div>");
        assert_eq!(targets.get("spot"), Some(&1));
    }
}
