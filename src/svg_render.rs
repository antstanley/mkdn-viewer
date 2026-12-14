use anyhow::{Context as _, Result, anyhow};
use gpui::{RenderImage, swap_rgba_pa_to_bgra};
use image::{Frame, RgbaImage};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, fontdb};
use smallvec::SmallVec;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use crate::fonts::ALL_BUNDLED_FONTS;
use crate::theme::ThemeMode;

const MAX_PREVIEW_RASTER_DIM: f32 = 2048.0;
const WHOLE_TILE_MAX_PX: f32 = 2560.0;
const MAX_CROP_TILE_PX: f32 = 2560.0;
const TILE_GRID_PX: f32 = 192.0;
const TILE_OVERSCAN_PX: f32 = 192.0;
const MAX_CACHED_TILES: usize = 32;
const RETINA_SCALE: f32 = 2.0;

#[derive(Clone)]
pub struct RenderedSvg {
    /// Default pre-rendered raster image (capped at 2048px; used for non-interactive SVGs/thumbnails).
    preview: OnceLock<Result<Arc<RenderImage>, String>>,
    /// Retained vector scene tree for crisp on-demand zoom/pan rasterization at any magnification.
    pub tree: Arc<usvg::Tree>,
    /// Stable hash of SVG bytes + theme + resources dir for viewport tile cache keys.
    pub content_hash: u64,
    /// Logical display width in CSS pixels.
    pub logical_width: f32,
    /// Logical display height in CSS pixels.
    pub logical_height: f32,
}

#[derive(Clone)]
pub struct ViewportTile {
    pub image: Arc<RenderImage>,
    /// Top-left origin of this tile in scaled-diagram coordinates (logical coords * zoom).
    pub origin_x: f32,
    pub origin_y: f32,
    /// Display width of this tile in CSS pixels.
    pub width: f32,
    /// Display height of this tile in CSS pixels.
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TileCacheKey {
    Whole {
        content_hash: u64,
        zoom_milli: u32,
        dpr_bits: u32,
    },
    Crop {
        content_hash: u64,
        zoom_milli: u32,
        dpr_bits: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
}

struct CachedTileEntry {
    tile: ViewportTile,
    last_used: u64,
}

struct TileCacheState {
    entries: HashMap<TileCacheKey, CachedTileEntry>,
    evicted: Vec<Arc<RenderImage>>,
    clock: u64,
}

impl TileCacheState {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            evicted: Vec::new(),
            clock: 0,
        }
    }

    fn get(&mut self, key: &TileCacheKey) -> Option<ViewportTile> {
        self.clock = self.clock.wrapping_add(1);
        let now = self.clock;
        if let Some(entry) = self.entries.get_mut(key) {
            entry.last_used = now;
            return Some(entry.tile.clone());
        }
        None
    }

    fn insert(&mut self, key: TileCacheKey, tile: ViewportTile) {
        self.clock = self.clock.wrapping_add(1);
        let now = self.clock;
        if let Some(old) = self.entries.insert(
            key,
            CachedTileEntry {
                tile,
                last_used: now,
            },
        ) {
            self.evicted.push(old.tile.image);
        }

        while self.entries.len() > MAX_CACHED_TILES
            || self
                .entries
                .values()
                .map(|e| {
                    let size = e.tile.image.size(0);
                    size.width.0 as u64 * size.height.0 as u64 * 4
                })
                .sum::<u64>()
                > 128 * 1024 * 1024
        {
            let oldest_key = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| *k);
            if let Some(k) = oldest_key {
                if let Some(removed) = self.entries.remove(&k) {
                    self.evicted.push(removed.tile.image);
                }
            } else {
                break;
            }
        }
    }
}

static FONT_RESOLVER: OnceLock<usvg::FontdbResolver> = OnceLock::new();
static SVG_CACHE: OnceLock<Mutex<HashMap<u64, Arc<RenderedSvg>>>> = OnceLock::new();
static TILE_CACHE: OnceLock<Mutex<TileCacheState>> = OnceLock::new();

fn tile_cache() -> &'static Mutex<TileCacheState> {
    TILE_CACHE.get_or_init(|| Mutex::new(TileCacheState::new()))
}

/// Drains evicted viewport tile textures so GPUI can release their GPU atlas entries.
pub fn take_evicted_tile_images() -> Vec<Arc<RenderImage>> {
    tile_cache()
        .lock()
        .map(|mut guard| std::mem::take(&mut guard.evicted))
        .unwrap_or_default()
}

fn rasterize_tree_region(
    tree: &usvg::Tree,
    px_w: u32,
    px_h: u32,
    transform: Transform,
) -> Result<Arc<RenderImage>> {
    let mut pixmap =
        Pixmap::new(px_w, px_h).ok_or_else(|| anyhow!("failed to allocate SVG pixmap"))?;

    resvg::render(tree, transform, &mut pixmap.as_mut());

    let mut buffer = RgbaImage::from_raw(px_w, px_h, pixmap.take())
        .ok_or_else(|| anyhow!("failed to construct SVG image buffer"))?;

    // GPUI RenderImage expects premultiplied BGRA pixels on Metal
    for pixel in buffer.chunks_exact_mut(4) {
        swap_rgba_pa_to_bgra(pixel);
    }

    Ok(Arc::new(RenderImage::new(SmallVec::from_const([
        Frame::new(buffer),
    ]))))
}

impl RenderedSvg {
    pub fn preview(&self) -> Result<Arc<RenderImage>> {
        self.preview
            .get_or_init(|| {
                let scale = RETINA_SCALE
                    .min(MAX_PREVIEW_RASTER_DIM / self.logical_width.max(self.logical_height));
                let dim = |n: f32| (n * scale).ceil().clamp(1., MAX_PREVIEW_RASTER_DIM) as u32;
                rasterize_tree_region(
                    &self.tree,
                    dim(self.logical_width),
                    dim(self.logical_height),
                    Transform::from_scale(scale, scale),
                )
                .map_err(|err| err.to_string())
            })
            .clone()
            .map_err(anyhow::Error::msg)
    }

    /// Rasterizes the visible portion of this SVG at full Retina sharpness for any zoom/pan state.
    ///
    /// - When the entire scaled diagram fits within `WHOLE_TILE_MAX_PX`, rasterizes the whole diagram
    ///   at `zoom * scale_factor` so panning costs zero CPU/re-rasterization.
    /// - For large diagrams or deep zoom levels, rasterizes a grid-aligned overscanned tile around
    ///   the visible viewport directly from the vector `usvg::Tree`, staying crisp up to 400%+ zoom
    ///   with bounded VRAM.
    pub fn render_viewport(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        pan_x: f32,
        pan_y: f32,
        zoom: f32,
        scale_factor: f32,
    ) -> Result<Option<ViewportTile>> {
        let zoom = zoom.clamp(0.05, 8.0);
        // Keep the full visible rectangle even when its physical dimensions exceed
        // the single-texture budget. Only reduce density when the view requires it.
        let visible = viewport_w
            .min(self.logical_width * zoom)
            .max(viewport_h.min(self.logical_height * zoom))
            .max(1.);
        let dpr = scale_factor.clamp(1.0, 3.0).min(MAX_CROP_TILE_PX / visible);
        let scaled_w = (self.logical_width * zoom).max(1.0);
        let scaled_h = (self.logical_height * zoom).max(1.0);
        let zoom_milli = (zoom * 1000.0).round() as u32;
        let dpr_bits = dpr.to_bits();

        let full_px_w = (scaled_w * dpr).ceil();
        let full_px_h = (scaled_h * dpr).ceil();

        if full_px_w <= WHOLE_TILE_MAX_PX && full_px_h <= WHOLE_TILE_MAX_PX {
            let key = TileCacheKey::Whole {
                content_hash: self.content_hash,
                zoom_milli,
                dpr_bits,
            };
            if let Ok(mut guard) = tile_cache().lock() {
                if let Some(hit) = guard.get(&key) {
                    return Ok(Some(hit));
                }
            }

            let px_w = full_px_w.max(1.0) as u32;
            let px_h = full_px_h.max(1.0) as u32;
            let transform = Transform::from_scale(zoom * dpr, zoom * dpr);
            let image = rasterize_tree_region(&self.tree, px_w, px_h, transform)?;
            let tile = ViewportTile {
                image,
                origin_x: 0.0,
                origin_y: 0.0,
                width: px_w as f32 / dpr,
                height: px_h as f32 / dpr,
            };
            if let Ok(mut guard) = tile_cache().lock() {
                guard.insert(key, tile.clone());
            }
            return Ok(Some(tile));
        }

        // Large / deeply-zoomed diagram: compute visible rect in scaled-diagram space
        let vis_left = (-pan_x).clamp(0.0, scaled_w);
        let vis_top = (-pan_y).clamp(0.0, scaled_h);
        let vis_right = (-pan_x + viewport_w).clamp(0.0, scaled_w);
        let vis_bottom = (-pan_y + viewport_h).clamp(0.0, scaled_h);

        if vis_right - vis_left < 1.0 || vis_bottom - vis_top < 1.0 {
            return Ok(None);
        }

        // Snap an overscanned region to a coarse grid so dragging within the cushion reuses the tile
        let mut tile_left =
            (((vis_left - TILE_OVERSCAN_PX).max(0.0)) / TILE_GRID_PX).floor() * TILE_GRID_PX;
        let mut tile_top =
            (((vis_top - TILE_OVERSCAN_PX).max(0.0)) / TILE_GRID_PX).floor() * TILE_GRID_PX;
        let mut tile_right =
            (((vis_right + TILE_OVERSCAN_PX) / TILE_GRID_PX).ceil() * TILE_GRID_PX).min(scaled_w);
        let mut tile_bottom =
            (((vis_bottom + TILE_OVERSCAN_PX) / TILE_GRID_PX).ceil() * TILE_GRID_PX).min(scaled_h);

        let max_tile_logical = MAX_CROP_TILE_PX / dpr;
        if tile_right - tile_left > max_tile_logical {
            let center_x = (vis_left + vis_right) * 0.5;
            tile_left = (center_x - max_tile_logical * 0.5).clamp(0.0, (scaled_w - max_tile_logical).max(0.0));
            tile_right = (tile_left + max_tile_logical).min(scaled_w);
        }
        if tile_bottom - tile_top > max_tile_logical {
            let center_y = (vis_top + vis_bottom) * 0.5;
            tile_top = (center_y - max_tile_logical * 0.5).clamp(0.0, (scaled_h - max_tile_logical).max(0.0));
            tile_bottom = (tile_top + max_tile_logical).min(scaled_h);
        }

        let tile_w = (tile_right - tile_left).max(1.0);
        let tile_h = (tile_bottom - tile_top).max(1.0);
        let key = TileCacheKey::Crop {
            content_hash: self.content_hash,
            zoom_milli,
            dpr_bits,
            x: tile_left.round() as i32,
            y: tile_top.round() as i32,
            w: tile_w.round() as i32,
            h: tile_h.round() as i32,
        };

        if let Ok(mut guard) = tile_cache().lock() {
            if let Some(hit) = guard.get(&key) {
                return Ok(Some(hit));
            }
        }

        let px_w = (tile_w * dpr).ceil().clamp(1.0, MAX_CROP_TILE_PX) as u32;
        let px_h = (tile_h * dpr).ceil().clamp(1.0, MAX_CROP_TILE_PX) as u32;
        let transform = Transform::from_scale(zoom * dpr, zoom * dpr)
            .post_translate(-tile_left * dpr, -tile_top * dpr);
        let image = rasterize_tree_region(&self.tree, px_w, px_h, transform)?;
        let tile = ViewportTile {
            image,
            origin_x: tile_left,
            origin_y: tile_top,
            width: px_w as f32 / dpr,
            height: px_h as f32 / dpr,
        };

        if let Ok(mut guard) = tile_cache().lock() {
            guard.insert(key, tile.clone());
        }
        Ok(Some(tile))
    }
}

fn shared_font_resolver() -> &'static usvg::FontdbResolver {
    FONT_RESOLVER.get_or_init(|| {
        usvg::FontdbResolver::new(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            for font_bytes in ALL_BUNDLED_FONTS {
                db.load_font_data(font_bytes.to_vec());
            }
            db.set_sans_serif_family("System Font");
            db.set_serif_family("System Font");
            db.set_monospace_family("Nordwand Mono");
            db
        })
    })
}

fn cache() -> &'static Mutex<HashMap<u64, Arc<RenderedSvg>>> {
    SVG_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn hash_key(bytes: &[u8], theme: ThemeMode, resources_dir: Option<&Path>) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    theme.hash(&mut hasher);
    if let Some(dir) = resources_dir {
        dir.hash(&mut hasher);
    }
    hasher.finish()
}

/// Renders raw SVG markup (or SVGZ bytes) to a HiDPI GPUI `RenderImage`, caching the result.
pub fn render_svg_bytes(
    bytes: &[u8],
    theme: ThemeMode,
    resources_dir: Option<&Path>,
) -> Result<Arc<RenderedSvg>> {
    let key = hash_key(bytes, theme, resources_dir);
    if let Ok(guard) = cache().lock() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit.clone());
        }
    }

    let rendered = Arc::new(render_svg_uncached(bytes, theme, resources_dir, key)?);

    if let Ok(mut guard) = cache().lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, rendered.clone());
    }

    Ok(rendered)
}

/// Loads and renders an `.svg` / `.svgz` file from disk.
pub fn render_svg_file(path: &Path, theme: ThemeMode) -> Result<Arc<RenderedSvg>> {
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut crate::file_input::open(path)?, &mut bytes)
        .with_context(|| format!("failed to read SVG {}", path.display()))?;
    render_svg_bytes(&bytes, theme, path.parent())
}

fn render_svg_uncached(
    bytes: &[u8],
    theme: ThemeMode,
    resources_dir: Option<&Path>,
    content_hash: u64,
) -> Result<RenderedSvg> {
    // Substitute CSS `currentColor` attribute/style values so monochrome SVGs adapt to light/dark
    // themes without rewriting literal mentions of the word inside visible <text> nodes.
    let adapted_storage: Option<String> = std::str::from_utf8(bytes).ok().and_then(|text| {
        if text.contains("currentColor") {
            let hex = theme.current_color_hex();
            let replaced = text
                .replace("\"currentColor\"", &format!("\"{hex}\""))
                .replace("'currentColor'", &format!("'{hex}'"))
                .replace(":currentColor", &format!(":{hex}"))
                .replace(": currentColor", &format!(": {hex}"));
            Some(replaced)
        } else {
            None
        }
    });
    let effective_bytes = adapted_storage
        .as_deref()
        .map(str::as_bytes)
        .unwrap_or(bytes);

    let mut options = usvg::Options {
        default_size: usvg::Size::from_wh(480.0, 320.0).unwrap(),
        font_family: "System Font".to_string(),
        ..Default::default()
    };
    if let Some(dir) = resources_dir {
        options.resources_dir = Some(dir.to_path_buf());
    }

    let resolvers = usvg::Resolvers {
        font: shared_font_resolver(),
        ..Default::default()
    };
    let tree = Arc::new(
        usvg::Tree::from_data(effective_bytes, &options, &resolvers)
            .map_err(|err| anyhow!("SVG parse error: {err}"))?,
    );

    let svg_size = tree.size();
    let logical_width = svg_size.width().max(1.0);
    let logical_height = svg_size.height().max(1.0);

    Ok(RenderedSvg {
        preview: OnceLock::new(),
        tree,
        content_hash,
        logical_width,
        logical_height,
    })
}

/// Clears cached SVG renders if needed.
#[allow(dead_code)]
pub fn clear_svg_cache() {
    if let Ok(mut guard) = cache().lock() {
        guard.clear();
    }
}

/// Compiles an SVG file directly into a multi-resolution Apple `.icns` icon bundle (16px to 1024px)
/// using PNG-encoded ICNS entries — zero external icon tools required.
pub fn build_macos_icns(input_svg: &Path, output_icns: &Path) -> Result<()> {
    let bytes = std::fs::read(input_svg)
        .with_context(|| format!("failed to read {}", input_svg.display()))?;
    let mut options = usvg::Options::default();
    if let Some(dir) = input_svg.parent() {
        options.resources_dir = Some(dir.to_path_buf());
    }
    let resolvers = usvg::Resolvers {
        font: shared_font_resolver(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(&bytes, &options, &resolvers)
        .map_err(|e| anyhow!("SVG parse error: {e}"))?;
    let sz = tree.size();

    // Standard Apple ICNS PNG icon types covering 1x and Retina 2x sizes
    let entries: &[(&[u8; 4], u32)] = &[
        (b"icp4", 16),
        (b"icp5", 32),
        (b"ic11", 32),
        (b"icp6", 64),
        (b"ic12", 64),
        (b"ic07", 128),
        (b"ic08", 256),
        (b"ic13", 256),
        (b"ic09", 512),
        (b"ic14", 512),
        (b"ic10", 1024),
    ];

    let mut chunks: Vec<(&[u8; 4], Vec<u8>)> = Vec::with_capacity(entries.len());
    for &(tag, size_px) in entries {
        let scale = (size_px as f32 / sz.width()).min(size_px as f32 / sz.height());
        let mut pixmap = Pixmap::new(size_px, size_px)
            .ok_or_else(|| anyhow!("failed to allocate {size_px}px icon pixmap"))?;
        let tx = (size_px as f32 - sz.width() * scale) * 0.5;
        let ty = (size_px as f32 - sz.height() * scale) * 0.5;
        let transform = Transform::from_scale(scale, scale).post_translate(tx, ty);
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        let png = pixmap
            .encode_png()
            .map_err(|e| anyhow!("PNG encode failed for {size_px}px: {e}"))?;
        chunks.push((tag, png));
    }

    let total_len: u32 = 8 + chunks
        .iter()
        .map(|(_, png)| 8 + png.len() as u32)
        .sum::<u32>();
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&total_len.to_be_bytes());
    for (tag, png) in chunks {
        let chunk_len = 8 + png.len() as u32;
        out.extend_from_slice(tag);
        out.extend_from_slice(&chunk_len.to_be_bytes());
        out.extend_from_slice(&png);
    }

    std::fs::write(output_icns, out)
        .with_context(|| format!("failed to write {}", output_icns.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_basic_svg_with_text_and_shapes() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120" viewBox="0 0 240 120">
            <rect x="8" y="8" width="224" height="104" rx="12" fill="none" stroke="currentColor" stroke-width="2"/>
            <text x="120" y="66" text-anchor="middle" font-size="18" fill="currentColor">Hello SVG</text>
        </svg>"#;

        let light = render_svg_bytes(svg, ThemeMode::Light, None).expect("light SVG render");
        assert_eq!(light.logical_width, 240.0);
        assert_eq!(light.logical_height, 120.0);

        let dark = render_svg_bytes(svg, ThemeMode::Dark, None).expect("dark SVG render");
        assert_eq!(dark.logical_width, 240.0);
        assert_eq!(dark.logical_height, 120.0);
    }

    #[test]
    fn retina_tile_covers_view_and_preview_is_lazy_and_bounded() {
        let svg = render_svg_bytes(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="1500" height="400"/>"#,
            ThemeMode::Light,
            None,
        )
        .unwrap();
        let tile = svg
            .render_viewport(1600., 500., 50., 50., 1., 2.)
            .unwrap()
            .unwrap();
        assert!(tile.origin_x <= 0.01 && tile.width >= 1499.99);
        let huge = render_svg_bytes(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="40000" height="40000"/>"#,
            ThemeMode::Dark,
            None,
        )
        .unwrap();
        assert!(huge.preview.get().is_none());
        assert!(huge.preview().unwrap().size(0).width.0 <= 2048);
    }

    #[test]
    fn renders_large_svg_viewport_tiles_at_high_zoom_without_oversized_textures() {
        let huge_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="4800" viewBox="0 0 4000 4800">
            <rect x="40" y="40" width="3920" height="4720" fill="#1B231F" stroke="#F4F7F0" stroke-width="4"/>
            <text x="2000" y="2400" text-anchor="middle" font-size="32" fill="#F4F7F0">Crisp Vector Tile</text>
        </svg>"##;

        let svg = render_svg_bytes(huge_svg, ThemeMode::Dark, None).expect("huge SVG parse");

        // Overview (0.20x): fits in whole-diagram tile mode
        let overview = svg
            .render_viewport(900.0, 540.0, 50.0, 10.0, 0.20, 2.0)
            .expect("overview tile")
            .expect("visible overview");
        assert_eq!(overview.origin_x, 0.0);
        assert_eq!(overview.origin_y, 0.0);
        assert!((overview.width - 800.0).abs() <= 1.0);

        // Deep zoom (2.5x) panned into middle of huge diagram: cropped overscanned tile
        let zoomed = svg
            .render_viewport(900.0, 540.0, -4500.0, -5500.0, 2.5, 2.0)
            .expect("zoomed crop tile")
            .expect("visible zoomed crop");
        assert!(zoomed.origin_x > 4000.0 && zoomed.origin_x <= 4500.0);
        assert!(zoomed.origin_y > 5000.0 && zoomed.origin_y <= 5500.0);
        assert!(zoomed.width <= MAX_CROP_TILE_PX / 2.0 + 1.0);
        assert!(zoomed.height <= MAX_CROP_TILE_PX / 2.0 + 1.0);
        let tile_sz = zoomed.image.size(0);
        assert!(tile_sz.width.0 as f32 <= MAX_CROP_TILE_PX);
        assert!(tile_sz.height.0 as f32 <= MAX_CROP_TILE_PX);
    }
}
