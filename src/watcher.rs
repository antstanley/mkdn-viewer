use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// Lightweight filesystem watcher that coalesces rapid saves into single reload notifications.
pub struct FileWatcher {
    _watcher: RecommendedWatcher,
    rx: Receiver<PathBuf>,
    watched_file: Option<PathBuf>,
    last_emit: Option<Instant>,
}

impl FileWatcher {
    pub fn new(dir: &Path, active_file: Option<&Path>) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let mut watcher = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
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
            },
            Config::default(),
        )
        .ok()?;

        let _ = watcher.watch(dir, RecursiveMode::NonRecursive);
        if let Some(file) = active_file {
            if let Some(parent) = file.parent() {
                if parent != dir {
                    let _ = watcher.watch(parent, RecursiveMode::NonRecursive);
                }
            }
        }

        Some(Self {
            _watcher: watcher,
            rx,
            watched_file: active_file.map(Path::to_path_buf),
            last_emit: None,
        })
    }

    /// Drains pending file events and returns `(active_file_changed, tree_changed)`.
    pub fn poll(&mut self) -> (bool, bool) {
        let mut active_changed = false;
        let mut tree_changed = false;

        while let Ok(path) = self.rx.try_recv() {
            tree_changed = true;
            if let Some(ref active) = self.watched_file {
                if path == *active
                    || path
                        .file_name()
                        .zip(active.file_name())
                        .is_some_and(|(a, b)| a == b)
                {
                    active_changed = true;
                }
            }
        }

        if active_changed || tree_changed {
            let now = Instant::now();
            if let Some(prev) = self.last_emit {
                if now.duration_since(prev) < Duration::from_millis(120) {
                    return (false, false);
                }
            }
            self.last_emit = Some(now);
        }

        (active_changed, tree_changed)
    }
}
