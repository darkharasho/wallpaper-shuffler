//! Colours, spacing unit and font of the Electron UI (`style.css` `:root`).

use gpui::{Font, FontFallbacks, FontWeight, Pixels, Rgba, px};

const fn rgb(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

/// `rgba(r, g, b, a)` with 0..=255 channels.
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

/// A CSS `box-shadow` blur of `css_px` as GPUI's `blur_radius`: CSS blurs with sigma = blur / 2,
/// GPUI's shader uses `blur_radius` as the sigma itself.
pub fn css_blur(css_px: f32) -> Pixels {
    px(css_px / 2.0)
}

pub const BG_BASE: Rgba = rgb(0x000000);
pub const SURFACE: Rgba = rgb(0x0a0a0a);
pub const SURFACE_STRONG: Rgba = rgb(0x141414);
pub const SURFACE_HOVER: Rgba = rgb(0x1f1f1f);
pub const BORDER: Rgba = rgba(255, 255, 255, 0.1);
pub const BORDER_STRONG: Rgba = rgba(255, 255, 255, 0.2);
pub const TEXT_MAIN: Rgba = rgb(0xededed);
pub const TEXT_MUTED: Rgba = rgb(0xa1a1aa);
pub const TEXT_FAINT: Rgba = rgb(0x71717a);
pub const ACCENT: Rgba = rgb(0x4338ca);
pub const ACCENT_LIGHT: Rgba = rgb(0x6366f1);
pub const ACCENT_TEXT: Rgba = rgb(0xffffff);
pub const DANGER: Rgba = rgb(0xef4444);
pub const DANGER_BG: Rgba = rgba(239, 68, 68, 0.1);
pub const SUCCESS: Rgba = rgb(0x10b981);
pub const SUCCESS_BG: Rgba = rgba(16, 185, 129, 0.1);

pub const REM: f32 = 16.0;

/// `x` rem in pixels (`1rem` = 16px).
pub fn rem(x: f32) -> Pixels {
    px(x * REM)
}

/// What Chromium renders for the CSS stack `-apple-system, BlinkMacSystemFont, Inter,
/// "Segoe UI", Roboto, Helvetica, Arial, sans-serif` on this system: pinned with
/// `CSS.getPlatformFontsForNode` in the Electron v2.2.0 build (h1, `.titlebar-title`, buttons
/// all report Liberation Sans, i.e. the `Helvetica`/`Arial` metric alias). The CSS list follows
/// as fallbacks.
pub const FONT_FAMILY: &str = "Liberation Sans";

pub fn ui_font() -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(
            ["-apple-system", "BlinkMacSystemFont", "Inter", "Segoe UI", "Roboto", "Helvetica", "Arial", "sans-serif"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        )),
        weight: FontWeight::NORMAL,
        ..gpui::font(FONT_FAMILY)
    }
}
