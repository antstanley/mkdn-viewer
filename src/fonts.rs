use gpui::App;
use std::borrow::Cow;

pub const NORDWAND_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/NordwandMono-Regular.ttf");
pub const NORDWAND_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/NordwandMono-Italic.ttf");
pub const NORDWAND_BOLD: &[u8] =
    include_bytes!("../assets/fonts/NordwandMono-Bold.ttf");
pub const NORDWAND_BOLD_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/NordwandMono-BoldItalic.ttf");

pub const ALL_BUNDLED_FONTS: &[&[u8]] = &[
    NORDWAND_REGULAR,
    NORDWAND_ITALIC,
    NORDWAND_BOLD,
    NORDWAND_BOLD_ITALIC,
];

/// Optically scaled `unitsPerEm` for inline Nordwand Mono (`"Nordwand Code"`).
/// Nordwand Mono's natural x-height is 540/1000 (0.540) vs Apple SF Pro's 1040/2048 (0.508).
/// Setting `unitsPerEm = 1075` scales Nordwand Mono to 93.0% (x-height 0.502), matching SF Pro's
/// visual height inline on the same line without baseline jump or oversized inline code spans.
const INLINE_OPTICAL_UPEM: u16 = 1075;

/// Registers bundled SIL OFL Nordwand Mono TTF faces (`"Nordwand Mono"` for code blocks) plus an
/// optically x-height-matched `"Nordwand Code"` variant for inline code spans alongside SF Pro.
pub fn load_bundled_fonts(cx: &App) {
    if let Err(err) = cx.text_system().add_fonts(bundled()) {
        eprintln!("Warning: failed to load bundled Nordwand Mono fonts: {err:#}");
    }
}

/// Font files for `"Nordwand Mono"` and `"Nordwand Code"`.
pub fn bundled() -> Vec<Cow<'static, [u8]>> {
    let mut fonts: Vec<Cow<'static, [u8]>> = ALL_BUNDLED_FONTS
        .iter()
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect();

    for raw in ALL_BUNDLED_FONTS {
        if let Some(scaled) = derive_inline_scaled_ttf(raw, INLINE_OPTICAL_UPEM) {
            fonts.push(Cow::Owned(scaled));
        }
    }
    fonts
}

/// Derives an in-memory TrueType copy of Nordwand Mono renamed to `"Nordwand Code"` (same byte
/// length as `"Nordwand Mono"`) with `head.unitsPerEm` adjusted for exact inline optical balance
/// against Apple SF Pro.
fn derive_inline_scaled_ttf(ttf: &[u8], new_upem: u16) -> Option<Vec<u8>> {
    if ttf.len() < 12 {
        return None;
    }
    let mut data = ttf.to_vec();
    let num_tables = u16::from_be_bytes([data[4], data[5]]) as usize;
    if data.len() < 12 + num_tables * 16 {
        return None;
    }

    let mut head_rec: Option<(usize, usize, usize)> = None;
    let mut name_rec: Option<(usize, usize, usize)> = None;

    for i in 0..num_tables {
        let rec_off = 12 + i * 16;
        let tag = &data[rec_off..rec_off + 4];
        let tbl_off = u32::from_be_bytes(data[rec_off + 8..rec_off + 12].try_into().ok()?) as usize;
        let tbl_len =
            u32::from_be_bytes(data[rec_off + 12..rec_off + 16].try_into().ok()?) as usize;
        if tbl_off + tbl_len > data.len() {
            return None;
        }
        if tag == b"head" {
            head_rec = Some((rec_off, tbl_off, tbl_len));
        } else if tag == b"name" {
            name_rec = Some((rec_off, tbl_off, tbl_len));
        }
    }

    let (head_rec_off, head_off, head_len) = head_rec?;
    let (name_rec_off, name_off, name_len) = name_rec?;
    if head_len < 54 {
        return None;
    }

    // 1. Update `head.unitsPerEm` (offset 18..20 in `head` table)
    data[head_off + 18..head_off + 20].copy_from_slice(&new_upem.to_be_bytes());

    // 2. Rename "Nordwand Mono" -> "Nordwand Code" and "NordwandMono-" -> "NordwandCode-"
    //    in-place inside the `name` table (both ASCII/MacRoman and UTF-16BE encodings).
    let name_slice = &mut data[name_off..name_off + name_len];
    replace_in_place(name_slice, b"Nordwand Mono", b"Nordwand Code");
    replace_in_place(name_slice, b"NordwandMono-", b"NordwandCode-");
    replace_in_place(
        name_slice,
        &utf16_be("Nordwand Mono"),
        &utf16_be("Nordwand Code"),
    );
    replace_in_place(
        name_slice,
        &utf16_be("NordwandMono-"),
        &utf16_be("NordwandCode-"),
    );

    // 3. Recompute `name` table checksum in table directory
    let name_cs = sfnt_checksum(&data[name_off..name_off + name_len]);
    data[name_rec_off + 4..name_rec_off + 8].copy_from_slice(&name_cs.to_be_bytes());

    // 4. Zero `head.checkSumAdjustment` (offset 8..12 in `head`), recompute `head` checksum,
    //    then write the full-font `checkSumAdjustment`.
    data[head_off + 8..head_off + 12].copy_from_slice(&0u32.to_be_bytes());
    let head_cs = sfnt_checksum(&data[head_off..head_off + head_len]);
    data[head_rec_off + 4..head_rec_off + 8].copy_from_slice(&head_cs.to_be_bytes());

    let whole_cs = sfnt_checksum(&data);
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(whole_cs);
    data[head_off + 8..head_off + 12].copy_from_slice(&adjustment.to_be_bytes());

    Some(data)
}

fn utf16_be(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2);
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_be_bytes());
    }
    out
}

fn replace_in_place(buf: &mut [u8], needle: &[u8], replacement: &[u8]) {
    debug_assert_eq!(needle.len(), replacement.len());
    if needle.is_empty() || buf.len() < needle.len() {
        return;
    }
    let mut i = 0;
    while i + needle.len() <= buf.len() {
        if &buf[i..i + needle.len()] == needle {
            buf[i..i + needle.len()].copy_from_slice(replacement);
            i += needle.len();
        } else {
            i += 1;
        }
    }
}

fn sfnt_checksum(table: &[u8]) -> u32 {
    let mut sum = 0u32;
    let mut chunks = table.chunks_exact(4);
    for chunk in &mut chunks {
        sum = sum.wrapping_add(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut tail = [0u8; 4];
        tail[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(tail));
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_valid_inline_scaled_nordwand_ttf() {
        for raw in ALL_BUNDLED_FONTS {
            let scaled = derive_inline_scaled_ttf(raw, INLINE_OPTICAL_UPEM)
                .expect("expected valid derived TTF");
            assert_eq!(scaled.len(), raw.len());
            // Verify whole-font checksum magic 0xB1B0AFBA
            assert_eq!(sfnt_checksum(&scaled), 0xB1B0_AFBA);
            // Verify name table contains "Nordwand Code"
            assert!(
                scaled.windows(13).any(|w| w == b"Nordwand Code"),
                "expected renamed family"
            );
        }
    }
}
