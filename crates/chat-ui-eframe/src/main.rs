//! Tailglass Chat — cross-platform desktop client (`eframe`/`egui`).
//!
//! Renders immutable snapshots from `chat-core` over Linux, macOS, and Windows
//! with a dark-minimal visual language inspired by rust-glass.

mod settings;
mod theme;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chat_core::events::{ChatItem, ConnState, Delivery, FileItem, ItemKind, Snapshot, VoiceItem};
use chat_core::identity;
use chat_core::tailcat_transport::{TailcatConfig, TailcatTransport};
use chat_core::{Session, SessionConfig};
use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea,
    Stroke, TextureHandle, TextureOptions, Vec2,
};
use egui_glass::widgets as glass;
use settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    Identity,
    Network,
}

struct TailglassApp {
    session: Session,
    composer: String,
    invite_input: String,
    show_qr: bool,
    show_settings: bool,
    settings_tab: SettingsTab,
    settings: Settings,
    qr_tex: Option<TextureHandle>,
    qr_for: Option<String>,
    thumb_tex: HashMap<u64, TextureHandle>,
    toast: Option<(String, Instant)>,
    last_focused: Option<bool>,
    last_unread: u32,
    waker_installed: bool,
}

impl TailglassApp {
    fn new(cc: &eframe::CreationContext<'_>, initial_invite: Option<String>) -> Self {
        egui_glass::theme::apply(&cc.egui_ctx);
        let settings = Settings::load();
        let derp = if settings.derp_map_url.trim().is_empty() {
            None
        } else {
            Some(settings.derp_map_url.clone())
        };
        let key = match identity::load_or_create_key(&settings::config_dir(), settings.persist_identity) {
            Ok(k) => k,
            Err(e) => {
                tracing::warn!("could not load persistent identity: {e}");
                None
            }
        };
        let transport = Arc::new(TailcatTransport::new(TailcatConfig {
            key,
            derp_map_url: derp,
        }));
        let mut cfg = SessionConfig::default();
        cfg.downloads_dir = settings.downloads_dir.clone();
        let session = Session::new(transport, cfg);
        session.listen();
        if let Some(inv) = initial_invite {
            let _ = session.join(&inv);
        }

        Self {
            session,
            composer: String::new(),
            invite_input: String::new(),
            show_qr: false,
            show_settings: false,
            settings_tab: SettingsTab::General,
            settings,
            qr_tex: None,
            qr_for: None,
            thumb_tex: HashMap::new(),
            toast: None,
            last_focused: None,
            last_unread: 0,
            waker_installed: false,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn sync_textures(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        // Inline file thumbnails
        for item in snap.items.iter() {
            if let ItemKind::File(f) = &item.kind {
                if let Some(thumb) = &f.thumb {
                    if !self.thumb_tex.contains_key(&item.id) {
                        let img = ColorImage::from_rgba_unmultiplied(
                            [thumb.width as usize, thumb.height as usize],
                            &thumb.rgba,
                        );
                        let tex = ctx.load_texture(
                            format!("thumb-{}", item.id),
                            img,
                            TextureOptions::LINEAR,
                        );
                        self.thumb_tex.insert(item.id, tex);
                    }
                }
            }
        }

        // QR texture for invite URL
        if self.show_qr {
            if let Some(url) = &snap.invite_url {
                if self.qr_for.as_deref() != Some(url.as_str()) {
                    if let Some(tex) = build_qr_texture(ctx, url) {
                        self.qr_tex = Some(tex);
                        self.qr_for = Some(url.clone());
                    }
                }
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            if let Some(path) = f.path {
                self.session.send_file(path);
                self.show_toast("Sending file…");
            }
        }
    }

    fn render_sidebar(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        egui::SidePanel::left("sidebar")
            .exact_width(268.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_1)
                    .inner_margin(Margin::same(16))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER)),
            )
            .show(ctx, |ui| {
                // Brand header
                ui.horizontal(|ui| {
                    Frame::new()
                        .fill(theme::ACCENT.gamma_multiply(0.16))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.label(RichText::new("TG").size(12.0).strong().color(theme::ACCENT));
                        });
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new("Tailglass").size(15.0).strong().color(theme::TEXT));
                        ui.label(RichText::new("Encrypted · P2P chat").size(11.0).color(theme::SUBTLE));
                    });
                });

                ui.add_space(16.0);
                section_label(ui, "YOUR ROOM");
                ui.add_space(4.0);

                if snap.listening {
                    ui.label(
                        RichText::new(if snap.local_label.is_empty() {
                            "Listening…"
                        } else {
                            &snap.local_label
                        })
                        .monospace()
                        .size(12.5)
                        .color(theme::TEXT),
                    );
                } else {
                    ui.label(RichText::new("Not listening").size(12.5).color(theme::MUTED));
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let has_invite = snap.invite_url.is_some();
                    if ui
                        .add_enabled(
                            has_invite,
                            egui::Button::new(RichText::new("Copy invite").color(Color32::WHITE))
                                .fill(if has_invite { theme::ACCENT } else { theme::SURFACE_2 }),
                        )
                        .clicked()
                    {
                        if let Some(url) = &snap.invite_url {
                            ctx.copy_text(url.clone());
                            self.show_toast("Invite link copied");
                        }
                    }
                    if ui.add_enabled(has_invite, egui::Button::new("QR")).clicked() {
                        self.show_qr = true;
                    }
                });

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(10.0);

                section_label(ui, "ACTIVE PEER");
                ui.add_space(4.0);
                if let Some(peer) = &snap.peer {
                    ui.label(RichText::new(&peer.label).monospace().size(12.5).color(theme::TEXT));
                    ui.horizontal(|ui| {
                        let color = state_color(peer.state);
                        status_dot(ui, color);
                        ui.label(RichText::new(peer.state.label()).size(12.0).color(color));
                        if let Some(ms) = peer.latency_ms {
                            ui.label(RichText::new(format!("· {ms} ms")).size(11.5).color(theme::SUBTLE));
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        status_dot(ui, theme::SUBTLE);
                        ui.label(RichText::new("No peer connected").size(12.0).color(theme::MUTED));
                    });
                }

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(10.0);

                section_label(ui, "JOIN A ROOM");
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.invite_input)
                        .hint_text("Paste tc… or invite URL")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                if ui
                    .add_sized([ui.available_width(), 32.0], egui::Button::new("Join room"))
                    .clicked()
                {
                    let trimmed = self.invite_input.trim().to_string();
                    if !trimmed.is_empty() {
                        if let Err(e) = self.session.join(&trimmed) {
                            self.show_toast(format!("Invalid invite: {e}"));
                        } else {
                            self.invite_input.clear();
                            self.show_toast("Connecting to peer…");
                        }
                    }
                }

                // Bottom area
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(
                        RichText::new("Invite links are secret bearer tokens.")
                            .size(11.0)
                            .color(theme::SUBTLE),
                    );
                    ui.add_space(6.0);
                    if ui
                        .add_sized([ui.available_width(), 32.0], egui::Button::new("Settings"))
                        .clicked()
                    {
                        self.show_settings = true;
                    }
                    ui.add_space(8.0);
                    ui.separator();
                });
            });
    }

    fn render_header(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        egui::TopBottomPanel::top("chat-header")
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_1)
                    .inner_margin(Margin::symmetric(18, 12))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let title = snap
                            .peer
                            .as_ref()
                            .map(|p| p.label.as_str())
                            .unwrap_or("Direct chat");
                        ui.label(RichText::new(title).size(14.0).strong().color(theme::TEXT));
                        let sub = if snap.peer.is_some() {
                            "End-to-end encrypted peer session"
                        } else {
                            "Share your invite link or paste one to connect"
                        };
                        ui.label(RichText::new(sub).size(12.0).color(theme::MUTED));
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (label, color) = match &snap.peer {
                            Some(p) => (p.state.label(), state_color(p.state)),
                            None if snap.listening => ("Listening", theme::INFO),
                            None => ("Offline", theme::SUBTLE),
                        };
                        Frame::new()
                            .fill(theme::SURFACE_2)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER))
                            .corner_radius(CornerRadius::same(255))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    status_dot(ui, color);
                                    ui.label(RichText::new(label).size(12.0).color(theme::MUTED));
                                });
                            });
                    });
                });

                // Inline notice banner (never overlaps messages!)
                if let Some(msg) = &snap.banner {
                    ui.add_space(6.0);
                    Frame::new()
                        .fill(theme::ACCENT.gamma_multiply(0.12))
                        .stroke(Stroke::new(1.0_f32, theme::ACCENT.gamma_multiply(0.35)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.label(RichText::new(msg).size(12.0).color(theme::TEXT));
                        });
                }
            });
    }

    fn render_composer(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let can_send = snap.peer.is_some();
        let mut send_now = false;

        egui::TopBottomPanel::bottom("composer")
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_1)
                    .inner_margin(Margin::symmetric(16, 12))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(can_send, egui::Button::new("Attach"))
                        .on_hover_text("Send a file")
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            self.session.send_file(path);
                        }
                    }

                    let hint = if !can_send {
                        "Connect to a peer to send messages…"
                    } else if self.settings.enter_to_send {
                        "Message — Enter sends, Shift+Enter newline"
                    } else {
                        "Message — Ctrl+Enter sends"
                    };

                    let edit_w = (ui.available_width() - 80.0).max(120.0);
                    let resp = ui.add_enabled(
                        can_send,
                        egui::TextEdit::multiline(&mut self.composer)
                            .desired_rows(1)
                            .desired_width(edit_w)
                            .hint_text(hint)
                            .lock_focus(true),
                    );

                    if resp.has_focus() {
                        let (enter, shift, cmd) = ctx.input(|i| {
                            (
                                i.key_pressed(egui::Key::Enter),
                                i.modifiers.shift,
                                i.modifiers.command || i.modifiers.ctrl,
                            )
                        });
                        if enter && ((self.settings.enter_to_send && !shift) || (!self.settings.enter_to_send && cmd)) {
                            send_now = true;
                        }
                    }

                    let can_click = can_send && !self.composer.trim().is_empty();
                    if ui
                        .add_enabled(
                            can_click,
                            egui::Button::new(RichText::new("Send").strong().color(Color32::WHITE))
                                .fill(if can_click { theme::ACCENT } else { theme::SURFACE_2 })
                                .min_size(Vec2::new(68.0, 32.0)),
                        )
                        .clicked()
                    {
                        send_now = true;
                    }
                });
            });

        if send_now && can_send {
            let trimmed = self.composer.trim().to_string();
            if !trimmed.is_empty() {
                self.session.send_text(trimmed);
                self.composer.clear();
            }
        }
    }

    fn render_timeline(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let mut save_id: Option<u64> = None;

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(20, 16)))
            .show(ctx, |ui| {
                if snap.items.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() * 0.28);
                        ui.label(
                            RichText::new("No messages yet")
                                .size(19.0)
                                .strong()
                                .color(theme::TEXT),
                        );
                        ui.add_space(6.0);
                        let hint = if snap.peer.is_some() {
                            "Say hello below, or drag and drop a file into this window."
                        } else {
                            "Copy your invite link from the sidebar, or paste a friend's invite to join."
                        };
                        ui.label(RichText::new(hint).size(13.0).color(theme::MUTED));
                    });
                    return;
                }

                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        let max_w = (ui.available_width() * 0.72).min(560.0);
                        for item in snap.items.iter() {
                            match &item.kind {
                                ItemKind::System(text) => {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(2.0);
                                        ui.label(RichText::new(text).size(12.0).color(theme::SUBTLE));
                                        ui.add_space(2.0);
                                    });
                                }
                                ItemKind::Text(text) => {
                                    render_text_bubble(ui, item, text, max_w);
                                }
                                ItemKind::File(file) => {
                                    if render_file_bubble(
                                        ui,
                                        item,
                                        file,
                                        self.thumb_tex.get(&item.id),
                                        max_w,
                                    ) {
                                        save_id = Some(item.id);
                                    }
                                }
                                ItemKind::Voice(voice) => {
                                    render_voice_bubble(ui, item, voice, max_w);
                                }
                            }
                            ui.add_space(10.0);
                        }
                    });
            });

        if let Some(id) = save_id {
            self.session.save_file(id);
            self.show_toast("Saved to Downloads");
        }
    }

    fn render_qr_modal(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !self.show_qr {
            return;
        }
        let mut open = self.show_qr;
        egui::Window::new("Scan to join")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([300.0, 340.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(tex) = &self.qr_tex {
                        Frame::new()
                            .fill(Color32::WHITE)
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.image((tex.id(), Vec2::splat(220.0)));
                            });
                    } else {
                        ui.label(RichText::new("Generating invite QR…").color(theme::MUTED));
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Scan with Tailglass or tailcatchat on your phone.")
                            .size(12.0)
                            .color(theme::MUTED),
                    );
                    ui.add_space(10.0);
                    if let Some(url) = &snap.invite_url {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Copy link").color(Color32::WHITE))
                                    .fill(theme::ACCENT),
                            )
                            .clicked()
                        {
                            ctx.copy_text(url.clone());
                            self.show_toast("Invite link copied");
                        }
                    }
                });
            });
        self.show_qr = open;
    }

    fn render_settings_modal(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !self.show_settings {
            return;
        }
        let mut open = self.show_settings;
        let mut save = false;
        let mut reset = false;

        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([500.0, 390.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::General, "General");
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::Identity, "Identity & Storage");
                    ui.selectable_value(&mut self.settings_tab, SettingsTab::Network, "Network");
                });
                ui.separator();
                ui.add_space(8.0);

                match self.settings_tab {
                    SettingsTab::General => {
                        ui.label(RichText::new("Display name").size(12.0).color(theme::MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.display_name)
                                .hint_text("Optional local label")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(8.0);
                        glass::glass_toggle(
                            ui,
                            &mut self.settings.enter_to_send,
                            "Press Enter to send (Shift+Enter for newline)",
                        );
                        glass::glass_toggle(
                            ui,
                            &mut self.settings.notifications,
                            "Desktop notifications when unfocused",
                        );
                        glass::glass_toggle(
                            ui,
                            &mut self.settings.autoplay_voice,
                            "Auto-play received voice notes",
                        );
                    }
                    SettingsTab::Identity => {
                        glass::glass_toggle(
                            ui,
                            &mut self.settings.persist_identity,
                            "Persist identity key across launches (0600)",
                        );
                        ui.add_space(8.0);
                        if ui.button("Rotate identity key").clicked() {
                            match identity::rotate_key(&settings::config_dir()) {
                                Ok(_) => self.show_toast("Identity rotated — applies on next launch"),
                                Err(e) => self.show_toast(format!("Rotate failed: {e}")),
                            }
                        }
                        ui.add_space(10.0);
                        ui.label(RichText::new("Downloads folder").size(12.0).color(theme::MUTED));
                        let mut dl = self.settings.downloads_dir.display().to_string();
                        if ui
                            .add(egui::TextEdit::singleline(&mut dl).desired_width(f32::INFINITY))
                            .changed()
                        {
                            self.settings.downloads_dir = std::path::PathBuf::from(dl);
                        }
                        if let Some(local) = &snap.local_addr {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "Your fingerprint: {}",
                                    identity::fingerprint_from_str(local)
                                ))
                                .monospace()
                                .size(11.5)
                                .color(theme::MUTED),
                            );
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Stored at ~/.config/tailglass-chat/settings.json (0600).")
                                .size(11.5)
                                .color(theme::SUBTLE),
                        );
                    }
                    SettingsTab::Network => {
                        ui.label(
                            RichText::new("Custom DERP map URL (blank = default public relays)")
                                .size(12.0)
                                .color(theme::MUTED),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.derp_map_url)
                                .hint_text("https://…/derpmap.json")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Changes to DERP map or identity mode apply on next launch.")
                                .size(11.5)
                                .color(theme::SUBTLE),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Protocol: TCH1 · ports 1 / 100 / 101 / 102 / 103")
                                .monospace()
                                .size(11.5)
                                .color(theme::SUBTLE),
                        );
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Save").color(Color32::WHITE))
                                    .fill(theme::ACCENT),
                            )
                            .clicked()
                        {
                            save = true;
                        }
                        if ui.button("Reset defaults").clicked() {
                            reset = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.separator();
                });
            });

        if reset {
            self.settings = Settings::default();
            self.settings.save();
            self.show_toast("Settings reset to defaults");
        }
        if save {
            self.settings.save();
            open = false;
            self.show_toast("Settings saved");
        }
        self.show_settings = open;
    }

    fn render_toast(&mut self, ctx: &egui::Context) {
        if let Some((msg, at)) = &self.toast {
            if at.elapsed() > Duration::from_secs(3) {
                self.toast = None;
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(250));
            glass::glass_toast(ctx, msg);
        }
    }
}

impl eframe::App for TailglassApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.waker_installed {
            let egui_ctx = ctx.clone();
            self.session.set_waker(Arc::new(move || {
                egui_ctx.request_repaint();
            }));
            self.waker_installed = true;
        }

        let focused = ctx.input(|i| i.focused);
        if self.last_focused != Some(focused) {
            self.session.set_focused(focused);
            self.last_focused = Some(focused);
        }

        self.handle_dropped_files(ctx);
        let snap = self.session.snapshot();
        if snap.unread != self.last_unread {
            self.last_unread = snap.unread;
            let title = if snap.unread > 0 {
                format!("Tailglass Chat ({})", snap.unread)
            } else {
                "Tailglass Chat".to_string()
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        self.sync_textures(ctx, &snap);

        self.render_sidebar(ctx, &snap);
        self.render_header(ctx, &snap);
        self.render_composer(ctx, &snap);
        self.render_timeline(ctx, &snap);
        self.render_qr_modal(ctx, &snap);
        self.render_settings_modal(ctx, &snap);
        self.render_toast(ctx);
    }
}

// ---- Bubble helpers (guaranteed non-overlapping layout) -------------------

fn render_text_bubble(ui: &mut egui::Ui, item: &ChatItem, text: &str, max_w: f32) {
    let layout = if item.mine {
        Layout::top_down(Align::Max)
    } else {
        Layout::top_down(Align::Min)
    };
    ui.with_layout(layout, |ui| {
        let (fill, stroke, text_color) = if item.mine {
            (theme::ACCENT, Stroke::NONE, Color32::WHITE)
        } else {
            (theme::SURFACE_2, Stroke::new(1.0_f32, theme::BORDER), theme::TEXT)
        };
        let resp = Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(13, 9))
            .show(ui, |ui| {
                ui.set_max_width(max_w);
                ui.add(egui::Label::new(RichText::new(text).size(13.5).color(text_color)).wrap());
            })
            .response;
        resp.context_menu(|ui| {
            if ui.button("Copy message").clicked() {
                ui.ctx().copy_text(text.to_owned());
                ui.close_menu();
            }
        });
        ui.add_space(2.0);
        let meta_color = if item.delivery == Delivery::Failed {
            theme::ERR
        } else {
            theme::SUBTLE
        };
        ui.label(RichText::new(format_meta(item)).size(11.0).color(meta_color));
        if let Some(err) = &item.error {
            if item.delivery == Delivery::Failed {
                ui.label(RichText::new(err).size(10.5).color(theme::ERR));
            }
        }
    });
}

fn render_file_bubble(
    ui: &mut egui::Ui,
    item: &ChatItem,
    file: &FileItem,
    thumb: Option<&TextureHandle>,
    max_w: f32,
) -> bool {
    let mut save_clicked = false;
    let layout = if item.mine {
        Layout::top_down(Align::Max)
    } else {
        Layout::top_down(Align::Min)
    };
    ui.with_layout(layout, |ui| {
        Frame::new()
            .fill(theme::SURFACE_2)
            .stroke(Stroke::new(1.0_f32, theme::BORDER))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_max_width(max_w);
                if let Some(tex) = thumb {
                    let sz = tex.size_vec2();
                    let scale = (260.0 / sz.x.max(1.0)).min(1.0);
                    ui.image((tex.id(), sz * scale));
                    ui.add_space(6.0);
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&file.name).strong().color(theme::TEXT));
                    ui.label(
                        RichText::new(format!("{} B", file.size))
                            .size(11.5)
                            .color(theme::MUTED),
                    );
                    if ui.button("Save").clicked() {
                        save_clicked = true;
                    }
                });
            });
        ui.add_space(2.0);
        ui.label(RichText::new(format_meta(item)).size(11.0).color(theme::SUBTLE));
    });
    save_clicked
}

fn render_voice_bubble(ui: &mut egui::Ui, item: &ChatItem, voice: &VoiceItem, max_w: f32) {
    let layout = if item.mine {
        Layout::top_down(Align::Max)
    } else {
        Layout::top_down(Align::Min)
    };
    ui.with_layout(layout, |ui| {
        Frame::new()
            .fill(theme::SURFACE_2)
            .stroke(Stroke::new(1.0_f32, theme::BORDER))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_max_width(max_w);
                ui.label(
                    RichText::new(format!("Voice note · {}s", voice.duration))
                        .size(13.0)
                        .color(theme::TEXT),
                );
            });
        ui.add_space(2.0);
        ui.label(RichText::new(format_meta(item)).size(11.0).color(theme::SUBTLE));
    });
}

fn format_meta(item: &ChatItem) -> String {
    let who = if item.mine { "You" } else { "Peer" };
    let secs = (item.timestamp.rem_euclid(86_400)) as u64;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let status = match item.delivery {
        Delivery::Sending => " · sending",
        Delivery::Sent => " · sent",
        Delivery::Failed => " · failed",
    };
    format!("{who} · {h:02}:{m:02}{}", if item.mine { status } else { "" })
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(10.5).strong().color(theme::SUBTLE));
}

fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

fn state_color(state: ConnState) -> Color32 {
    match state {
        ConnState::DirectUdp | ConnState::Relayed => theme::OK,
        ConnState::Bootstrapping => theme::INFO,
        ConnState::Error => theme::ERR,
        ConnState::Disconnected => theme::SUBTLE,
    }
}

fn build_qr_texture(ctx: &egui::Context, url: &str) -> Option<TextureHandle> {
    let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
    let width = code.width();
    let scale = 6usize;
    let margin = 2usize;
    let dim = (width + margin * 2) * scale;
    let mut pixels = vec![Color32::WHITE; dim * dim];
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + margin) * scale + dx;
                        let py = (y + margin) * scale + dy;
                        pixels[py * dim + px] = Color32::BLACK;
                    }
                }
            }
        }
    }
    let img = ColorImage {
        size: [dim, dim],
        pixels,
    };
    Some(ctx.load_texture("invite-qr", img, TextureOptions::NEAREST))
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let initial_invite = std::env::args()
        .skip(1)
        .find(|a| a.starts_with("tc") || a.contains("#invite="));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Tailglass Chat")
            .with_inner_size([1020.0, 680.0])
            .with_min_inner_size([640.0, 440.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Tailglass Chat",
        options,
        Box::new(move |cc| Ok(Box::new(TailglassApp::new(cc, initial_invite)))),
    )
}
