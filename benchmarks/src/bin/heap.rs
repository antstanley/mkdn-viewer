//! Keep allocation accounting out of Criterion timing runs.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    hash::{DefaultHasher, Hasher},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use viewer_benchmarks::{Corpus, Table, combined, open};

struct Meter;
#[global_allocator]
static ALLOCATOR: Meter = Meter;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: delegate every allocation to System with its original layout. The
// counters never allocate. Default realloc uses allocate/copy/free, so provide
// the native implementation to avoid counting an artificial second buffer.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            record(layout.size())
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            record(layout.size())
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, size) };
        if !p.is_null() {
            LIVE.fetch_sub(layout.size(), Relaxed);
            record(size);
        }
        p
    }
}

fn record(bytes: usize) {
    CALLS.fetch_add(1, Relaxed);
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

fn measure(name: &str, f: impl FnOnce()) {
    let initial = LIVE.load(Relaxed);
    PEAK.store(initial, Relaxed);
    CALLS.store(0, Relaxed);
    f();
    let peak = PEAK.load(Relaxed) - initial;
    let calls = CALLS.load(Relaxed);
    println!("{name},{peak},{calls}");
}

fn main() {
    let files = Corpus::discover();
    if std::env::args().any(|arg| arg == "--verify") {
        for (name, paths) in [("markdown", files.markdown), ("tsv_gz", files.tables)] {
            let mut digest = DefaultHasher::new();
            for path in &paths {
                open(path, Some(&mut digest));
            }
            println!("{name},{} files,{:016x}", paths.len(), digest.finish());
        }
        return;
    }
    println!("case,peak_live_bytes,allocations_including_realloc");
    for (name, paths) in files.cases() {
        measure(name, || {
            for path in &paths {
                open(path, None)
            }
        });
    }
    let table = Table::open(files.tables.last().unwrap());
    measure("sort_filter", || table.query());
    if std::env::var_os("MKDN_STRESS").is_some() {
        let path = combined();
        measure("combined", || open(&path, None));
    }
}
