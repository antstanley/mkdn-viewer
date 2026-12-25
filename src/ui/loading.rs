use super::*;
use std::io::Read;

// Only data crosses the executor boundary. GPUI handles and AVPlayer stay on the UI thread.
enum Loaded {
    Markdown(String, ParsedDocument, HashMap<String, usize>),
    Svg(String, Result<Arc<RenderedSvg>, String>),
    Html(String),
    Table(crate::table_data::Data),
    Image(MediaPath, Option<(f32, f32)>),
    Video(MediaPath),
    Text(blocks::Code),
}

fn read(path: &Path, theme: ThemeMode, owner: std::sync::Weak<()>) -> anyhow::Result<Loaded> {
    let kind = classify_path(path);
    match kind {
        FileKind::Image => {
            let media = MediaPath::open(path, owner)?;
            let size = if crate::native_image::needs_native_decoder(media.path()) {
                let bytes = std::fs::read(media.path())?;
                Some(crate::native_image::dimensions(&bytes)?)
            } else {
                image::image_dimensions(media.path())
                    .ok()
                    .filter(|&(w, h)| w > 0 && h > 0)
                    .map(|(w, h)| (w as f32, h as f32))
            };
            return Ok(Loaded::Image(media, size));
        }
        FileKind::Video => {
            let media = MediaPath::open(path, owner)?;
            if VideoSource::Local(media.path().to_owned()).is_native_avfoundation() {
                let _ = crate::video::probe_video_preview(media.path());
            }
            return Ok(Loaded::Video(media));
        }
        _ => {}
    }
    let mut reader = file_input::Cancellable {
        reader: file_input::open(path)?,
        owner,
    };
    if kind == FileKind::Table {
        return Ok(Loaded::Table(crate::table_data::Data::open(path, reader)?));
    }
    if kind == FileKind::Html {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        crate::html::warm_up();
        return Ok(Loaded::Html(crate::html::decode(bytes)));
    }
    let mut raw = String::new();
    reader.read_to_string(&mut raw)?;
    Ok(match kind {
        FileKind::Markdown => {
            let (parsed, headings) = crate::markdown::parse_indexed(&raw);
            if raw.contains("</") {
                crate::html::warm_up();
            }
            Loaded::Markdown(raw, parsed, headings)
        }
        FileKind::Svg => {
            let result =
                render_svg_bytes(raw.as_bytes(), theme, path.parent()).map_err(|e| e.to_string());
            Loaded::Svg(raw, result)
        }
        _ => Loaded::Text(blocks::Code::prepare(
            raw.into(),
            file_input::extension(path),
            theme,
        )),
    })
}

// A bibliography can be one Markdown block containing tens of thousands of
// links. Leave the AST and block IDs intact and virtualize its top-level items.
fn render_rows(parsed: &ParsedDocument) -> Vec<(usize, usize)> {
    let mut rows = Vec::with_capacity(parsed.blocks.len());
    for (idx, block) in parsed.blocks.iter().enumerate() {
        rows.push((idx, 0));
        if let crate::markdown::Block::List { items, .. } = block {
            rows.extend(
                (blocks::LIST_CHUNK..items.len())
                    .step_by(blocks::LIST_CHUNK)
                    .map(|i| (idx, i)),
            );
        }
    }
    rows
}

impl ViewerView {
    pub(super) fn retire_document(&mut self, cx: &mut Context<Self>) {
        self.images = images::Images::new(cx);
        self.generation += 1;
        self.load = None;
        self.pending_anchor = None;
        self.active_video_scrub = None;
        self.video_players.clear();
        self.active_diagram_drag = None;
        self.copied_block = None;
        self.render_cache.html.release(cx);
        self.render_cache = Default::default();
    }

    pub(super) fn load_file_contents(&mut self, path: &Path, reset: bool, cx: &mut Context<Self>) {
        self.retire_document(cx);
        if reset {
            self.content_scroll.set_offset(point(px(0.), px(0.)));
            self.document = ActiveDocument::Empty;
        }
        let generation = self.generation;
        let path = path.to_owned();
        let mode = self.theme_mode;
        let owner = Arc::new(());
        let token = Arc::downgrade(&owner);
        let work = cx.background_executor().spawn(async move {
            let result = read(&path, mode, token);
            (path, result)
        });
        self.load = Some(cx.spawn(async move |view, cx| {
            let (path, result) = work.await;
            drop(owner);
            let _ = view.update(cx, |v, cx| {
                if v.generation != generation {
                    return;
                }
                v.load = None;
                v.document = match result {
                    Err(e) => ActiveDocument::Error {
                        path,
                        message: format!("Could not open file: {e}"),
                    },
                    Ok(Loaded::Text(code)) => {
                        let raw = code.raw.clone();
                        v.render_cache.insert_source(code);
                        ActiveDocument::PlainText { path, raw }
                    }
                    Ok(Loaded::Image(path, size)) => ActiveDocument::Image { path, size },
                    Ok(Loaded::Video(path)) => ActiveDocument::Video { path },
                    Ok(Loaded::Table(data)) => {
                        let mut t = table::Table::from_data(data);
                        if let ActiveDocument::Table(old) = &v.document {
                            t.restore_view(old);
                        }
                        ActiveDocument::Table(Box::new(t))
                    }
                    Ok(Loaded::Svg(raw, result)) => {
                        let (rendered_light, rendered_dark) = match mode {
                            ThemeMode::Light => (Some(result), None),
                            ThemeMode::Dark => (None, Some(result)),
                        };
                        ActiveDocument::Svg {
                            path,
                            raw,
                            rendered_light,
                            rendered_dark,
                            show_source: false,
                        }
                    }
                    Ok(Loaded::Html(raw)) => ActiveDocument::Html {
                        path,
                        raw,
                        page: Default::default(),
                    },
                    Ok(Loaded::Markdown(raw, parsed, heading_indices)) => {
                        for (idx, block) in parsed.blocks.iter().enumerate() {
                            if let crate::markdown::Block::Video {
                                src,
                                muted,
                                loop_video,
                                autoplay: true,
                                ..
                            } = block
                                && let Some(source) =
                                    resolve_video_source(src, path.parent(), &v.file_tree.root)
                                && source.is_native_avfoundation()
                                && let Ok(player) = InlineVideoPlayer::open_source(
                                    &source,
                                    *muted,
                                    *loop_video,
                                    true,
                                )
                            {
                                v.video_players.insert(format!("vid-b{idx}"), player);
                            }
                        }
                        ActiveDocument::Markdown {
                            path,
                            raw,
                            rows: render_rows(&parsed),
                            parsed,
                            heading_indices,
                        }
                    }
                };
                if let ActiveDocument::Markdown { parsed, rows, .. } = &v.document {
                    let count = rows.len() + usize::from(parsed.frontmatter.is_some()) + 1;
                    let top = v.markdown_list.logical_scroll_top();
                    v.markdown_list.reset(count);
                    if !reset && top.item_ix < count {
                        v.markdown_list.scroll_to(top);
                    }
                }
                v.ensure_svg_rendered_for_theme();
                // An HTML page has to be laid out first.
                if !matches!(v.document, ActiveDocument::Html { .. })
                    && let Some(anchor) = v.pending_anchor.take()
                {
                    v.jump_to_heading(&anchor);
                }
                cx.notify();
            });
        }));
    }

    /// Builds the page of an HTML document the first time it is shown.
    pub(super) fn ensure_html_page(&mut self, pane: gpui::Size<Pixels>, scale: f32, cx: &App) {
        let loader = self.render_cache.html.loader(cx);
        let view = html::standalone_view(pane, scale, self.font_size, self.theme_mode);
        let ActiveDocument::Html { path, raw, page } = &mut self.document else {
            return;
        };
        if page.is_none() && !self.show_raw {
            *page = Some(
                crate::html::Page::new(raw, Some(path), None, true, view, &loader)
                    .map(html::HtmlPage::new),
            );
            if let Some(anchor) = self.pending_anchor.take() {
                self.jump_to_heading(&anchor);
            }
        }
    }

    pub(super) fn jump_to_heading(&self, anchor: &str) {
        if let ActiveDocument::Html {
            page: Some(Ok(page)),
            ..
        } = &self.document
        {
            let top = matches!(anchor, "" | "top").then_some(0.0);
            if let Some(y) = page.anchor_y(anchor).or(top) {
                self.content_scroll.set_offset(point(px(0.0), px(-y)));
            }
            return;
        }
        let slug = crate::markdown::obsidian::slugify_heading(anchor);
        if let ActiveDocument::Markdown {
            heading_indices,
            rows,
            parsed,
            ..
        } = &self.document
            && let Some(&idx) = heading_indices
                .get(&slug)
                .or_else(|| heading_indices.get(anchor))
        {
            let offset = usize::from(parsed.frontmatter.is_some());
            let row = rows.partition_point(|&(block, _)| block + offset < idx);
            self.markdown_list.scroll_to(gpui::ListOffset {
                item_ix: row + offset,
                offset_in_item: px(0.),
            });
        }
    }
}

#[test]
fn bibliography_rows_preserve_block_and_item_indices() {
    let text = format!(
        "{}\n# After",
        "- [Link](file.md)\n".repeat(2 * blocks::LIST_CHUNK + 1)
    );
    let parsed = crate::markdown::parse_markdown(&text);
    assert_eq!(
        render_rows(&parsed),
        [
            (0, 0),
            (0, blocks::LIST_CHUNK),
            (0, 2 * blocks::LIST_CHUNK),
            (1, 0)
        ]
    );
}
