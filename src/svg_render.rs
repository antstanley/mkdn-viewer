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

const MAX_RASTER_DIM: f32 = 4096.0;
const RETINA_SCALE: f32 = 2.0;

#[derive(Clone)]
pub struct RenderedSvg {
    pub image: Arc<RenderImage>,
    /// Logical display width in CSS pixels.
    pub logical_width: f32,
    /// Logical display height in CSS pixels.
    pub logical_height: f32,
}

static FONT_RESOLVER: OnceLock<usvg::FontdbResolver> = OnceLock::new();
static SVG_CACHE: OnceLock<Mutex<HashMap<u64, Arc<RenderedSvg>>>> = OnceLock::new();

fn shared_font_resolver() -> &'static usvg::FontdbResolver {
    FONT_RESOLVER.get_or_init(|| {
        usvg::FontdbResolver::new(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            for font_bytes in ALL_BUNDLED_FONTS {
                db.load_font_data(font_bytes.to_vec());
            }
            db.set_sans_serif_family("Helvetica Neue");
            db.set_serif_family("Georgia");
            db.set_monospace_family("Menlo");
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

    let rendered = Arc::new(render_svg_uncached(bytes, theme, resources_dir)?);

    if let Ok(mut guard) = cache().lock() {
        if guard.len() > 256 {
            guard.clear();
        }
        guard.insert(key, rendered.clone());
    }

    Ok(rendered)
}

/// Loads and renders an `.svg` / `.svgz` file from disk.
pub fn render_svg_file(path: &Path, theme: ThemeMode) -> Result<Arc<RenderedSvg>> {
    let bytes =
        std::fs::read(path).with_context(|| format!("failed to read SVG {}", path.display()))?;
    render_svg_bytes(&bytes, theme, path.parent())
}

fn render_svg_uncached(
    bytes: &[u8],
    theme: ThemeMode,
    resources_dir: Option<&Path>,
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
        font_family: match theme {
            ThemeMode::Light => "Shantell Sans Normal".to_string(),
            ThemeMode::Dark => "Chalkboard SE".to_string(),
        },
        ..Default::default()
    };
    if let Some(dir) = resources_dir {
        options.resources_dir = Some(dir.to_path_buf());
    }

    let resolvers = usvg::Resolvers {
        font: shared_font_resolver(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(effective_bytes, &options, &resolvers)
        .map_err(|err| anyhow!("SVG parse error: {err}"))?;

    let svg_size = tree.size();
    let logical_width = svg_size.width().max(1.0);
    let logical_height = svg_size.height().max(1.0);

    let mut scale = RETINA_SCALE;
    if logical_width * scale > MAX_RASTER_DIM {
        scale = MAX_RASTER_DIM / logical_width;
    }
    if logical_height * scale > MAX_RASTER_DIM {
        scale = scale.min(MAX_RASTER_DIM / logical_height);
    }
    scale = scale.max(0.25);

    let px_w = (logical_width * scale).ceil().max(1.0) as u32;
    let px_h = (logical_height * scale).ceil().max(1.0) as u32;

    let mut pixmap =
        Pixmap::new(px_w, px_h).ok_or_else(|| anyhow!("failed to allocate SVG pixmap"))?;

    let transform = Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut buffer = RgbaImage::from_raw(px_w, px_h, pixmap.take())
        .ok_or_else(|| anyhow!("failed to construct SVG image buffer"))?;

    // GPUI RenderImage expects premultiplied BGRA pixels on Metal
    for pixel in buffer.chunks_exact_mut(4) {
        swap_rgba_pa_to_bgra(pixel);
    }

    let image = RenderImage::new(SmallVec::from_const([Frame::new(buffer)]));

    Ok(RenderedSvg {
        image: Arc::new(image),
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
}
