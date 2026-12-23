//! Application-wide `egui` theme applying the Liquid-Glass dark palette.

use egui::{Color32, CornerRadius, Margin, Stroke, Visuals};

use crate::tokens;

/// Applies the dark-minimal Liquid-Glass visuals and spacing to `ctx`.
pub fn apply(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(tokens::TEXT);
    visuals.panel_fill = tokens::BG;
    visuals.window_fill = tokens::SURFACE_1;
    visuals.window_stroke = Stroke::new(1.0_f32, tokens::BORDER);
    visuals.window_corner_radius = CornerRadius::same(tokens::RADIUS_XL);
    visuals.extreme_bg_color = tokens::BG;
    visuals.faint_bg_color = tokens::SURFACE_1;
    visuals.selection.bg_fill = tokens::ACCENT.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, tokens::ACCENT);
    visuals.hyperlink_color = tokens::ACCENT_HOVER;

    let radius = CornerRadius::same(tokens::RADIUS_MD);

    visuals.widgets.noninteractive.bg_fill = tokens::SURFACE_1;
    visuals.widgets.noninteractive.weak_bg_fill = tokens::SURFACE_1;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, tokens::BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tokens::MUTED);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = tokens::SURFACE_2;
    visuals.widgets.inactive.weak_bg_fill = tokens::SURFACE_2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, tokens::BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, tokens::TEXT);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = tokens::SURFACE_3;
    visuals.widgets.hovered.weak_bg_fill = tokens::SURFACE_3;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, tokens::BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, tokens::TEXT);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = tokens::ACCENT;
    visuals.widgets.active.weak_bg_fill = tokens::ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = radius;

    visuals.widgets.open.bg_fill = tokens::SURFACE_3;
    visuals.widgets.open.weak_bg_fill = tokens::SURFACE_3;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, tokens::BORDER_STRONG);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, tokens::TEXT);
    visuals.widgets.open.corner_radius = radius;

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(tokens::SPACE_SM, tokens::SPACE_SM);
    style.spacing.button_padding = egui::vec2(tokens::SPACE_MD, 7.0);
    style.spacing.window_margin = Margin::same(tokens::SPACE_LG as i8);
    ctx.set_style(style);
}
