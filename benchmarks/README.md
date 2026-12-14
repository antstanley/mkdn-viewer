# Corpus benchmarks

Run these commands from the repository root. The default corpus is
`$HOME/code/inkling-research-graph`. Set `MKDN_CORPUS` to use another directory
with Markdown and gzipped TSV files. Keep the corpus, toolchain and machine
unchanged during comparisons. Avoid concurrent builds during timing runs.

```sh
cd benchmarks
cargo bench --locked --bench corpus -- --save-baseline before
cargo run --locked --release --bin heap > target/before.csv
cargo run --locked --release --bin heap -- --verify > target/before.hashes

# Repeat after changing the viewer
cargo bench --locked --bench corpus -- --baseline before
cargo run --locked --release --bin heap > target/after.csv
cargo run --locked --release --bin heap -- --verify > target/after.hashes
diff -u target/before.hashes target/after.hashes
```

For the large stress case, run `python3 merge.py` inside `benchmarks` and
`export MKDN_STRESS=1` **before both runs**. Allow several GB of available RAM.
The script validates each gzip stream, concatenates its original members in
path order and inserts missing record separators. It retains all rows, including
any repeated headers. This is a stress fixture, independent of schema. Only
`benchmarks/target/combined.tsv.gz` uses a 2 GiB decoded limit in the benchmark.
The app keeps its 512 MiB default. Regenerate the fixture after corpus changes.

## What is measured

- The standalone package compiles the same source modules used by the viewer
  without starting GPUI. Keep its shared dependencies in sync with the app.
- Criterion measures opening, decoding, parsing, indexing and dropping documents
  with warm filesystem caches. It excludes discovery, rendering and user input.
  Bytes per second uses on-disk size. Each sample opens files sequentially.
  The largest files are selected by disk size. The other two cases take the
  midpoint of each of 128 Markdown or 8 TSV size buckets, breaking ties by path.
- The query case sorts the largest TSV by its first column and filters that
  column for `a`. It excludes file loading.
- The separate single-threaded heap executable measures the additional peak
  live bytes requested from Rust's global allocator and allocation calls
  including reallocations. It excludes allocator overhead, RSS, GPU memory and
  the preloaded table in the query case. A batch peak is the high-water mark
  while opening one file at a time. Instrumentation stays out of timing runs.
- Verification visits every file. It hashes Markdown structures and sorted
  heading mappings, plus TSV headers, numeric classification and every record
  and field. Compare hashes on the same toolchain. Changes to debug formatting
  can also change the hashes. The combined fixture is excluded from verification.

## Apple Silicon measurements

This run used Rust 1.100.1 and Criterion 0.8.2 with 23,818 Markdown files
(54,030,503 bytes) and 358 compressed TSVs (114,662,523 bytes). The baseline
was the viewer after the correctness review, before the parser, storage and
query optimizations. The two release executables ran sequentially. Each
timing is a Criterion point estimate from 20 samples, or 10 for the stress case.
The query was measured again after optimizing repeated values. Heap values
use decimal MB.

| Workload | Before | After | Peak MB before | Peak MB after |
|---|---:|---:|---:|---:|
| Largest Markdown | 36.50 ms | 19.94 ms | 42.60 | 23.44 |
| 128 Markdown files | 6.12 ms | 5.27 ms | 0.262 | 0.179 |
| Largest TSV.gz by compressed size | 13.76 ms | 11.39 ms | 6.57 | 5.03 |
| 8 TSV.gz files | 63.39 ms | 43.00 ms | 8.19 | 5.09 |
| Combined TSV.gz | 4.09 s | 2.45 s | 2,356.75 | 1,368.28 |
| Sort and filter | 759 µs | 390 µs | 1.13 | 0.39 |

The combined stream decoded to 1,150,922,887 bytes. Allocation calls fell
from 19,426,265 to 68,878. Its timing was the most variable. Criterion's
95% confidence intervals were 3.28–5.16 s before and 1.99–3.08 s after.
Both corpus fingerprints matched across runs. UI changes to list and sidebar
rendering are outside these measurements.
