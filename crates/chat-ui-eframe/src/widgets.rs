use eframe::egui::{
    self, Align2, Area, Color32, CornerRadius, Id, Margin, Order, Rect, Response, RichText, Role,
    Sense, Shape, Stroke, TextStyle, Ui, WidgetInfo, pos2, vec2,
};

use crate::theme;

/// An upstream glass capsule for primary actions outside a glass surface.
pub fn primary_action(ui: &mut Ui, label: &str, enabled: bool, width: f32) -> Response {
    glass_action(ui, label, enabled, width, theme::CONTROL_ACCENT)
}

pub fn secondary_action(ui: &mut Ui, label: &str, enabled: bool, width: f32) -> Response {
    glass_action(ui, label, enabled, width, theme::SURFACE_3)
}

fn glass_action(ui: &mut Ui, label: &str, enabled: bool, width: f32, tint: Color32) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let tint = if enabled { tint } else { theme::SURFACE_2 };
        egui_glass::GlassButton::new(RichText::new(label).strong().size(12.5))
            .style(theme::glass(tint).capsule())
            .text_color(Color32::WHITE)
            .min_size(vec2(width, theme::ACTION_HEIGHT))
            .animate(ui.style().animation_time > 0.0)
            .show(ui)
    })
    .inner
}

/// Tabs share a moving selection capsule inside the glass toolbar.
pub fn tabs<T: Copy + PartialEq>(ui: &mut Ui, selected: &mut T, tabs: &[(T, &str)]) {
    egui_glass::GlassToolbar::new(theme::glass(theme::SURFACE_2))
        .spacing(4.0)
        .show(ui, |ui| {
            let indicator = ui.painter().add(Shape::Noop);
            let origin = ui.cursor().left();
            let mut selected_rect = None;
            for &(value, label) in tabs {
                let response = ui.add(
                    egui::Button::selectable(*selected == value, label).fill(Color32::TRANSPARENT),
                );
                if response.clicked() {
                    *selected = value;
                }
                if *selected == value {
                    selected_rect = Some(response.rect);
                }
            }
            if let Some(rect) = selected_rect {
                let id = ui.scope_id().with("selected_tab");
                let duration = ui.style().animation_time;
                let left = origin
                    + ui.ctx().animate_value_with_time(
                        id.with("left"),
                        rect.left() - origin,
                        duration,
                    );
                let right = origin
                    + ui.ctx().animate_value_with_time(
                        id.with("right"),
                        rect.right() - origin,
                        duration,
                    );
                let bounds = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
                ui.painter().set(
                    indicator,
                    Shape::rect_filled(bounds, 20.0, theme::SURFACE_3),
                );
            }
        });
}

pub fn sheet_progress(ctx: &egui::Context, id: Id, open: bool, reduce_motion: bool) -> f32 {
    let duration = if reduce_motion {
        0.0
    } else {
        theme::SHEET_DURATION
    };
    ctx.animate_bool_with_time_and_easing(id, open, duration, egui::emath::easing::cubic_out)
}

/// Renders a smooth animated toggle switch with an optional trailing label.
pub fn settings_toggle(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let track_size = vec2(36.0, 20.0);
    let galley = if label.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(
            label.to_owned(),
            TextStyle::Body.resolve(ui.style()),
            theme::TEXT,
        ))
    };

    let spacing = if galley.is_some() {
        theme::SPACE_SM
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
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *value, label));

    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time_and_easing(
            response.id,
            *value,
            ui.style().animation_time,
            egui::emath::easing::cubic_out,
        );
        let track_rect = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - track_size.y * 0.5),
            track_size,
        );

        let track_fill = lerp_color(theme::SURFACE_2, theme::CONTROL_ACCENT, t);
        let border_color = if response.hovered() {
            lerp_color(theme::BORDER_STRONG, theme::CONTROL_ACCENT_HOVER, t)
        } else {
            lerp_color(theme::BORDER, theme::CONTROL_ACCENT, t)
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
            ui.painter().galley(text_pos, galley, theme::TEXT);
        }
    }

    response
}

/// Renders a toast above the composer.
pub fn toast(ctx: &egui::Context, chat_rect: Rect, text: &str, progress: f32) {
    Area::new(Id::unique("tailglass_toast"))
        .fade_in(false)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(
            chat_rect.center().x,
            chat_rect.bottom() - theme::SPACE_MD + (1.0 - progress) * 8.0,
        ))
        .order(Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            ui.multiply_opacity(progress);
            egui_glass::Glass::new(theme::glass(theme::SURFACE_2).capsule())
                .inner_margin(Margin::symmetric(14, 7))
                .preserve_theme(true)
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(12.5).color(theme::TEXT));
                });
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
