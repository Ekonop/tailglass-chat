//! Dark-minimal Liquid-Glass color, radius, and spacing tokens.

use egui::Color32;

/// Primary application backdrop (`#0c0d10`).
pub const BG: Color32 = Color32::from_rgb(12, 13, 16);
/// Primary elevated surface (`#121419`).
pub const SURFACE_1: Color32 = Color32::from_rgb(18, 20, 25);
/// Secondary interactive surface (`#191c23`).
pub const SURFACE_2: Color32 = Color32::from_rgb(25, 28, 35);
/// Tertiary hovered/active surface (`#222630`).
pub const SURFACE_3: Color32 = Color32::from_rgb(34, 38, 48);

/// Semi-transparent dark glass tint (`#121419` at ~85% opacity).
pub const GLASS_TINT: Color32 = Color32::from_rgba_premultiplied(16, 18, 22, 216);
/// Subtle 1px top/inner specular highlight (white at ~10% alpha).
pub const GLASS_SPECULAR: Color32 = Color32::from_rgba_premultiplied(90, 90, 90, 26);

/// Standard hairline border (`#232730`).
pub const BORDER: Color32 = Color32::from_rgb(35, 39, 48);
/// Emphasized border for hovered/focused controls (`#313744`).
pub const BORDER_STRONG: Color32 = Color32::from_rgb(49, 55, 68);

/// Primary foreground text (`#eceef2`).
pub const TEXT: Color32 = Color32::from_rgb(236, 238, 242);
/// Secondary muted text (`#98a0b0`).
pub const MUTED: Color32 = Color32::from_rgb(152, 160, 176);
/// Subtle metadata/label text (`#848c9d`).
pub const SUBTLE: Color32 = Color32::from_rgb(132, 140, 157);

/// Primary brand accent (`#4a63e8`).
pub const ACCENT: Color32 = Color32::from_rgb(74, 99, 232);
/// Hover state for primary accent (`#5c73f0`).
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(92, 115, 240);

/// Semantic success color (`#3fb950`).
pub const OK: Color32 = Color32::from_rgb(63, 185, 80);
/// Semantic warning color (`#d29922`).
pub const WARN: Color32 = Color32::from_rgb(210, 153, 34);
/// Semantic error color (`#f85149`).
pub const ERR: Color32 = Color32::from_rgb(248, 81, 73);
/// Semantic informational color (`#58a6ff`).
pub const INFO: Color32 = Color32::from_rgb(88, 166, 255);

/// Small corner radius for compact badges and inputs.
pub const RADIUS_SM: u8 = 6;
/// Standard corner radius for buttons and controls.
pub const RADIUS_MD: u8 = 8;
/// Large corner radius for glass panels.
pub const RADIUS_LG: u8 = 12;
/// Extra-large corner radius for cards and windows.
pub const RADIUS_XL: u8 = 14;
/// Full pill corner radius.
pub const RADIUS_PILL: u8 = 255;

/// Extra-small spacing unit (4 px).
pub const SPACE_XS: f32 = 4.0;
/// Small spacing unit (8 px).
pub const SPACE_SM: f32 = 8.0;
/// Medium spacing unit (12 px).
pub const SPACE_MD: f32 = 12.0;
/// Large spacing unit (16 px).
pub const SPACE_LG: f32 = 16.0;
/// Extra-large spacing unit (24 px).
pub const SPACE_XL: f32 = 24.0;

/// Returns a dark glass surface tint (`SURFACE_1`) with the requested unmultiplied alpha.
#[inline]
pub fn glass_tint(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(SURFACE_1.r(), SURFACE_1.g(), SURFACE_1.b(), alpha)
}
