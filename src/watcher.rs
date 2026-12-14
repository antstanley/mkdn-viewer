use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};

/// Lightweight filesystem watcher that coalesces rapid saves into single reload notifications.
pub struct FileWatcher {
    watcher: Box<dyn Watcher>,
    rx: Receiver<PathBuf>,
    watched_file: Option<PathBuf>,
    directories: HashSet<PathBuf>,
    last_check: Instant,
    stamp: Option<(SystemTime, u64, u64)>,
}

impl FileWatcher {
    pub fn new(dir: &Path, active_file: Option<&Path>) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let handler = move |res: notify::Result<Event>| {
            if let Ok(event) = res {
                match event.kind {
                    EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_) => {
                        for path in event.paths {
                            let _ = tx.send(path);
                        }
                    }
                    _ => {}
                }
            }
        };
        let native =
            RecommendedWatcher::new(handler.clone(), Config::default()).and_then(|mut w| {
                w.watch(dir, RecursiveMode::NonRecursive)?;
                Ok(w)
            });
        let watcher: Box<dyn Watcher> = match native {
            Ok(w) => Box::new(w),
            Err(_) => {
                let config =
                    Config::default().with_poll_interval(std::time::Duration::from_secs(1));
                let mut fallback = notify::PollWatcher::new(handler, config).ok()?;
                fallback.watch(dir, RecursiveMode::NonRecursive).ok()?;
                Box::new(fallback)
            }
        };

        let mut result = Self {
            watcher,
            rx,
            watched_file: active_file.map(normalized),
            last_check: Instant::now(),
            stamp: active_file.and_then(stamp),
            directories: HashSet::from([normalized(dir)]),
        };
        result.sync_dirs(dir, &HashSet::new());
        Some(result)
    }

    pub fn sync_dirs(&mut self, root: &Path, expanded: &HashSet<PathBuf>) {
        let mut desired = HashSet::from([normalized(root)]);
        for path in expanded {
            if path.starts_with(root)
                && path
                    .ancestors()
                    .take_while(|p| *p != root)
                    .all(|p| expanded.contains(p))
            {
                desired.insert(normalized(path));
            }
        }
        if let Some(parent) = self.watched_file.as_deref().and_then(Path::parent) {
            desired.insert(parent.to_owned());
        }
        for path in self.directories.difference(&desired) {
            let _ = self.watcher.unwatch(path);
        }
        desired.retain(|path| {
            self.directories.contains(path)
                || self
                    .watcher
                    .watch(path, RecursiveMode::NonRecursive)
                    .is_ok()
        });
        self.directories = desired;
    }

    // The view polls at most once per 145 ms. Coalesce without discarding the last save.
    pub fn poll(&mut self) -> (bool, bool) {
        let mut active_changed = false;
        let mut tree_changed = false;
        while let Ok(path) = self.rx.try_recv() {
            tree_changed = true;
            if self
                .watched_file
                .as_ref()
                .is_some_and(|active| path == *active || normalized(&path) == *active)
            {
                active_changed = true;
            }
        }
        // FSEvents may coalesce or omit changes (notably on mounted filesystems).
        // Check just the active file, never rescan the tree on a timer.
        if let Some(path) = &self.watched_file
            && (active_changed || self.last_check.elapsed() >= Duration::from_secs(1))
        {
            let current = stamp(path);
            active_changed |= self.stamp != current;
            self.stamp = current;
            self.last_check = Instant::now();
        }
        (active_changed, tree_changed || active_changed)
    }
}

fn stamp(path: &Path) -> Option<(SystemTime, u64, u64)> {
    let metadata = path.metadata().ok()?;
    Some((metadata.modified().ok()?, metadata.len(), metadata.ino()))
}

fn normalized(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[test]
fn watches_expanded_directories_and_matches_whole_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = normalized(dir.path());
    let sub = root.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let active = root.join("README.md");
    let mut watcher = FileWatcher::new(&root, Some(&active)).unwrap();
    watcher.sync_dirs(&root, &HashSet::from([sub.clone()]));
    assert!(watcher.directories.contains(&sub));
    let (tx, rx) = mpsc::channel();
    watcher.rx = rx;
    tx.send(sub.join("README.md")).unwrap();
    assert_eq!(watcher.poll(), (false, true));
    tx.send(active.clone()).unwrap();
    assert_eq!(watcher.poll(), (true, true));
    std::fs::write(active, "changed without a notification").unwrap();
    watcher.last_check -= Duration::from_secs(2);
    assert_eq!(watcher.poll(), (true, true));
    assert_eq!(watcher.poll(), (false, false));
    watcher.sync_dirs(&root, &HashSet::new());
    assert!(!watcher.directories.contains(&sub));
}
