use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontmatterFormat {
    Yaml,
    Toml,
    Json,
}

impl FrontmatterFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Json => "JSON",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    String(String),
    Number(String),
    Bool(bool),
    List(Vec<String>),
    Object(Vec<(String, PropertyValue)>),
    Null,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frontmatter {
    pub format: FrontmatterFormat,
    pub raw: String,
    pub properties: Vec<(String, PropertyValue)>,
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    pub date: Option<String>,
    pub author: Option<String>,
    pub parse_error: Option<String>,
}

/// Splits optional frontmatter (YAML `---`, TOML `+++`, or JSON `{...}` / `---json`) from the
/// Markdown document body.
pub fn extract_frontmatter(input: &str) -> (Option<Frontmatter>, &str) {
    let trimmed_bom = input.strip_prefix('\u{feff}').unwrap_or(input);

    // 1. YAML frontmatter (`---` on first line)
    if let Some(after_open) = strip_fence_line(trimmed_bom, "---") {
        if let Some((raw, rest)) = find_closing_fence(after_open, &["---", "..."]) {
            let fm = parse_yaml_frontmatter(raw);
            return (Some(fm), rest);
        }
    }

    // 2. JSON frontmatter fenced with `---json`
    if let Some(after_open) = strip_fence_line(trimmed_bom, "---json") {
        if let Some((raw, rest)) = find_closing_fence(after_open, &["---"]) {
            let fm = parse_json_frontmatter(raw);
            return (Some(fm), rest);
        }
    }

    // 3. TOML frontmatter (`+++` on first line)
    if let Some(after_open) = strip_fence_line(trimmed_bom, "+++") {
        if let Some((raw, rest)) = find_closing_fence(after_open, &["+++"]) {
            let fm = parse_toml_frontmatter(raw);
            return (Some(fm), rest);
        }
    }

    // 4. Bare JSON frontmatter object on line 1 (e.g. Hugo JSON frontmatter)
    if trimmed_bom.starts_with("{\n") || trimmed_bom.starts_with("{\r\n") {
        if let Some((raw, rest)) = extract_bare_json_object(trimmed_bom) {
            let fm = parse_json_frontmatter(raw);
            if fm.parse_error.is_none() {
                return (Some(fm), rest);
            }
        }
    }

    (None, trimmed_bom)
}

fn strip_fence_line<'a>(s: &'a str, marker: &str) -> Option<&'a str> {
    let line_end = s.find('\n')?;
    let first_line = s[..line_end].trim_end_matches('\r').trim();
    if first_line == marker {
        Some(&s[line_end + 1..])
    } else {
        None
    }
}

fn find_closing_fence<'a>(s: &'a str, markers: &[&str]) -> Option<(&'a str, &'a str)> {
    let mut offset = 0usize;
    for line in s.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]).trim();
        if markers.contains(&trimmed) {
            let raw = &s[..offset];
            let rest = &s[offset + line.len()..];
            return Some((raw, rest));
        }
        offset += line.len();
    }
    // Handle closing fence on last line without trailing newline
    let last_trimmed = s[offset..].trim();
    if markers.contains(&last_trimmed) {
        return Some((&s[..offset], ""));
    }
    None
}

fn extract_bare_json_object(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let end = idx + 1;
                    let after = &s[end..];
                    // Must be followed by newline or EOF
                    if after.is_empty() || after.starts_with('\n') || after.starts_with("\r\n") {
                        let rest = after
                            .strip_prefix("\r\n")
                            .or_else(|| after.strip_prefix('\n'))
                            .unwrap_or(after);
                        return Some((&s[..end], rest));
                    }
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_yaml_frontmatter(raw: &str) -> Frontmatter {
    match serde_yaml_ng::from_str::<Value>(raw) {
        Ok(val) => build_frontmatter(FrontmatterFormat::Yaml, raw, val),
        Err(err) => Frontmatter {
            format: FrontmatterFormat::Yaml,
            raw: raw.to_string(),
            properties: Vec::new(),
            title: None,
            tags: Vec::new(),
            aliases: Vec::new(),
            date: None,
            author: None,
            parse_error: Some(err.to_string()),
        },
    }
}

fn parse_toml_frontmatter(raw: &str) -> Frontmatter {
    match toml::from_str::<toml::Value>(raw) {
        Ok(val) => {
            let json_val = serde_json::to_value(&val).unwrap_or(Value::Null);
            build_frontmatter(FrontmatterFormat::Toml, raw, json_val)
        }
        Err(err) => Frontmatter {
            format: FrontmatterFormat::Toml,
            raw: raw.to_string(),
            properties: Vec::new(),
            title: None,
            tags: Vec::new(),
            aliases: Vec::new(),
            date: None,
            author: None,
            parse_error: Some(err.to_string()),
        },
    }
}

fn parse_json_frontmatter(raw: &str) -> Frontmatter {
    match serde_json::from_str::<Value>(raw) {
        Ok(val) => build_frontmatter(FrontmatterFormat::Json, raw, val),
        Err(err) => Frontmatter {
            format: FrontmatterFormat::Json,
            raw: raw.to_string(),
            properties: Vec::new(),
            title: None,
            tags: Vec::new(),
            aliases: Vec::new(),
            date: None,
            author: None,
            parse_error: Some(err.to_string()),
        },
    }
}

fn build_frontmatter(format: FrontmatterFormat, raw: &str, value: Value) -> Frontmatter {
    let mut properties = Vec::new();
    let mut title = None;
    let mut tags = Vec::new();
    let mut aliases = Vec::new();
    let mut date = None;
    let mut author = None;

    if let Value::Object(map) = value {
        for (k, v) in map {
            let lower = k.to_ascii_lowercase();
            let prop = convert_value(&v);
            match lower.as_str() {
                "title" => {
                    if let Some(s) = scalar_to_string(&v) {
                        title = Some(s);
                    }
                }
                "date" | "created" | "updated" if date.is_none() => {
                    if let Some(s) = scalar_to_string(&v) {
                        date = Some(s);
                    }
                }
                "author" => {
                    if let Some(s) = scalar_to_string(&v) {
                        author = Some(s);
                    }
                }
                "tags" | "tag" => {
                    extract_string_list(&v, &mut tags);
                }
                "aliases" | "alias" => {
                    extract_string_list(&v, &mut aliases);
                }
                _ => {}
            }
            properties.push((k, prop));
        }
    }

    // Normalize tags (strip leading # if authored as `#tag`)
    for tag in &mut tags {
        if let Some(stripped) = tag.strip_prefix('#') {
            *tag = stripped.to_string();
        }
    }

    Frontmatter {
        format,
        raw: raw.to_string(),
        properties,
        title,
        tags,
        aliases,
        date,
        author,
        parse_error: None,
    }
}

fn scalar_to_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn extract_string_list(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            for part in s.split(&[',', ' '][..]) {
                let t = part.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(s) = scalar_to_string(item) {
                    if !s.trim().is_empty() {
                        out.push(s.trim().to_string());
                    }
                }
            }
        }
        _ => {}
    }
}

fn convert_value(v: &Value) -> PropertyValue {
    match v {
        Value::Null => PropertyValue::Null,
        Value::Bool(b) => PropertyValue::Bool(*b),
        Value::Number(n) => PropertyValue::Number(n.to_string()),
        Value::String(s) => PropertyValue::String(s.clone()),
        Value::Array(arr) => {
            let items = arr
                .iter()
                .map(|item| match item {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => b.to_string(),
                    Value::Null => "null".to_string(),
                    other => other.to_string(),
                })
                .collect();
            PropertyValue::List(items)
        }
        Value::Object(map) => {
            let entries = map
                .iter()
                .map(|(k, v)| (k.clone(), convert_value(v)))
                .collect();
            PropertyValue::Object(entries)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yaml_frontmatter() {
        let doc = "---\ntitle: Hello Paper\ntags: [rust, gpui, '#markdown']\ndate: 2026-12-10\ndraft: false\n---\n# Heading\nBody";
        let (fm, body) = extract_frontmatter(doc);
        let fm = fm.expect("expected YAML frontmatter");
        assert_eq!(fm.format, FrontmatterFormat::Yaml);
        assert_eq!(fm.title.as_deref(), Some("Hello Paper"));
        assert_eq!(fm.tags, vec!["rust", "gpui", "markdown"]);
        assert_eq!(fm.date.as_deref(), Some("2026-12-10"));
        assert!(fm.parse_error.is_none());
        assert_eq!(body, "# Heading\nBody");
    }

    #[test]
    fn parses_toml_frontmatter() {
        let doc = "+++\ntitle = \"TOML Note\"\ntags = [\"obsidian\", \"gfm\"]\n+++\nContent here";
        let (fm, body) = extract_frontmatter(doc);
        let fm = fm.expect("expected TOML frontmatter");
        assert_eq!(fm.format, FrontmatterFormat::Toml);
        assert_eq!(fm.title.as_deref(), Some("TOML Note"));
        assert_eq!(fm.tags, vec!["obsidian", "gfm"]);
        assert_eq!(body, "Content here");
    }

    #[test]
    fn parses_json_frontmatter() {
        let doc = "{\n  \"title\": \"JSON Note\",\n  \"tags\": [\"svg\"]\n}\n# Hello";
        let (fm, body) = extract_frontmatter(doc);
        let fm = fm.expect("expected JSON frontmatter");
        assert_eq!(fm.format, FrontmatterFormat::Json);
        assert_eq!(fm.title.as_deref(), Some("JSON Note"));
        assert_eq!(body, "# Hello");
    }

    #[test]
    fn leaves_plain_markdown_untouched() {
        let doc = "# Just a heading\n---\nHorizontal rule";
        let (fm, body) = extract_frontmatter(doc);
        assert!(fm.is_none());
        assert_eq!(body, doc);
    }
}
