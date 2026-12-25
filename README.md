# mkdn-viewer

A fast, GPU-accelerated native macOS Markdown, HTML, Mermaid, and SVG viewer built with **Rust** and **[GPUI](https://gpui.rs/)**, optimized for **Apple Silicon (ARM64 / `aarch64-apple-darwin`)**.

## Highlights

- **Bespoke Tactile Themes & Crisp Typography**
  - **Light Mode — Paper · HB2**: Warm archival rag paper (`#F6F2E8`) with HB #2 graphite ink color (`#3B3A36`) and drafting blue-pencil accents.
  - **Dark Mode — Blackboard · Chalk**: Classroom slate blackboard (`#1B221E`) with soft powdery chalk text color (`#E7EAE3`) and pastel chalk accents.
  - **Typography**: Clean macOS **SF Pro** sans-serif across all prose, headings, and UI, paired with bundled **Nordwand Mono** (SIL OFL) for code blocks and inline code, built on a disciplined modular type scale and paragraph/heading vertical rhythm.
- **2-Pane Workspace**
  - **Collapsible Left Sidebar**: Recursive file-tree viewer showing the current folder and its children, directory expand/collapse, dot-prefixed folders visible by default, hidden-file toggle, active-file indicator, and live filesystem watching.
  - **File-type icons**: full-colour language icons from [vscode-icons](https://github.com/vscode-icons/vscode-icons) for every source file the viewer syntax-highlights (Rust, Python, TypeScript, Go, C/C++, Swift, JSON, YAML, TOML, shell scripts and about 120 more), using light-theme variants on Paper. Other files get theme-tinted line icons for folders, Markdown, SVG, images, video, tables, archives, audio and text.
  - **Resizable**: drag the sidebar's right edge to change its width, or double-click the edge to restore the default.
  - **Right Content Pane**: Standalone files use the entire pane width. Markdown uses a centered reading canvas with **variable character widths**:
    - **Narrow** (`80ch`) — `⌘1`
    - **Regular** (`100ch`) — `⌘2`
    - **Wide** (`120ch`) — `⌘3`
    - **Full** (`100%` pane width) — `⌘4`
- **Gzip files**
  - Open a `.gz` file directly. The preceding extension selects the viewer, so `.csv.gz` and `.tsv.gz` open as tables, `.md.gz` opens as Markdown, and `.log.gz` opens as text.
  - The viewer watches the compressed original. Images and videos use temporary files while open. The decompressed size limit is 512 MiB.
- **CSV and TSV tables**
  - The first record supplies column names. Click **↕** to cycle through ascending, descending and original order. Numeric columns sort by value.
  - When columns extend beyond the window, swipe horizontally or drag the bottom scrollbar. Click the scrollbar track to jump to a column.
  - Drag the right edge of a column header to resize it. Double-click the header or its edge to fit the header and all values, including filtered-out rows.
  - Click the funnel to reveal or collapse the filter row. Collapsing keeps filters active. Click a filter field and type or paste a substring. Filters ignore case and combine across columns. Press Return to finish, or click **×** to clear a filter.
  - The crossed-out eye hides a column and clears its filter and sort. **Show hidden** restores all columns.
  - Click a column name, row number or cell. Drag or Shift-click to extend the selection. **⌘A** selects the visible table. **⌘C** copies tab-separated values in display order, including headers for whole columns or the entire table.
- **Complete Markdown Support**
  - **CommonMark**: Headings (`H1`–`H6` with anchor scrolling), paragraphs, emphasis, strong, nested lists, blockquotes, horizontal rules, images, links, HTML blocks.
  - **GFM**: Column-aligned tables, task lists (`- [x]` / `- [ ]`), strikethrough (`~~text~~`), footnotes, autolinks, and GitHub Alerts (`> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`).
  - **Obsidian Markdown**: `[[Wikilinks]]`, `[[Target|Alias]]`, `[[Note#Heading]]`, `![[Embedded Notes & Media]]`, `==Highlights==`, `%%Hidden Comments%%`, foldable callouts (`> [!tip]+` / `> [!warning]-`), `#tags`, and LaTeX math (`$...$` / `$$...$$`).
  - **Frontmatter**: Full **YAML** (`---`), **TOML** (`+++`), and **JSON** frontmatter rendered as a collapsible Obsidian-style **Properties** card with tag pills and typed values.
- **Syntax-Highlighted Code Blocks**
  - Powered by `syntect` + `two-face` (150+ languages) with harmonized Paper/Pencil and Blackboard/Chalk palettes, line numbers, horizontal scrolling, and one-click **Copy**.
- **Native Pure-Rust Mermaid Diagrams (Interactive Zoom & Pan)**
  - Powered by `merman` (35 diagram families: Flowcharts, Sequence, Class, State, ER, Gantt, Pie, GitGraph, Mindmap, Timeline, Quadrant, XYChart, Sankey, C4, Architecture, etc.) with a crisp high-contrast **Paper & Chalkboard** SF Pro theme and a **Diagram / Source** toggle. Zero browser or Node.js runtime required.
  - **Interactive Zoom & Pan**: Click-and-drag to pan in 2D, pinch on the trackpad or hold `⌘+Scroll` to zoom (`10%–400%`) centered on the cursor, double-click to toggle **100% ↔ Fit**, or use the header `− / 100% / +`, **Fit**, and **Expand** controls. Diagrams stay vector-sharp at any magnification via Retina tile rasterization directly from `usvg::Tree`.
- **Text Selection & Copy**
  - Drag across rendered Markdown, HTML, code blocks, tables and source views to select text, even across blocks. Double-click selects a word, triple-click a paragraph, table cell or line, and Shift-click extends the selection. Dragging past the top or bottom edge of a preview scrolls it.
  - `⌘C` copies the selection. Table cells are separated by tabs and rows by new lines, so they paste cleanly into spreadsheets. `⌘A` selects the whole document and `Esc` clears the selection.
  - The toolbar **Copy** button copies the selection, or the whole file when nothing is selected.
- **Images**
  - Built-in decoding: PNG (and APNG), JPEG, GIF, WebP, BMP, ICO, TIFF, QOI, DDS, OpenEXR, Radiance HDR and Netpbm (`.pnm`, `.pbm`, `.pgm`, `.ppm`, `.pam`).
  - Decoded by macOS ImageIO: HEIC/HEIF (iPhone photos), AVIF, JPEG XL, JPEG 2000, Photoshop `.psd`, `.icns`, TGA, PICT, SGI, KTX/ASTC/PVR textures, and camera RAW (`.dng`, `.cr2`, `.cr3`, `.nef`, `.arw`, `.orf`, `.raf`, `.rw2` and more). Photos are shown upright using their EXIF orientation, and images larger than 8192 px on the long edge are downsampled.
  - All of these work as standalone files and in Markdown `![alt](photo.heic)` links and Obsidian `![[photo.heic]]` embeds.
- **HTML and CSS**
  - HTML blocks in Markdown are laid out by the [Blitz](https://github.com/DioxusLabs/blitz) engine: tables with `rowspan` / `colspan`, alignment and nested content, definition lists, figures, badges and inline styles, in Paper or Blackboard colours. Blocks wider than the page scroll sideways.
  - `.html` and `.htm` files open as pages with their own stylesheets, images and fonts, and follow the theme through `prefers-color-scheme`. Switch between **Preview** and highlighted **Raw** source from the toolbar or with `⌘E`, and use `⌘+` / `⌘−` to zoom.
  - Links open files and web pages or jump to an anchor, and `<details>` open and close.
  - HTML and CSS only. Scripts never run and `<iframe>` pages are not loaded.
- **Full SVG Vector Rendering**
  - Powered by `resvg` + `usvg` at 2× Retina HiDPI with `currentColor` light/dark theme adaptation and interactive zoom & pan for standalone `.svg` files. Works for standalone `.svg` files in the sidebar/CLI, Markdown `![alt](diagram.svg)` links, Obsidian `![[diagram.svg]]` embeds, inline `<svg>` HTML blocks, and fenced ```` ```svg ```` blocks.
  - Standalone `.svg` and image files fill the content pane and open fitted to it, never enlarged beyond 100%. Choose a preset zoom (`25%`, `50%`, `100%`, `200%`) or use `−` / `+`, **Fit**, `⌘+` / `⌘−` (step through `10%–400%`), `⌘0` (actual size) and `⌘9` (fit). Scroll or drag to pan. Pinch or `⌘+Scroll` to zoom at the cursor, and double-click to toggle **100% ↔ Fit**.
- **Raw Markdown View Toggle (`⌘E`)**
  - Instantly switch between **Preview** and syntax-highlighted **Raw** Markdown source (with line numbers and one-click **Copy**) from the toolbar or with `⌘E`.
- **Remote HTTPS Assets**
  - Native macOS `NSURLSession` HTTP client integrated into GPUI for async loading of remote `https://` PNG, JPEG, WebP, GIF, and SVG images (including badges and `<img src="https://...">`), plus direct `AVPlayer` HTTPS video streaming for `<video src="https://...">` and remote poster thumbnails.
- **Native Hardware-Accelerated Inline Video (Apple Silicon)**
  - Zero-copy **AVFoundation + VideoToolbox** playback straight into GPUI's Metal NV12 surface (`gpui::surface`) with **zero external FFmpeg/WebView dependencies**.
  - Works for HTML `<video>` / `<source>` tags, Markdown `![caption](clip.mp4)` links, Obsidian `![[demo.mov]]` embeds, and standalone `.mp4` / `.mov` / `.m4v` / `.qt` / `.3gp` / `.3g2` files in the sidebar.
  - Features auto-generated first-frame thumbnails, play/pause, click-and-drag frame-accurate scrub bar, live timestamps, mute, loop, and clean fallback media cards (with an **Open in Player** button) for WebM, MKV, AVI, OGV, MPEG, M2TS, FLV and WMV, which AVFoundation can't play inline and YouTube/Vimeo/Loom `<iframe>` embeds.
- **macOS Native & CLI Ready**
  - Launch directly from the terminal (`mkdn-viewer README.md`, `mkdn-viewer ./docs`), drag-and-drop files onto the window, or bundle as `MkdnViewer.app` and associate as macOS's default Markdown viewer for Finder double-clicks and "Open With".

## CLI Usage

```bash
# Open a specific Markdown, HTML or SVG file (sidebar loads its parent folder)
mkdn-viewer path/to/README.md

# Open a folder (auto-selects README.md or first Markdown file)
mkdn-viewer ./examples

# Customize initial theme, reading width, and sidebar state
mkdn-viewer examples/showcase.md --theme light --width narrow
mkdn-viewer examples/showcase.md --theme dark --width wide --no-sidebar
```

## Building & Installing as Default macOS Viewer

Build and install the Apple Silicon ARM64 `.app` bundle (with `Info.plist`, generated `AppIcon.icns`, Launch Services registration, and CLI symlink):

```bash
./macos/bundle.sh --install
```

Set **MkdnViewer** as the default macOS viewer for `.md`, `.markdown`, `.mkdn`, `.mdown`, and `.mdx` files:

```bash
./macos/set-default.sh
# Or also associate .svg files:
./macos/set-default.sh --include-svg
```

You can also associate it via Finder: right-click any `.md` file → **Get Info** → **Open with** → select **MkdnViewer** → **Change All…**.

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `⌘B` or `⌘\` | Toggle file tree sidebar |
| `⌘E` | Toggle Preview ↔ Raw Markdown or HTML (or SVG Vector ↔ XML) |
| `⌘1` / `⌘2` / `⌘3` / `⌘4` | Switch width: Narrow (`80ch`) / Regular (`100ch`) / Wide (`120ch`) / Full |
| `⌘⇧T` | Toggle Paper · HB2 (Light) ↔ Blackboard · Chalk (Dark) |
| `⌘O` | Open file or folder |
| `⌘R` | Reload current file and folder tree |
| `⌘C` | Copy the selected text (or selected CSV/TSV cells) |
| `⌘A` | Select the whole document (or visible table) |
| `Esc` | Clear the selection |
| `⌘+` / `⌘-` / `⌘0` | Zoom text in / out / reset. In the SVG and image viewer: zoom in / out / actual size |
| `⌘9` | Zoom the SVG or image to fit |
| `⌘Q` | Quit |

## Development

```bash
# Run the showcase directly
cargo run -- examples/showcase.md

# Run unit tests (frontmatter, Markdown/Obsidian, Mermaid, SVG, syntax highlighting)
cargo test
```

See [Corpus benchmarks](benchmarks/README.md) for Criterion timings, peak heap measurements and full-corpus verification.

## License

MIT License. Bundled **Nordwand Mono** font is licensed under the SIL Open Font License 1.1 (`assets/fonts/NordwandMono-OFL.txt`). File-type icons in `assets/file-icons/vscode-icons/` are from vscode-icons and licensed under CC BY-SA 4.0 (`assets/file-icons/LICENSE.md`).
