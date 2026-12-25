---
title: Paper, Pencil & Blackboard Showcase
author: Ant Stanley
date: 2026-12-10
tags:
  - rust
  - gpui
  - markdown
  - obsidian
aliases:
  - Showcase
  - Feature Tour
width: regular
draft: false
---

# Paper, Pencil & Blackboard

Welcome to **mkdn-viewer** — a native macOS ARM64 Markdown, Mermaid, and SVG viewer crafted with **Rust** and **[GPUI](https://gpui.rs/)**.

Press `⌘⇧T` to toggle between **Paper · HB2** (warm rag paper with HB #2 graphite) and **Blackboard · Chalk** (classroom slate with powdery chalk). Press `⌘1`–`⌘4` to switch reading widths (`80ch`, `100ch`, `120ch`, `Full`), and `⌘B` to collapse the file tree.

%%This is an Obsidian comment — completely hidden in the rendered preview!%%

## CommonMark & Obsidian Inline Syntax

Write naturally with **bold graphite**, *italic strokes*, ***bold italic***, ~~strikethrough edits~~, ==warm yellow highlights==, inline `fn render(&mut self)` code spans, and inline tags like #rust/gpui or #macos/arm64.

Jump to linked notes using Obsidian wikilinks like [[linked-note|Linked Architecture Note]] or section anchors like [Mermaid Diagrams](#mermaid-diagrams), and cite details with footnotes[^1].

Inline math works too: $E = mc^2$ and $\sum_{i=1}^{\infty} \frac{1}{2^i} = 1$.

$$
\nabla \times \vec{E} = -\frac{\partial \vec{B}}{\partial t} \quad \Longrightarrow \quad \alpha + \beta \le \pi
$$

---

## Callouts & GitHub Alerts

> [!NOTE]
> Standard GitHub-flavored alert blocks (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`) adapt automatically to Paper and Blackboard palettes.

> [!tip]+ Foldable Obsidian Callout (Click to Collapse)
> Obsidian callouts support custom titles and `+` / `-` fold states. Click the header bar above to fold or unfold this panel!

> [!warning]- Click to Reveal Architecture Details
> All diagrams and SVGs are cached by content hash and theme mode so scrolling stays locked at 120fps on Apple Silicon ProMotion displays.

> "Simplicity is prerequisite for reliability." — Edsger W. Dijkstra

## GFM Tables & Task Lists

| Capability | Engine | Shortcuts | Status |
| :--- | :--- | :---: | ---: |
| Variable Reading Width | Live `ch` measurement | `⌘1` `⌘2` `⌘3` `⌘4` | **Ready** |
| Paper & Blackboard Themes | GPUI + SF Pro & Nordwand Mono | `⌘⇧T` | **Ready** |
| Syntax Highlighting | `syntect` + `two-face` (150+ langs) | One-click Copy | **Ready** |
| Mermaid Diagrams | `merman` (35 diagram families) | Diagram / Source | **Ready** |
| SVG Vector Rendering | `resvg` + `usvg` at 2× Retina | Native & Inline | **Ready** |

### Release Checklist

- [x] Native Rust + GPUI 0.3 Metal windowing
- [x] Collapsible file-tree sidebar showing current folder & children
- [x] Full YAML / TOML / JSON frontmatter properties card
- [x] CommonMark, GFM, Obsidian wikilinks, callouts, and transclusions
- [x] Full Mermaid and SVG vector rendering
- [ ] Enjoy writing in Markdown every day!

## HTML Tables

HTML blocks support what Markdown tables can't, such as cells that span rows and columns:

<table>
  <thead>
    <tr><th rowspan="2">Theme</th><th colspan="2">Surface</th><th rowspan="2">Accent</th></tr>
    <tr><th>Page</th><th>Code</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><b>Paper</b><br>Pencil HB2</td>
      <td align="center"><code>#F6F1E6</code></td>
      <td align="center">Ruled</td>
      <td rowspan="2">Follows <kbd>⌘⇧T</kbd></td>
    </tr>
    <tr>
      <td><b>Blackboard</b><br>Chalk</td>
      <td colspan="2" align="center">Dark green slate</td>
    </tr>
  </tbody>
</table>

## Syntax-Highlighted Code Blocks

```rust
use gpui::{App, Context, Window, div, prelude::*};

pub struct PaperSheet {
    pub title: String,
    pub max_chars: usize,
}

impl Render for PaperSheet {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(format!("{} ({}ch)", self.title, self.max_chars))
    }
}
```

```bash
# Open a folder or specific file right from your terminal
mkdn-viewer ~/notes/architecture.md --width regular --theme light
```

## Mermaid Diagrams

Mermaid diagrams render natively in pure Rust (zero Chromium/Node runtime!) using a custom **Paper & Pencil / Blackboard & Chalk** hand-drawn theme.

```mermaid
flowchart LR
    CLI[CLI / Finder Open] --> Parser[CommonMark + GFM + Obsidian]
    Parser --> Text[GPUI StyledText]
    Parser --> Code[Syntect Highlight]
    Parser --> Mmd[Merman + resvg]
    Text --> Metal((Metal 120fps))
    Code --> Metal
    Mmd --> Metal
```

```mermaid
sequenceDiagram
    participant User
    participant Finder as macOS Launch Services
    participant App as mkdn-viewer (GPUI)
    User->>Finder: Double-click README.md
    Finder->>App: application:openURLs:
    App->>App: Parse Frontmatter, Mermaid & SVG
    App-->>User: Render on Paper / Blackboard
```

```mermaid
stateDiagram-v2
    [*] --> PaperLight : Default Light
    PaperLight --> BlackboardDark : Cmd+Shift+T
    BlackboardDark --> PaperLight : Cmd+Shift+T
```

## SVG Vector Rendering

### Linked SVG File (`![alt](diagram.svg)`)

![Native ARM64 Render Pipeline](diagram.svg)

### Inline `<svg>` Block Inside Markdown

<svg xmlns="http://www.w3.org/2000/svg" width="520" height="110" viewBox="0 0 520 110">
  <rect x="8" y="10" width="504" height="90" rx="14" fill="none" stroke="currentColor" stroke-width="2"/>
  <circle cx="64" cy="55" r="24" fill="#3E6E50" fill-opacity="0.22" stroke="currentColor" stroke-width="2"/>
  <path d="M54 55 L61 62 L75 47" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>
  <text x="110" y="48" font-size="16" font-weight="700" fill="currentColor">Crisp 2× Retina Inline SVG</text>
  <text x="110" y="72" font-size="12.5" fill="currentColor" opacity="0.78">Rendered directly with resvg + usvg — adapts to Light and Dark themes.</text>
</svg>

## Obsidian Note Transclusion

![[linked-note]]

<details>
<summary>HTML Disclosure Block (Click to Expand)</summary>

Even standard GitHub HTML `<details>` elements expand and collapse smoothly inside GPUI!

</details>

[^1]: Footnotes are collected cleanly at the bottom of the document and styled to match the active Paper or Blackboard theme.
