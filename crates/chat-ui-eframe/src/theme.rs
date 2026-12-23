//! Dark-minimal visual theme for Tailglass Chat (Apple / Linear / Raycast).
//! Carries over rust-glass's translucent dark palette cleanly into egui.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

pub const BG: Color32 = Color32::from_rgb(12, 13, 16); // #0c0d10
pub const SURFACE_1: Color32 = Color32::from_rgb(18, 20, 25); // #121419
pub const SURFACE_2: Color32 = Color32::from_rgb(25, 28, 35); // #191c23
pub const SURFACE_3: Color32 = Color32::from_rgb(34, 38, 48); // #222630
pub const BORDER: Color32 = Color32::from_rgb(35, 39, 48); // #232730
pub const BORDER_STRONG: Color32 = Color32::from_rgb(49, 55, 68); // #313744
pub const TEXT: Color32 = Color32::from_rgb(236, 238, 242); // #eceef2
pub const MUTED: Color32 = Color32::from_rgb(139, 147, 163); // #8b93a3
pub const SUBTLE: Color32 = Color32::from_rgb(95, 102, 117); // #5f6675
pub const ACCENT: Color32 = Color32::from_rgb(94, 124, 255); // #5e7cff
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(112, 139, 255);
pub const OK: Color32 = Color32::from_rgb(63, 185, 80); // #3fb950
#[allow(dead_code)]
pub const WARN: Color32 = Color32::from_rgb(210, 153, 34); // #d29922
pub const ERR: Color32 = Color32::from_rgb(248, 81, 73); // #f85149
pub const INFO: Color32 = Color32::from_rgb(88, 166, 255); // #58a6ff

pub fn apply(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE_1;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.extreme_bg_color = BG;
    visuals.faint_bg_color = SURFACE_1;
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.hyperlink_color = ACCENT_HOVER;

    visuals.widgets.noninteractive.bg_fill = SURFACE_1;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, MUTED);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = SURFACE_2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = SURFACE_3;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(16);
    ctx.set_style(style);
}
