//! Liquid-Glass surface frames, badges, toggles, and status indicators.

use std::time::Duration;

use egui::{
    Align2, Area, Color32, CornerRadius, Frame, Id, Margin, Order, Rect, Response, RichText,
    Sense, Stroke, TextStyle, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

use crate::tokens;

/// Returns a translucent dark glass panel [`Frame`] with the specified alpha (`0..=255`).
pub fn glass_panel(fill_alpha: u8) -> Frame {
    Frame::new()
        .fill(tokens::glass_tint(fill_alpha))
        .stroke(Stroke::new(1.0_f32, tokens::BORDER))
        .corner_radius(CornerRadius::same(tokens::RADIUS_LG))
        .inner_margin(Margin::same(tokens::SPACE_LG as i8))
}

/// Returns a standard Liquid-Glass card [`Frame`] using [`tokens::GLASS_TINT`].
pub fn glass_card() -> Frame {
    Frame::new()
        .fill(tokens::GLASS_TINT)
        .stroke(Stroke::new(1.0_f32, tokens::BORDER))
        .corner_radius(CornerRadius::same(tokens::RADIUS_XL))
        .inner_margin(Margin::same(tokens::SPACE_MD as i8))
}

/// Paints a subtle 1 px top specular highlight inset inside `rect` by `radius`.
pub fn paint_specular_top(ui: &Ui, rect: Rect, radius: f32) {
    if rect.width() <= 4.0 || rect.height() <= 2.0 {
        return;
    }
    let inset = radius.clamp(1.0, rect.width() * 0.4);
    let y = rect.top() + 1.0;
    ui.painter().line_segment(
        [pos2(rect.left() + inset, y), pos2(rect.right() - inset, y)],
        Stroke::new(1.0_f32, tokens::GLASS_SPECULAR),
    );
}

/// Computes a smooth pulsing alpha multiplier in `[0.45, 1.0]` when `active` is `true`.
pub fn pulse_alpha(ctx: &egui::Context, active: bool) -> f32 {
    if !active {
        return 1.0;
    }
    let t = ctx.input(|i| i.time) as f32;
    ctx.request_repaint_after(Duration::from_millis(33));
    0.45 + 0.55 * (0.5 + 0.5 * (t * 3.2).sin())
}

/// Renders a compact circular status dot, optionally pulsing when connecting.
pub fn status_dot(ui: &mut Ui, color: Color32, pulsing: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let alpha = pulse_alpha(ui.ctx(), pulsing);
        if pulsing {
            ui.painter()
                .circle_filled(rect.center(), 5.5, color.gamma_multiply(0.25 * alpha));
        }
        ui.painter()
            .circle_filled(rect.center(), 3.8, color.gamma_multiply(alpha));
    }
    response
}

/// Renders a pill-shaped status badge with a leading colored indicator dot.
pub fn glass_pill(ui: &mut Ui, text: &str, dot_color: Color32) -> Response {
    let inner = Frame::new()
        .fill(tokens::SURFACE_2)
        .stroke(Stroke::new(1.0_f32, tokens::BORDER))
        .corner_radius(CornerRadius::same(tokens::RADIUS_PILL))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                status_dot(ui, dot_color, false);
                ui.label(RichText::new(text).size(12.0).color(tokens::MUTED));
            });
        });
    paint_specular_top(ui, inner.response.rect, 8.0);
    inner.response
}

/// Renders an uppercase-style muted section label.
pub fn glass_section_label(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).size(10.5).strong().color(tokens::SUBTLE))
}

/// Renders a smooth animated toggle switch with an optional trailing label.
pub fn glass_toggle(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let track_size = vec2(36.0, 20.0);
    let galley = if label.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(
            label.to_owned(),
            TextStyle::Body.resolve(ui.style()),
            tokens::TEXT,
        ))
    };

    let spacing = if galley.is_some() {
        tokens::SPACE_SM
    } else {
        0.0
    };
    let text_w = galley.as_ref().map_or(0.0, |g| g.size().x);
    let text_h = galley.as_ref().map_or(0.0, |g| g.size().y);
    let desired = vec2(
        track_size.x + spacing + text_w,
        track_size.y.max(text_h).max(24.0),
    );

    let (rect, mut response) = ui.allocate_exact_size(desired, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *value, label)
    });

    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool(response.id, *value);
        let track_rect = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - track_size.y * 0.5),
            track_size,
        );

        let track_fill = lerp_color(tokens::SURFACE_2, tokens::ACCENT, t);
        let border_color = if response.hovered() {
            lerp_color(tokens::BORDER_STRONG, tokens::ACCENT_HOVER, t)
        } else {
            lerp_color(tokens::BORDER, tokens::ACCENT, t)
        };

        ui.painter().rect(
            track_rect,
            CornerRadius::same(10),
            track_fill,
            Stroke::new(1.0_f32, border_color),
            egui::StrokeKind::Inside,
        );

        let thumb_x = egui::lerp((track_rect.left() + 10.0)..=(track_rect.right() - 10.0), t);
        let thumb_center = pos2(thumb_x, track_rect.center().y);
        ui.painter()
            .circle_filled(thumb_center, 7.0, Color32::WHITE);

        if let Some(galley) = galley {
            let text_pos = pos2(
                track_rect.right() + spacing,
                rect.center().y - galley.size().y * 0.5,
            );
            ui.painter().galley(text_pos, galley, tokens::TEXT);
        }
    }

    response
}

/// Renders a centered bottom Liquid-Glass toast notification pill.
pub fn glass_toast(ctx: &egui::Context, text: &str) {
    Area::new(Id::new("egui_glass_toast"))
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -tokens::SPACE_XL))
        .order(Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            let inner = Frame::new()
                .fill(tokens::GLASS_TINT)
                .stroke(Stroke::new(1.0_f32, tokens::BORDER_STRONG))
                .corner_radius(CornerRadius::same(tokens::RADIUS_PILL))
                .inner_margin(Margin::symmetric(14, 7))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(12.5).color(tokens::TEXT));
                });
            paint_specular_top(ui, inner.response.rect, 12.0);
        });
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { egui::lerp(f32::from(x)..=f32::from(y), t).round() as u8 };
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}
