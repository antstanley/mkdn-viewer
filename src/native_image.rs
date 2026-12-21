//! Decodes image formats GPUI cannot (HEIC, AVIF, JPEG XL, JPEG 2000, PSD, camera RAW
//! and more) with macOS ImageIO.
use anyhow::{Result, anyhow};
use gpui::RenderImage;
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFNumber, CFString, CFType};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use objc2_image_io::{
    CGImageSource, kCGImagePropertyOrientation, kCGImagePropertyPixelHeight,
    kCGImagePropertyPixelWidth, kCGImageSourceCreateThumbnailFromImageAlways,
    kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceShouldCacheImmediately,
    kCGImageSourceThumbnailMaxPixelSize,
};
use std::path::Path;
use std::sync::Arc;

/// Longest edge, in pixels, of a decoded image. Larger photos are downsampled so a
/// 100-megapixel RAW file doesn't need gigabytes of texture memory.
const MAX_EDGE: i32 = 8192;

/// Extensions decoded by ImageIO rather than GPUI's built-in decoders.
///
/// TGA is here because it has no file signature, which GPUI needs to detect a format.
pub const NATIVE_EXTENSIONS: &[&str] = &[
    // HEIF family (iPhone photos)
    "heic", "heif", "heics", "hif", "avci",
    // Modern codecs
    "avif", "jxl",
    // JPEG 2000
    "jp2", "j2k", "j2c", "jpf", "jpx",
    // Design and legacy formats
    "psd", "icns", "pict", "pct", "sgi", "tga", "pfm",
    // GPU texture containers
    "astc", "ktx", "ktx2", "pvr",
    // Camera RAW
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "raf", "rw2",
    "rwl", "pef", "srw", "erf", "3fr", "fff", "iiq", "mos", "mrw", "dcr", "raw",
];

/// Extensions GPUI decodes itself (the formats `image` recognises from their signature).
pub const GPUI_EXTENSIONS: &[&str] = &[
    "png", "apng", "jpg", "jpeg", "jpe", "jfif", "mpo", "gif", "webp", "bmp", "dib", "ico",
    "tiff", "tif", "qoi", "dds", "exr", "hdr", "pnm", "pbm", "pgm", "ppm", "pam",
];

fn ext_of(path: &Path) -> Option<String> {
    crate::file_input::extension(path).map(str::to_ascii_lowercase)
}

/// True when `path` must be decoded by ImageIO.
pub fn needs_native_decoder(path: &Path) -> bool {
    ext_of(path).is_some_and(|e| NATIVE_EXTENSIONS.contains(&e.as_str()))
}

/// True for every image extension the viewer can display.
pub fn is_image_extension(ext: &str) -> bool {
    let ext = ext.to_ascii_lowercase();
    NATIVE_EXTENSIONS.contains(&ext.as_str()) || GPUI_EXTENSIONS.contains(&ext.as_str())
}

fn source(bytes: &[u8]) -> Result<objc2_core_foundation::CFRetained<CGImageSource>> {
    let data = CFData::from_bytes(bytes);
    unsafe { CGImageSource::with_data(&data, None) }
        .ok_or_else(|| anyhow!("macOS could not read this image"))
}

/// Displayed size in pixels, after applying the EXIF orientation.
pub fn dimensions(bytes: &[u8]) -> Result<(f32, f32)> {
    let src = source(bytes)?;
    let index = unsafe { src.primary_image_index() };
    let props = unsafe { src.properties_at_index(index, None) }
        .ok_or_else(|| anyhow!("macOS could not read the image header"))?;
    // CFDictionary is toll-free bridged to NSDictionary.
    let dict: &NSDictionary<NSString, NSNumber> =
        unsafe { &*(&*props as *const CFDictionary).cast() };
    let number = |key: &CFString| {
        let key: &NSString = unsafe { &*(key as *const CFString).cast() };
        dict.objectForKey(key).map(|n| n.integerValue())
    };
    let (w, h) = unsafe {
        (
            number(kCGImagePropertyPixelWidth),
            number(kCGImagePropertyPixelHeight),
        )
    };
    let (Some(w), Some(h)) = (w, h) else {
        return Err(anyhow!("image has no pixel size"));
    };
    if w <= 0 || h <= 0 {
        return Err(anyhow!("image is empty"));
    }
    // Orientations 5–8 rotate by 90°, swapping width and height.
    let rotated = unsafe { number(kCGImagePropertyOrientation) }.is_some_and(|o| (5..=8).contains(&o));
    let (w, h) = if rotated { (h, w) } else { (w, h) };
    // Match the downsampling `decode` applies.
    let scale = (MAX_EDGE as f32 / w.max(h) as f32).min(1.0);
    Ok(((w as f32 * scale).round(), (h as f32 * scale).round()))
}

/// Decodes the primary image, upright, as a GPUI image.
pub fn decode(bytes: &[u8]) -> Result<Arc<RenderImage>> {
    let src = source(bytes)?;
    let index = unsafe { src.primary_image_index() };
    let max_edge = CFNumber::new_i32(MAX_EDGE);
    let yes: &CFType = CFBoolean::new(true);
    let keys: [&CFString; 4] = unsafe {
        [
            kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceShouldCacheImmediately,
            kCGImageSourceThumbnailMaxPixelSize,
        ]
    };
    let values: [&CFType; 4] = [yes, yes, yes, &max_edge];
    let options = CFDictionary::from_slices(&keys, &values);
    let image = unsafe { src.thumbnail_at_index(index, Some(options.as_opaque())) }
        .ok_or_else(|| anyhow!("macOS could not decode this image"))?;
    crate::video::cgimage_to_render_image(&image)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_fixture(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn imageio_reads_size_and_pixels() {
        let bytes = png_fixture(7, 3);
        assert_eq!(dimensions(&bytes).unwrap(), (7.0, 3.0));
        let image = decode(&bytes).unwrap();
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (7, 3));
    }

    #[test]
    fn unreadable_bytes_fail_cleanly() {
        assert!(decode(b"not an image").is_err());
        assert!(dimensions(b"not an image").is_err());
    }

    #[test]
    fn routes_formats_to_the_right_decoder() {
        assert!(needs_native_decoder(Path::new("IMG_0001.HEIC")));
        assert!(needs_native_decoder(Path::new("photo.avif.gz")));
        assert!(needs_native_decoder(Path::new("scan.tga")));
        assert!(!needs_native_decoder(Path::new("photo.jpeg")));
        assert!(is_image_extension("JPG"));
        assert!(is_image_extension("dng"));
        assert!(!is_image_extension("ts"));
    }
}
