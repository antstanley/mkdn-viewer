//! Compile the viewer's loaders directly, without linking GPUI or starting a window.
#![allow(dead_code)]
#[path = "../../src/file_input.rs"]
mod file_input;
#[path = "../../src/frontmatter.rs"]
mod frontmatter;
#[path = "../../src/markdown/mod.rs"]
mod markdown;
#[path = "../../src/table_data/mod.rs"]
mod table_data;
#[path = "../../src/video_kind.rs"]
mod video_kind;

use std::{
    env,
    hash::{DefaultHasher, Hash},
    hint::black_box,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use walkdir::WalkDir;

pub struct Corpus {
    pub markdown: Vec<PathBuf>,
    pub tables: Vec<PathBuf>,
}

impl Corpus {
    pub fn discover() -> Self {
        let root = env::var_os("MKDN_CORPUS")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("HOME").unwrap()).join("code/inkling-research-graph")
            });
        let (mut md, mut tsv) = (Vec::new(), Vec::new());
        for entry in WalkDir::new(&root).into_iter().filter_entry(|e| {
            !matches!(
                e.file_name().to_str(),
                Some(".git" | ".jj" | "node_modules" | "target")
            )
        }) {
            let entry = entry.unwrap();
            if !entry.file_type().is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let output = if name.ends_with(".md") {
                &mut md
            } else if name.ends_with(".tsv.gz") {
                &mut tsv
            } else {
                continue;
            };
            output.push((entry.metadata().unwrap().len(), entry.into_path()));
        }
        let paths = |mut files: Vec<(u64, PathBuf)>| {
            files.sort_unstable();
            files.into_iter().map(|(_, p)| p).collect()
        };
        assert!(
            !md.is_empty() && !tsv.is_empty(),
            "Set MKDN_CORPUS to a directory containing .md and .tsv.gz files"
        );
        eprintln!("Found {} Markdown and {} TSV.gz files", md.len(), tsv.len());
        Self {
            markdown: paths(md),
            tables: paths(tsv),
        }
    }

    pub fn cases(&self) -> Vec<(&'static str, Vec<&Path>)> {
        vec![
            (
                "markdown_largest",
                vec![self.markdown.last().unwrap().as_path()],
            ),
            ("markdown_sample", sample(&self.markdown, 128)),
            (
                "tsv_gz_largest",
                vec![self.tables.last().unwrap().as_path()],
            ),
            ("tsv_gz_sample", sample(&self.tables, 8)),
        ]
    }
}

// Midpoints of equal-sized buckets, ordered by file size and relative path.
fn sample(files: &[PathBuf], limit: usize) -> Vec<&Path> {
    let n = limit.min(files.len());
    (0..n)
        .map(|i| files[(2 * i + 1) * files.len() / (2 * n)].as_path())
        .collect()
}

pub struct Table(table_data::Data);
impl Table {
    pub fn open(path: &Path) -> Self {
        let owner = Arc::new(());
        Self(
            table_data::Data::open(path, reader(path, &owner))
                .unwrap_or_else(|e| panic!("{}: {e}", path.display())),
        )
    }
    pub fn query(&self) {
        let t = &self.0;
        if t.headers.is_empty() {
            return;
        }
        let order = t.order.sorted(&t.records, Some((0, false)), t.numeric[0]);
        black_box(order.filtered(&t.records, &["a".into()]));
    }
}

pub fn combined() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/combined.tsv.gz")
}

fn reader(path: &Path, owner: &Arc<()>) -> impl Read {
    let reader =
        if path.file_name().is_some_and(|n| n == "combined.tsv.gz") && path == combined() {
            file_input::open_limited(path, 2 * 1024 * 1024 * 1024)
        } else {
            file_input::open(path)
        }
        .unwrap();
    file_input::Cancellable {
        reader,
        owner: Arc::downgrade(owner),
    }
}

pub fn open(path: &Path, digest: Option<&mut DefaultHasher>) {
    if file_input::is_gzip(path) {
        let table = Table::open(path);
        if let Some(h) = digest {
            let t = &table.0;
            t.headers.hash(h);
            t.numeric.hash(h);
            t.records.len().hash(h);
            for record in t.records.iter() {
                let fields = std::iter::successors(Some(0usize), |i| Some(i + 1))
                    .map_while(|i| record.get(i));
                fields.clone().count().hash(h);
                for field in fields {
                    field.hash(h)
                }
            }
        }
        black_box(table);
    } else {
        let owner = Arc::new(());
        let mut raw = String::new();
        reader(path, &owner)
            .read_to_string(&mut raw)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (parsed, headings) = markdown::parse_indexed(&raw);
        if let Some(h) = digest {
            format!("{parsed:?}").hash(h);
            let mut indices: Vec<_> = headings.iter().collect();
            indices.sort_unstable();
            indices.hash(h);
        }
        black_box((raw, parsed, headings));
    }
}
