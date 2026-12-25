use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Directory,
    Markdown,
    Svg,
    Html,
    Image,
    Video,
    Table,
    Other,
}

#[derive(Debug, Clone)]
pub struct FlatTreeRow {
    pub path: PathBuf,
    pub name: String,
    pub kind: FileKind,
    pub depth: usize,
    pub is_expanded: bool,
}

#[derive(Debug, Clone)]
pub struct FileTree {
    pub root: PathBuf,
    pub expanded: HashSet<PathBuf>,
    pub show_hidden: bool,
    pub rows: Vec<FlatTreeRow>,
}

const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".jj",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    ".DS_Store",
    "__pycache__",
    ".next",
    ".obsidian",
];

pub fn classify_path(path: &Path) -> FileKind {
    if path.is_dir() {
        return FileKind::Directory;
    }
    classify_file(path)
}

fn classify_file(path: &Path) -> FileKind {
    match crate::file_input::extension(path)
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("md" | "markdown" | "mkdn" | "mdown" | "mkd" | "mdx" | "mdtxt" | "mdtext") => {
            FileKind::Markdown
        }
        Some("csv" | "tsv") => FileKind::Table,
        Some("svg" | "svgz") => FileKind::Svg,
        Some("html" | "htm" | "xhtml") => FileKind::Html,
        Some(ext) if crate::native_image::is_image_extension(ext) => FileKind::Image,
        Some(
            "mp4" | "mov" | "m4v" | "qt" | "3gp" | "3g2" | "webm" | "mkv" | "avi" | "ogv" | "mpg"
            | "mpeg" | "m2ts" | "mts" | "flv" | "wmv",
        ) => FileKind::Video,
        _ => FileKind::Other,
    }
}

impl FileTree {
    pub fn new(root: PathBuf, active_file: Option<&Path>) -> Self {
        let mut expanded = HashSet::new();
        expanded.insert(root.clone());

        // Auto-expand ancestor directories of the active file so it's immediately visible
        if let Some(active) = active_file {
            let mut cur = active.parent();
            while let Some(dir) = cur {
                expanded.insert(dir.to_path_buf());
                if dir == root {
                    break;
                }
                cur = dir.parent();
            }
        }

        let mut tree = Self {
            root,
            expanded,
            show_hidden: false,
            rows: Vec::new(),
        };
        tree.refresh();
        tree
    }

    pub fn set_root(&mut self, root: PathBuf, active_file: Option<&Path>) {
        self.root = root.clone();
        self.expanded.clear();
        self.expanded.insert(root.clone());
        if let Some(active) = active_file {
            let mut cur = active.parent();
            while let Some(dir) = cur {
                self.expanded.insert(dir.to_path_buf());
                if dir == root {
                    break;
                }
                cur = dir.parent();
            }
        }
        self.refresh();
    }

    pub fn reveal_file(&mut self, file: &Path) {
        let mut cur = file.parent();
        let mut changed = false;
        while let Some(dir) = cur {
            if self.expanded.insert(dir.to_path_buf()) {
                changed = true;
            }
            if dir == self.root {
                break;
            }
            cur = dir.parent();
        }
        if changed {
            self.refresh();
        }
    }

    pub fn toggle_dir(&mut self, path: &Path) {
        if self.expanded.contains(path) {
            self.expanded.remove(path);
        } else {
            self.expanded.insert(path.to_path_buf());
        }
        self.refresh();
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        self.rows.clear();
        read_dir_children(
            &self.root,
            0,
            &self.expanded,
            self.show_hidden,
            &mut self.rows,
        );
    }

    /// Finds the first markdown file in the root directory (preferring README.md / index.md).
    pub fn find_initial_file(&self) -> Option<PathBuf> {
        // Priority order in root
        for preferred in ["README.md", "readme.md", "index.md", "INDEX.md"] {
            let p = self.root.join(preferred);
            if p.is_file() {
                return Some(p);
            }
        }
        // First markdown file at top level
        for node in self.rows.iter().filter(|row| row.depth == 0) {
            if node.kind == FileKind::Markdown {
                return Some(node.path.clone());
            }
        }
        // First SVG at top level
        for node in self.rows.iter().filter(|row| row.depth == 0) {
            if node.kind == FileKind::Svg {
                return Some(node.path.clone());
            }
        }
        let index = self.root.join("index.html");
        if index.is_file() {
            return Some(index);
        }
        // Recursive search up to depth 3
        find_first_markdown_recursive(&self.root, 0, 3)
    }

    /// Resolves an Obsidian `[[wikilink]]` or `![[embed]]` target against the current file's
    /// directory and the workspace root tree.
    pub fn resolve_wikilink(&self, target: &str, current_file: Option<&Path>) -> Option<PathBuf> {
        let target_clean = target
            .split('#')
            .next()
            .unwrap_or(target)
            .trim()
            .trim_start_matches("./");
        if target_clean.is_empty() {
            return current_file.map(Path::to_path_buf);
        }

        // 1. Direct relative path from current file's directory
        if let Some(base_dir) = current_file.and_then(|f| f.parent()) {
            if let Some(found) = try_resolve_direct(base_dir, target_clean) {
                return Some(found);
            }
        }

        // 2. Direct relative path from workspace root
        if let Some(found) = try_resolve_direct(&self.root, target_clean) {
            return Some(found);
        }

        // 3. Vault-wide fuzzy match by filename or stem (Obsidian behavior)
        let needle_lower = target_clean.to_ascii_lowercase();
        let needle_md = format!("{needle_lower}.md");
        find_in_tree_recursive(&self.root, &needle_lower, &needle_md, 0, 8)
    }
}

fn try_resolve_direct(base: &Path, target: &str) -> Option<PathBuf> {
    let candidate = base.join(target);
    if candidate.is_file() {
        return Some(candidate);
    }
    for ext in [
        "md", "markdown", "mkdn", "mdx", "svg", "png", "jpg", "jpeg", "webp", "mp4", "mov", "m4v",
        "webm",
    ] {
        let with_ext = base.join(format!("{target}.{ext}"));
        if with_ext.is_file() {
            return Some(with_ext);
        }
    }
    None
}

fn find_in_tree_recursive(
    dir: &Path,
    needle_lower: &str,
    needle_md: &str,
    depth: usize,
    max_depth: usize,
) -> Option<PathBuf> {
    if depth > max_depth {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if IGNORED_DIRS.contains(&name.as_str()) {
            continue;
        }
        if path.is_dir() {
            subdirs.push(path);
        } else {
            let lower_name = name.to_ascii_lowercase();
            let lower_stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if lower_name == needle_lower || lower_name == needle_md || lower_stem == needle_lower {
                return Some(path);
            }
        }
    }
    for sub in subdirs {
        if let Some(found) =
            find_in_tree_recursive(&sub, needle_lower, needle_md, depth + 1, max_depth)
        {
            return Some(found);
        }
    }
    None
}

fn find_first_markdown_recursive(dir: &Path, depth: usize, max_depth: usize) -> Option<PathBuf> {
    if depth > max_depth {
        return None;
    }
    let mut entries: Vec<_> = fs::read_dir(dir).ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_ascii_lowercase());
    let mut subdirs = Vec::new();
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || IGNORED_DIRS.contains(&name.as_str()) {
            continue;
        }
        if path.is_dir() {
            subdirs.push(path);
        } else if classify_path(&path) == FileKind::Markdown {
            return Some(path);
        }
    }
    for sub in subdirs {
        if let Some(found) = find_first_markdown_recursive(&sub, depth + 1, max_depth) {
            return Some(found);
        }
    }
    None
}

fn hidden_by_default(name: &str, kind: FileKind) -> bool {
    if name.starts_with('.') {
        return kind != FileKind::Directory;
    }
    IGNORED_DIRS.contains(&name)
}

fn read_dir_children(
    dir: &Path,
    depth: usize,
    expanded: &HashSet<PathBuf>,
    show_hidden: bool,
    rows: &mut Vec<FlatTreeRow>,
) {
    if depth > 12 {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut nodes = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = match entry.file_type() {
            Ok(t) if t.is_file() => classify_file(&path),
            Ok(t) if t.is_dir() => FileKind::Directory,
            _ => classify_path(&path),
        };
        if !show_hidden && hidden_by_default(&name, kind) {
            continue;
        }
        let is_expanded = kind == FileKind::Directory && expanded.contains(&path);
        nodes.push(FlatTreeRow {
            path,
            name,
            kind,
            depth,
            is_expanded,
        });
    }
    nodes.sort_by_cached_key(|row| {
        let rank = match row.kind {
            FileKind::Directory => 0,
            FileKind::Markdown => 1,
            FileKind::Svg => 2,
            FileKind::Video => 3,
            FileKind::Image => 4,
            FileKind::Html | FileKind::Table | FileKind::Other => 5,
        };
        (rank, row.name.to_ascii_lowercase())
    });

    for node in nodes {
        let children = node.is_expanded.then(|| node.path.clone());
        rows.push(node);
        if let Some(path) = children {
            read_dir_children(&path, depth + 1, expanded, show_hidden, rows);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_rows_keep_tree_order_and_root_priority() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("child.md"), "").unwrap();
        let root_file = dir.path().join("top.md");
        fs::write(&root_file, "").unwrap();
        let mut tree = FileTree::new(dir.path().into(), None);
        tree.toggle_dir(&sub);
        assert_eq!(
            tree.rows
                .iter()
                .map(|r| (r.name.as_str(), r.depth))
                .collect::<Vec<_>>(),
            [("sub", 0), ("child.md", 1), ("top.md", 0)]
        );
        assert_eq!(tree.find_initial_file(), Some(root_file));
        tree.toggle_dir(&sub);
        assert_eq!(tree.rows.len(), 2);
    }

    #[test]
    fn sidebar_shows_dot_directories_but_keeps_other_filters() {
        assert!(!hidden_by_default(".config", FileKind::Directory));
        assert!(!hidden_by_default(".git", FileKind::Directory));
        assert!(hidden_by_default(".env", FileKind::Other));
        assert!(hidden_by_default("target", FileKind::Directory));
    }
}
