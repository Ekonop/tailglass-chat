//! Colors and visuals for the Tailglass desktop app.

use eframe::egui::{self, Color32, ColorImage, CornerRadius, Margin, Stroke, Visuals};

pub const BG: Color32 = Color32::from_rgb(12, 13, 16);
pub const SURFACE_1: Color32 = Color32::from_rgb(18, 20, 25);
pub const SURFACE_2: Color32 = Color32::from_rgb(25, 28, 35);
pub const SURFACE_3: Color32 = Color32::from_rgb(34, 38, 48);
pub const BORDER: Color32 = Color32::from_rgb(35, 39, 48);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(49, 55, 68);
pub const TEXT: Color32 = Color32::from_rgb(236, 238, 242);
pub const OK: Color32 = Color32::from_rgb(63, 185, 80);
pub const ERR: Color32 = Color32::from_rgb(248, 81, 73);
pub const INFO: Color32 = Color32::from_rgb(88, 166, 255);
pub const RADIUS_MD: u8 = 8;
pub const RADIUS_XL: u8 = 14;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const MUTED: Color32 = Color32::from_rgb(139, 147, 163);
pub const SUBTLE: Color32 = Color32::from_rgb(140, 151, 173);
pub const ACCENT: Color32 = Color32::from_rgb(94, 124, 255);
pub const CONTROL_ACCENT: Color32 = Color32::from_rgb(74, 99, 232);
pub const CONTROL_ACCENT_HOVER: Color32 = Color32::from_rgb(92, 115, 240);
pub const CONTROL_MUTED: Color32 = Color32::from_rgb(152, 160, 176);
pub const SIDEBAR_WIDTH: f32 = 272.0;
pub const ACTION_HEIGHT: f32 = 40.0;
pub const ENTER_DURATION: f32 = 0.18;
pub const ITEM_ENTER_DURATION: f32 = 0.22;
pub const FLIP_DURATION: f32 = 0.24;
pub const TICK_DURATION: f32 = 0.24;
pub const SHEET_DURATION: f32 = 0.24;
pub const SHEET_OFFSET: f32 = 16.0;

pub fn workspace_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(BG.r(), BG.g(), BG.b(), 218)
}

/// A small shared texture gives the glass something to sample as it moves.
pub fn glass_backdrop() -> ColorImage {
    let size = [128, 80];
    let mut image = ColorImage::filled(size, BG);
    for (index, pixel) in image.pixels.iter_mut().enumerate() {
        let x = (index % size[0]) as f32 / (size[0] - 1) as f32;
        let y = (index / size[0]) as f32 / (size[1] - 1) as f32;
        let light = ((x * 0.72 + y * 0.28 - 0.42) * 3.6).clamp(0.0, 1.0);
        *pixel = Color32::from_rgb(
            (18.0 + light * 16.0) as u8,
            (23.0 + light * 19.0) as u8,
            (37.0 + light * 37.0) as u8,
        );
    }
    image
}

pub fn glass(tint: Color32) -> egui_glass::GlassStyle {
    egui_glass::GlassStyle {
        blur: 14.0,
        refraction: 17.0,
        specular: 0.64,
        border: 0.44,
        shadow_radius: 0.0,
        tint: Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 174),
        ..egui_glass::GlassStyle::panel_dark()
    }
}

pub fn animation_time(reduce_motion: bool) -> f32 {
    if reduce_motion { 0.0 } else { ENTER_DURATION }
}

/// Applies the desktop visuals and spacing to `ctx`.
pub fn apply(ctx: &egui::Context, reduce_motion: bool) {
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE_1;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_XL);
    visuals.extreme_bg_color = BG;
    visuals.faint_bg_color = SURFACE_1;
    visuals.selection.bg_fill = CONTROL_ACCENT.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, CONTROL_ACCENT);
    visuals.hyperlink_color = CONTROL_ACCENT_HOVER;

    let radius = CornerRadius::same(RADIUS_MD);

    visuals.widgets.noninteractive.bg_fill = SURFACE_1;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE_1;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, CONTROL_MUTED);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = SURFACE_2;
    visuals.widgets.inactive.weak_bg_fill = SURFACE_2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = SURFACE_3;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_3;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = CONTROL_ACCENT;
    visuals.widgets.active.weak_bg_fill = CONTROL_ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = radius;

    visuals.widgets.open.bg_fill = SURFACE_3;
    visuals.widgets.open.weak_bg_fill = SURFACE_3;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.open.corner_radius = radius;

    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.visuals = visuals;
    style.animation_time = animation_time(reduce_motion);
    style.spacing.item_spacing = egui::vec2(SPACE_SM, SPACE_SM);
    style.spacing.button_padding = egui::vec2(SPACE_MD, 7.0);
    style.spacing.window_margin = Margin::same(SPACE_LG as i8);
    ctx.set_style_of(egui::Theme::Dark, style);
}
