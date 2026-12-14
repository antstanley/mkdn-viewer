"""Build an ignored multi-member gzip stress file without modifying the corpus."""
import gzip
import os
from pathlib import Path
import shutil

root = Path(os.environ.get("MKDN_CORPUS", "~/code/inkling-research-graph")).expanduser()
dest = Path(__file__).parent / "target" / "combined.tsv.gz"
dest.parent.mkdir(parents=True, exist_ok=True)
paths = sorted(p for p in root.rglob("*") if p.name.lower().endswith(".tsv.gz")
               and not {".git", ".jj", "node_modules", "target"}.intersection(p.relative_to(root).parts)
               and p.is_file() and not p.is_symlink())
if not paths:
    raise SystemExit("No .tsv.gz files found")
total = 0
with dest.with_suffix(".tmp").open("wb") as out:
    for path in paths:
        # Validate member CRCs and avoid joining two records at a missing newline.
        last = b""
        with gzip.open(path) as f:
            while chunk := f.read(256 * 1024):
                total += len(chunk)
                last = chunk[-1:]
        with path.open("rb") as f:
            shutil.copyfileobj(f, out)
        if last and last != b"\n":
            out.write(gzip.compress(b"\n", mtime=0))
            total += 1
dest.with_suffix(".tmp").replace(dest)
print(f"{len(paths)} files, {total} decoded bytes in {dest}")
