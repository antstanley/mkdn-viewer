use gpui::App;
use std::borrow::Cow;

pub const SHANTELL_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/Shantell_Sans-Normal-Regular.otf");
pub const SHANTELL_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/Shantell_Sans-Normal-Regular_Italic.otf");
pub const SHANTELL_SEMIBOLD: &[u8] =
    include_bytes!("../assets/fonts/Shantell_Sans-Normal-SemiBold.otf");
pub const SHANTELL_BOLD: &[u8] =
    include_bytes!("../assets/fonts/Shantell_Sans-Normal-Bold.otf");
pub const SHANTELL_BOLD_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/Shantell_Sans-Normal-Bold_Italic.otf");

pub const ALL_BUNDLED_FONTS: &[&[u8]] = &[
    SHANTELL_REGULAR,
    SHANTELL_ITALIC,
    SHANTELL_SEMIBOLD,
    SHANTELL_BOLD,
    SHANTELL_BOLD_ITALIC,
];

/// Registers bundled SIL OFL static Shantell Sans faces (Regular, Italic, SemiBold, Bold,
/// Bold Italic) for the Paper & Pencil HB2 aesthetic with GPUI's CoreText text system.
pub fn load_bundled_fonts(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = ALL_BUNDLED_FONTS
        .iter()
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("Warning: failed to load bundled fonts: {err:#}");
    }
}
