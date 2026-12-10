use gpui::{Hsla, Rgba, rgb, rgba};

use crate::cli::{ThemeArg, WidthArg};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// Paper background with HB2 graphite pencil aesthetic.
    Light,
    /// Slate blackboard background with powdery chalk aesthetic.
    Dark,
}

impl ThemeMode {
    pub fn from_cli(arg: ThemeArg, system_is_dark: bool) -> Self {
        match arg {
            ThemeArg::Light => Self::Light,
            ThemeArg::Dark => Self::Dark,
            ThemeArg::System => {
                if system_is_dark {
                    Self::Dark
                } else {
                    Self::Light
                }
            }
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Paper · HB2",
            Self::Dark => "Blackboard · Chalk",
        }
    }

    pub fn current_color_hex(self) -> &'static str {
        match self {
            Self::Light => "#3A3935",
            Self::Dark => "#E8EBE4",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontStyleMode {
    /// Signature handcrafted look: Pencil HB2 (Shantell Sans) in Light, Chalk (Chalkboard SE) in Dark.
    Handcrafted,
    /// Classic editorial reading typeface (Iowan Old Style / Charter) while keeping Paper & Blackboard palette.
    Editorial,
}

impl FontStyleMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Handcrafted => Self::Editorial,
            Self::Editorial => Self::Handcrafted,
        }
    }

    pub fn label(self, theme: ThemeMode) -> &'static str {
        match (self, theme) {
            (Self::Handcrafted, ThemeMode::Light) => "Pencil HB2",
            (Self::Handcrafted, ThemeMode::Dark) => "Chalk",
            (Self::Editorial, _) => "Editorial",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentWidth {
    Narrow,  // 80 chars
    Regular, // 100 chars
    Wide,    // 120 chars
    Full,    // full pane width
}

impl ContentWidth {
    pub const ALL: [Self; 4] = [Self::Narrow, Self::Regular, Self::Wide, Self::Full];

    pub fn from_cli(arg: WidthArg) -> Self {
        match arg {
            WidthArg::Narrow => Self::Narrow,
            WidthArg::Regular => Self::Regular,
            WidthArg::Wide => Self::Wide,
            WidthArg::Full => Self::Full,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Narrow => "80",
            Self::Regular => "100",
            Self::Wide => "120",
            Self::Full => "Full",
        }
    }

    #[allow(dead_code)]
    pub fn long_label(self) -> &'static str {
        match self {
            Self::Narrow => "Narrow (80 ch)",
            Self::Regular => "Regular (100 ch)",
            Self::Wide => "Wide (120 ch)",
            Self::Full => "Full Width",
        }
    }

    pub fn chars(self) -> Option<usize> {
        match self {
            Self::Narrow => Some(80),
            Self::Regular => Some(100),
            Self::Wide => Some(120),
            Self::Full => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CalloutColors {
    pub bg: Hsla,
    pub border: Hsla,
    pub title: Hsla,
}

#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub mode: ThemeMode,

    // Surfaces
    pub canvas_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub toolbar_bg: Hsla,
    pub surface_card: Hsla,
    pub surface_code: Hsla,
    pub surface_code_header: Hsla,
    pub surface_hover: Hsla,
    pub surface_active: Hsla,
    pub surface_table_header: Hsla,
    pub surface_table_stripe: Hsla,

    // Borders & rules
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub border_strong: Hsla,
    pub active_accent: Hsla,

    // Text
    pub text_primary: Hsla,
    pub text_heading: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_link: Hsla,
    pub text_wikilink: Hsla,
    pub text_inline_code: Hsla,
    pub bg_inline_code: Hsla,
    pub bg_highlight: Hsla,
    pub text_highlight: Hsla,
    pub bg_tag: Hsla,
    pub text_tag: Hsla,
    pub blockquote_bar: Hsla,
    pub blockquote_bg: Hsla,
    pub checkbox_checked: Hsla,

    // Callouts
    pub callout_note: CalloutColors,
    pub callout_tip: CalloutColors,
    pub callout_warning: CalloutColors,
    pub callout_danger: CalloutColors,
    pub callout_quote: CalloutColors,

    // Fonts
    pub prose_font: &'static str,
    pub heading_font: &'static str,
    pub ui_font: &'static str,
    pub mono_font: &'static str,
}

fn c(hex: u32) -> Hsla {
    Hsla::from(rgb(hex))
}

fn ca(hex: u32) -> Hsla {
    Hsla::from(rgba(hex))
}

pub fn palette(mode: ThemeMode, font_style: FontStyleMode) -> ThemePalette {
    match mode {
        ThemeMode::Light => {
            // Warm cotton rag paper + HB #2 graphite pencil aesthetic
            let (prose_font, heading_font) = match font_style {
                FontStyleMode::Handcrafted => ("Shantell Sans Normal", "Shantell Sans Normal"),
                FontStyleMode::Editorial => ("Iowan Old Style", "Iowan Old Style"),
            };
            ThemePalette {
                mode,
                canvas_bg: c(0xF6F2E8),
                sidebar_bg: c(0xEDE7D8),
                toolbar_bg: c(0xF1ECE0),
                surface_card: c(0xFAF7F0),
                surface_code: c(0xEFEAD9),
                surface_code_header: c(0xE6DFCC),
                surface_hover: c(0xE5DEC9),
                surface_active: c(0xDFD6BE),
                surface_table_header: c(0xEAE3D2),
                surface_table_stripe: c(0xF2EDE1),

                border: c(0xD2C9B6),
                border_subtle: c(0xE1D9C8),
                border_strong: c(0xA89F8D),
                active_accent: c(0x3B3A36),

                // HB #2 graphite: soft warm charcoal, never harsh digital black
                text_primary: c(0x3B3A36),
                text_heading: c(0x262522),
                text_secondary: c(0x57544D),
                text_muted: c(0x787368),
                // Classic architectural drafting blue pencil
                text_link: c(0x2A5B7C),
                text_wikilink: c(0x5A437A),
                text_inline_code: c(0x5A3D2B),
                bg_inline_code: c(0xE9E2D0),
                // Translucent warm yellow pencil-highlighter wash
                bg_highlight: ca(0xF4DF7ACC),
                text_highlight: c(0x2B2820),
                bg_tag: c(0xE6DFCE),
                text_tag: c(0x4F4B43),
                blockquote_bar: c(0x7D776A),
                blockquote_bg: c(0xF0EAD9),
                checkbox_checked: c(0x3E6E50),

                callout_note: CalloutColors {
                    bg: c(0xEAEFF2),
                    border: c(0x3A6B88),
                    title: c(0x2B5269),
                },
                callout_tip: CalloutColors {
                    bg: c(0xEAF1EB),
                    border: c(0x3E6E50),
                    title: c(0x2E553C),
                },
                callout_warning: CalloutColors {
                    bg: c(0xF6EEDD),
                    border: c(0x9E6F20),
                    title: c(0x7A5312),
                },
                callout_danger: CalloutColors {
                    bg: c(0xF6E8E6),
                    border: c(0x9D4039),
                    title: c(0x7B2E28),
                },
                callout_quote: CalloutColors {
                    bg: c(0xEFEBF2),
                    border: c(0x6B527A),
                    title: c(0x523D5E),
                },

                prose_font,
                heading_font,
                ui_font: ".AppleSystemUIFont",
                mono_font: "Menlo",
            }
        }
        ThemeMode::Dark => {
            // Classic classroom slate blackboard + soft powdery chalk aesthetic
            let (prose_font, heading_font) = match font_style {
                FontStyleMode::Handcrafted => ("Chalkboard SE", "Chalkboard SE"),
                FontStyleMode::Editorial => ("Charter", "Charter"),
            };
            ThemePalette {
                mode,
                canvas_bg: c(0x1B221E),
                sidebar_bg: c(0x141A17),
                toolbar_bg: c(0x171E1A),
                surface_card: c(0x212A25),
                surface_code: c(0x171D1A),
                surface_code_header: c(0x222B26),
                surface_hover: c(0x25302A),
                surface_active: c(0x2C3932),
                surface_table_header: c(0x232D27),
                surface_table_stripe: c(0x1E2622),

                border: c(0x34423A),
                border_subtle: c(0x29342E),
                border_strong: c(0x52655B),
                active_accent: c(0xE8ECE4),

                // Soft warm white chalk dust
                text_primary: c(0xE7EAE3),
                text_heading: c(0xF6F8F2),
                text_secondary: c(0xBCC4BC),
                text_muted: c(0x8D9990),
                // Pastel sky & lavender chalk
                text_link: c(0x8ECAE6),
                text_wikilink: c(0xCBAEEB),
                text_inline_code: c(0xF2C69E),
                bg_inline_code: c(0x26312B),
                // Warm butter-chalk highlight
                bg_highlight: ca(0x6C5E28CC),
                text_highlight: c(0xFAF2B8),
                bg_tag: c(0x26322C),
                text_tag: c(0xA9D8B8),
                blockquote_bar: c(0x98A89E),
                blockquote_bg: c(0x202823),
                checkbox_checked: c(0x95D5A6),

                callout_note: CalloutColors {
                    bg: c(0x1E2A30),
                    border: c(0x8ECAE6),
                    title: c(0xA7D8EE),
                },
                callout_tip: CalloutColors {
                    bg: c(0x1D2B23),
                    border: c(0x95D5A6),
                    title: c(0xB0E2BD),
                },
                callout_warning: CalloutColors {
                    bg: c(0x2D2A1D),
                    border: c(0xF2D27A),
                    title: c(0xF6DE99),
                },
                callout_danger: CalloutColors {
                    bg: c(0x2F2020),
                    border: c(0xF09B93),
                    title: c(0xF5B5AF),
                },
                callout_quote: CalloutColors {
                    bg: c(0x262230),
                    border: c(0xC7AEE8),
                    title: c(0xD7C4F0),
                },

                prose_font,
                heading_font,
                ui_font: ".AppleSystemUIFont",
                mono_font: "Menlo",
            }
        }
    }
}

/// Converts an `Hsla` color to an `Rgba` helper when needed.
#[allow(dead_code)]
pub fn hsla_to_rgba(color: Hsla) -> Rgba {
    color.into()
}
