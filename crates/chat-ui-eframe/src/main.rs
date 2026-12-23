//! Tailglass Chat — cross-platform desktop client (`eframe`/`egui`).
//!
//! Renders immutable snapshots from `chat-core` over Linux, macOS, and Windows
//! with a dark-minimal visual language inspired by rust-glass.

mod audio;
mod contacts;
mod settings;
mod theme;
mod widgets;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chat_core::events::{
    ChatItem, ConnState, Delivery, Event, FileItem, ItemKind, Snapshot, VoiceItem,
};
use chat_core::identity;
use chat_core::tailcat_transport::{TailcatConfig, TailcatTransport};
use chat_core::{Session, SessionConfig};
use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea,
    Stroke, TextureHandle, TextureOptions, Vec2,
};
use settings::Settings;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    Identity,
    Network,
}

enum TimelineAction {
    ShareInvite,
    SaveFile(u64),
    Retry(u64),
}

/// Last frame's scroll geometry, used to ease the offset toward the bottom.
#[derive(Clone, Copy)]
struct ScrollMetrics {
    offset: f32,
    content_h: f32,
    inner_h: f32,
}

/// Delivery-tick animation state for one message's meta line.
#[derive(Clone, Copy)]
enum TickVisual {
    None,
    Sending,
    Sent(f32),
    Failed(f32),
}

struct TailglassApp {
    session: Session,
    composer: String,
    invite_input: String,
    show_qr: bool,
    settings_draft: Option<Settings>,
    settings_tab: SettingsTab,
    settings: Settings,
    qr_tex: Option<TextureHandle>,
    qr_for: Option<String>,
    live_backdrop: Option<egui_glass::LiveBackdrop>,
    thumb_tex: HashMap<u64, TextureHandle>,
    toast: Option<(String, Instant)>,
    last_focused: Option<bool>,
    last_unread: u32,
    waker_installed: bool,
    // ---- motion state (per-item enter, FLIP, smooth scroll, ticks) ----
    item_enter: HashMap<u64, Instant>,
    prev_item_y: HashMap<u64, f32>,
    flip: HashMap<u64, (f32, Instant)>,
    prev_delivery: HashMap<u64, Delivery>,
    tick_start: HashMap<u64, Instant>,
    motion_ready: bool,
    scroll_metrics: Option<ScrollMetrics>,
    follow_bottom: bool,
    near_bottom: bool,
    last_conn: Option<ConnState>,
    conn_pop: Option<Instant>,
    last_typing_sent: Option<Instant>,
    recorder: Option<audio::Recorder>,
    record_started: Instant,
    players: HashMap<u64, audio::Player>,
    contacts_state: Arc<Mutex<contacts::ContactsState>>,
    has_account: bool,
}

impl TailglassApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        initial_invite: Option<String>,
        account: Option<chat_auth::Account>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let render_state = cc
            .wgpu_render_state
            .as_ref()
            .ok_or_else(|| std::io::Error::other("Tailglass Chat requires the wgpu renderer"))?;
        // The glass pipeline uses the same sample count as the egui render pass.
        egui_glass::init(render_state, 1);
        let live_backdrop = if render_state
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(eframe::egui_wgpu::wgpu::DownlevelFlags::VIEW_FORMATS)
        {
            let live = egui_glass::LiveBackdrop::new(render_state, None);
            egui_glass::set_backdrop(&cc.egui_ctx, render_state, &theme::glass_backdrop());
            Some(live)
        } else {
            None
        };
        let settings = Settings::load();
        theme::apply(&cc.egui_ctx, settings.reduce_motion);
        let derp = if settings.derp_map_url.trim().is_empty() {
            None
        } else {
            Some(settings.derp_map_url.clone())
        };
        let key = match identity::load_or_create_key(
            &settings::config_dir(),
            settings.persist_identity,
        ) {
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
        let cfg = SessionConfig {
            downloads_dir: settings.downloads_dir.clone(),
            ..Default::default()
        };
        let session = Session::new(transport, cfg);
        session.listen();
        if let Some(inv) = initial_invite {
            let _ = session.join(&inv);
        }

        // Native contacts + presence: renew one lease per active device and
        // refresh the contact list every 30 seconds, like the web client.
        let contacts_state = Arc::new(Mutex::new(contacts::ContactsState::default()));
        let has_account = account.is_some();
        if let Some(account) = account {
            let state = contacts_state.clone();
            let client = contacts::ContactsClient::new(account.token, contacts::device_id());
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                loop {
                    if let Err(e) = client.renew_presence() {
                        tracing::debug!(%e, "presence renewal failed");
                    }
                    match client.list_contacts() {
                        Ok(list) => {
                            let mut guard = state.lock().unwrap();
                            guard.contacts = list;
                            guard.error = None;
                        }
                        Err(e) => {
                            state.lock().unwrap().error = Some(e);
                        }
                    }
                    ctx.request_repaint();
                    std::thread::sleep(Duration::from_secs(30));
                }
            });
        }

        Ok(Self {
            session,
            composer: String::new(),
            invite_input: String::new(),
            show_qr: false,
            settings_draft: None,
            settings_tab: SettingsTab::General,
            settings,
            qr_tex: None,
            qr_for: None,
            live_backdrop,
            thumb_tex: HashMap::new(),
            toast: None,
            last_focused: None,
            last_unread: 0,
            waker_installed: false,
            item_enter: HashMap::new(),
            prev_item_y: HashMap::new(),
            flip: HashMap::new(),
            prev_delivery: HashMap::new(),
            tick_start: HashMap::new(),
            motion_ready: false,
            scroll_metrics: None,
            follow_bottom: true,
            near_bottom: true,
            last_conn: None,
            conn_pop: None,
            last_typing_sent: None,
            recorder: None,
            record_started: Instant::now(),
            players: HashMap::new(),
            contacts_state,
            has_account,
        })
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    /// Tracks item enter/tick clocks and connection transitions once per frame,
    /// before rendering (so the live-glass second pass stays read-only).
    fn update_motion(&mut self, snap: &Snapshot) {
        let now = Instant::now();
        let mut seen = HashSet::new();
        let mut items_changed = false;
        for item in snap.items.iter() {
            seen.insert(item.id);
            if !self.item_enter.contains_key(&item.id) {
                // Existing history appears settled; only new items animate in.
                let start = if self.motion_ready {
                    now
                } else {
                    now - Duration::from_secs(2)
                };
                self.item_enter.insert(item.id, start);
                if self.motion_ready {
                    items_changed = true;
                }
            }
            if let Some(&previous) = self.prev_delivery.get(&item.id)
                && previous != item.delivery
                && matches!(item.delivery, Delivery::Sent | Delivery::Failed)
            {
                self.tick_start.insert(item.id, now);
            }
            self.prev_delivery.insert(item.id, item.delivery);
        }
        self.item_enter.retain(|id, _| seen.contains(id));
        self.prev_delivery.retain(|id, _| seen.contains(id));
        self.tick_start.retain(|id, _| seen.contains(id));
        self.motion_ready = true;

        // Keep following the bottom across inserts when the user was there.
        if items_changed && (self.near_bottom || snap.items.last().is_some_and(|item| item.mine)) {
            self.follow_bottom = true;
        }

        // One-shot scale pop when the connection becomes live.
        let conn = snap.peer.as_ref().map(|peer| peer.state);
        let was_live = matches!(
            self.last_conn,
            Some(ConnState::DirectUdp | ConnState::Relayed)
        );
        let is_live = matches!(conn, Some(ConnState::DirectUdp | ConnState::Relayed));
        if is_live && !was_live {
            self.conn_pop = Some(now);
        }
        self.last_conn = conn;
    }

    /// Throttled outgoing typing signal while the user edits the composer.
    fn note_typing(&mut self) {
        let due = self
            .last_typing_sent
            .is_none_or(|sent| sent.elapsed() > Duration::from_secs(2));
        if due {
            self.session.send_typing(true);
            self.last_typing_sent = Some(Instant::now());
        }
    }

    fn start_voice_recording(&mut self) {
        match audio::Recorder::new() {
            Ok(recorder) => {
                recorder.start();
                self.record_started = Instant::now();
                self.recorder = Some(recorder);
            }
            Err(e) => self.show_toast(format!("Microphone unavailable: {e}")),
        }
    }

    fn stop_voice_recording(&mut self) {
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        let pcm = recorder.stop();
        let secs = self.record_started.elapsed().as_secs() as u32;
        if pcm.len() < 4_800 {
            self.show_toast("Recording too short");
            return;
        }
        match chat_core::voice::voice_from_pcm(&pcm, secs) {
            Ok(voice) => self.session.send_voice(voice),
            Err(e) => self.show_toast(format!("Could not encode voice note: {e}")),
        }
    }

    /// Asks before switching to a peer that initiated a new connection.
    fn render_peer_switch(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(peer) = snap.pending_peer.clone() else {
            return;
        };
        let mut open = true;
        let mut accept = false;
        let mut decline = false;
        egui::Window::new("Switch conversation?")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} wants to connect. Switch conversations?",
                        peer.label
                    ))
                    .size(13.0),
                );
                ui.horizontal(|ui| {
                    if ui.button("Switch").clicked() {
                        accept = true;
                    }
                    if ui.button("Stay here").clicked() {
                        decline = true;
                    }
                });
            });
        if accept {
            self.session.accept_peer();
        } else if decline || !open {
            self.session.decline_peer();
        }
    }

    fn sync_textures(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        // Inline file thumbnails
        for item in snap.items.iter() {
            if let ItemKind::File(f) = &item.kind
                && let Some(thumb) = &f.thumb
            {
                self.thumb_tex.entry(item.id).or_insert_with(|| {
                    let img = ColorImage::from_rgba_unmultiplied(
                        [thumb.width as usize, thumb.height as usize],
                        &thumb.rgba,
                    );

                    ctx.load_texture(format!("thumb-{}", item.id), img, TextureOptions::LINEAR)
                });
            }
        }

        // QR texture for invite URL
        if self.show_qr
            && let Some(url) = &snap.invite_url
            && self.qr_for.as_deref() != Some(url.as_str())
            && let Some(tex) = build_qr_texture(ctx, url)
        {
            self.qr_tex = Some(tex);
            self.qr_for = Some(url.clone());
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            self.session.send_file(f.path().to_owned());
            self.show_toast("Sending file…");
        }
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        egui::Panel::left("sidebar")
            .exact_size(theme::SIDEBAR_WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_1)
                    .inner_margin(Margin::same(16))
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| {
                ui.label(RichText::new("Tailglass").size(21.0).strong());
                ui.add_space(theme::SPACE_LG);
                ui.separator();
                ui.add_space(theme::SPACE_SM);

                section_label(ui, "Your invite");
                ui.label(
                    RichText::new(if snap.local_label.is_empty() {
                        if snap.listening {
                            "Preparing link…"
                        } else {
                            "Invite unavailable"
                        }
                    } else {
                        &snap.local_label
                    })
                    .monospace()
                    .size(12.5)
                    .color(theme::MUTED),
                );
                let has_invite = snap.invite_url.is_some();
                ui.horizontal(|ui| {
                    if widgets::primary_action(ui, "Copy invite", has_invite, 112.0).clicked()
                        && let Some(url) = &snap.invite_url
                    {
                        ui.ctx().copy_text(url.clone());
                        self.show_toast("Invite link copied");
                    }
                    if widgets::secondary_action(ui, "QR", has_invite, 48.0)
                        .on_hover_text("Show invite QR code")
                        .clicked()
                    {
                        self.show_qr = true;
                    }
                });
                ui.label(
                    RichText::new("Share only with people you trust.")
                        .size(11.5)
                        .color(theme::SUBTLE),
                );
                if snap.listening {
                    ui.horizontal(|ui| {
                        if widgets::secondary_action(ui, "New room", true, 92.0).clicked() {
                            self.session.new_room();
                        }
                        if widgets::secondary_action(ui, "Leave room", true, 92.0).clicked() {
                            self.session.leave_room();
                        }
                    });
                } else if widgets::primary_action(ui, "Start room", true, 112.0).clicked() {
                    self.session.listen();
                }

                ui.add_space(theme::SPACE_LG);
                ui.separator();
                ui.add_space(theme::SPACE_SM);
                section_label(ui, "Join a room");

                let invite = ui.add(
                    egui::TextEdit::singleline(&mut self.invite_input)
                        .hint_text("Paste an invite link")
                        .desired_width(f32::INFINITY),
                );
                let pressed_enter =
                    invite.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let trimmed = self.invite_input.trim();
                let join = ui
                    .add_enabled(
                        !trimmed.is_empty(),
                        egui::Button::new("Join room")
                            .min_size(Vec2::new(ui.available_width(), theme::ACTION_HEIGHT)),
                    )
                    .clicked();
                if (join || pressed_enter) && !trimmed.is_empty() {
                    if let Err(error) = self.session.join(trimmed) {
                        self.show_toast(format!("Invalid invite: {error}"));
                    } else {
                        self.invite_input.clear();
                        self.show_toast("Connecting to peer…");
                    }
                }

                ui.add_space(theme::SPACE_LG);
                ui.separator();
                ui.add_space(theme::SPACE_SM);
                section_label(ui, "Contacts");
                {
                    let state = self.contacts_state.lock().unwrap();
                    if let Some(error) = &state.error {
                        ui.label(RichText::new(error).size(11.5).color(theme::ERR));
                    } else if !self.has_account {
                        ui.label(
                            RichText::new("Sign in to see contacts")
                                .size(11.5)
                                .color(theme::SUBTLE),
                        );
                    } else if state.contacts.is_empty() {
                        ui.label(
                            RichText::new("No contacts yet")
                                .size(11.5)
                                .color(theme::SUBTLE),
                        );
                    } else {
                        for contact in state.contacts.iter().take(20) {
                            let status = match contact.state.as_str() {
                                "incoming" => "Request",
                                "outgoing" => "Requested",
                                _ => "Accepted",
                            };
                            ui.label(
                                RichText::new(format!("@{} · {}", contact.peer.username, status))
                                    .size(12.0)
                                    .color(theme::TEXT),
                            );
                        }
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    if widgets::secondary_action(ui, "Settings", true, ui.available_width())
                        .clicked()
                    {
                        self.settings_draft = Some(self.settings.clone());
                    }
                });
            });
    }

    fn render_header(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        egui::Panel::top("chat-header")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::SURFACE_1)
                    .inner_margin(Margin::symmetric(18, 12))
                    .stroke(Stroke::new(1.0_f32, theme::BORDER)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let title = snap
                            .peer
                            .as_ref()
                            .map(|p| p.label.as_str())
                            .unwrap_or("Direct chat");
                        ui.label(RichText::new(title).size(17.0).strong().color(theme::TEXT));
                        let sub = if snap.peer_typing {
                            "Peer is typing…"
                        } else if snap.peer.is_some() {
                            "End-to-end encrypted"
                        } else {
                            "Invite-only conversation"
                        };
                        let sub_color = if snap.peer_typing {
                            theme::ACCENT
                        } else {
                            theme::MUTED
                        };
                        ui.label(RichText::new(sub).size(12.0).color(sub_color));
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
                                    let pop = self.conn_pop.map_or(1.0, |started| {
                                        if self.settings.reduce_motion {
                                            1.0
                                        } else {
                                            (started.elapsed().as_secs_f32() / 0.24).min(1.0)
                                        }
                                    });
                                    if pop < 1.0 {
                                        ui.ctx().request_repaint_after(Duration::from_millis(16));
                                    }
                                    status_dot(
                                        ui,
                                        color,
                                        snap.peer.as_ref().map(|peer| peer.state),
                                        pop,
                                        self.settings.reduce_motion,
                                    );
                                    ui.label(RichText::new(label).size(12.0).color(theme::TEXT));
                                    if let Some(latency) =
                                        snap.peer.as_ref().and_then(|peer| peer.latency_ms)
                                    {
                                        ui.label(
                                            RichText::new(format!("{latency} ms"))
                                                .size(11.5)
                                                .color(theme::MUTED),
                                        );
                                    }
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

    fn render_composer(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let can_send = snap.peer.is_some();
        let mut send_now = false;

        egui::Panel::bottom("composer")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::workspace_fill())
                    .inner_margin(Margin::symmetric(20, 14)),
            )
            .show(ui, |ui| {
                egui_glass::Glass::new(theme::glass(theme::SURFACE_2).with_corner_radius(20.0))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(can_send, egui::Button::new("Attach"))
                                .on_hover_text("Send a file")
                                .clicked()
                                && let Some(path) = rfd::FileDialog::new().pick_file()
                            {
                                self.session.send_file(path);
                            }

                            if can_send {
                                let recording = self.recorder.is_some();
                                let label = if recording {
                                    "■ Stop & send"
                                } else {
                                    "● Voice"
                                };
                                if ui
                                    .button(label)
                                    .on_hover_text("Record a voice note")
                                    .clicked()
                                {
                                    if recording {
                                        self.stop_voice_recording();
                                    } else {
                                        self.start_voice_recording();
                                    }
                                }
                                if recording {
                                    let secs = self.record_started.elapsed().as_secs();
                                    ui.label(
                                        RichText::new(format!("{secs}s"))
                                            .size(12.0)
                                            .color(theme::ERR),
                                    );
                                    ui.ctx().request_repaint_after(Duration::from_millis(250));
                                }
                            }

                            let hint = if !can_send {
                                "Connect to a peer to send messages…"
                            } else if self.settings.enter_to_send {
                                "Message — Enter sends, Shift+Enter newline"
                            } else {
                                "Message — Ctrl+Enter sends"
                            };

                            let edit_w = (ui.available_width() - 86.0).max(96.0);
                            let resp = ui.add_enabled(
                                can_send,
                                egui::TextEdit::multiline(&mut self.composer)
                                    .desired_rows(1)
                                    .desired_width(edit_w)
                                    .hint_text(hint),
                            );
                            if resp.changed() && can_send {
                                self.note_typing();
                            }

                            if resp.has_focus() {
                                let (enter, shift, cmd) = ui.input(|i| {
                                    (
                                        i.key_pressed(egui::Key::Enter),
                                        i.modifiers.shift,
                                        i.modifiers.command || i.modifiers.ctrl,
                                    )
                                });
                                if enter
                                    && ((self.settings.enter_to_send && !shift)
                                        || (!self.settings.enter_to_send && cmd))
                                {
                                    send_now = true;
                                }
                            }

                            let can_click = can_send && !self.composer.trim().is_empty();
                            let mut button = egui::Button::new("Send")
                                .min_size(Vec2::new(76.0, theme::ACTION_HEIGHT))
                                .corner_radius(14.0);
                            if can_click {
                                button = button.fill(theme::CONTROL_ACCENT);
                            }
                            send_now |= ui.add_enabled(can_click, button).clicked();
                        });
                    });
            });

        if send_now && can_send {
            let trimmed = self.composer.trim().to_string();
            if !trimmed.is_empty() {
                self.session.send_text(trimmed);
                self.session.send_typing(false);
                self.last_typing_sent = None;
                self.composer.clear();
            }
        }
    }

    fn render_timeline(
        &mut self,
        ui: &mut egui::Ui,
        snap: &Snapshot,
        backdrop_pass: bool,
    ) -> Option<TimelineAction> {
        let mut action = None;
        let reduce_motion = self.settings.reduce_motion;
        // The live-glass renderer draws the timeline twice per frame; only the
        // first (visible) pass may mutate motion/scroll state.
        let visible_pass = !backdrop_pass;

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::workspace_fill())
                    .inner_margin(Margin::symmetric(20, 16)),
            )
            .show(ui, |ui| {
                if snap.items.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() * 0.37 - 35.0).max(10.0));
                        ui.label(
                            RichText::new(if snap.peer.is_some() {
                                "Start the conversation"
                            } else {
                                "Start a private conversation"
                            })
                            .size(28.0)
                            .strong()
                            .color(theme::TEXT),
                        );
                        ui.add_space(6.0);
                        let hint = if snap.peer.is_some() {
                            "Send a message or drop a file here."
                        } else {
                            "Share your invite with the person you want to talk to."
                        };
                        ui.label(RichText::new(hint).size(13.0).color(theme::MUTED));
                        if snap.peer.is_none() {
                            ui.add_space(theme::SPACE_LG);
                            if widgets::primary_action(
                                ui,
                                "Share invite",
                                snap.invite_url.is_some(),
                                138.0,
                            )
                            .clicked()
                            {
                                action = Some(TimelineAction::ShareInvite);
                            }
                        }
                    });
                    return;
                }

                // ---- smooth scroll: ease the offset toward the bottom ----
                let timeline_rect = ui.available_rect_before_wrap();
                let inner_min_y = timeline_rect.min.y;
                let wheel_scrolled = ui.input(|i| i.smooth_scroll_delta.y != 0.0);
                let pointer_down = ui.input(|i| i.pointer.primary_down())
                    && ui.rect_contains_pointer(timeline_rect);
                if wheel_scrolled || pointer_down {
                    // The user takes manual control of the scroll position.
                    self.follow_bottom = false;
                }
                let mut offset_override = None;
                if self.follow_bottom
                    && !wheel_scrolled
                    && !pointer_down
                    && let Some(metrics) = self.scroll_metrics
                {
                    let max_offset = (metrics.content_h - metrics.inner_h).max(0.0);
                    if reduce_motion {
                        offset_override = Some(max_offset);
                    } else {
                        let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.1);
                        let t = 1.0 - (-dt * 14.0).exp();
                        let next = metrics.offset + (max_offset - metrics.offset) * t;
                        if (max_offset - next).abs() > 0.5 {
                            ui.ctx().request_repaint_after(Duration::from_millis(16));
                            offset_override = Some(next);
                        } else {
                            offset_override = Some(max_offset);
                        }
                    }
                }

                let mut scroll_area = ScrollArea::vertical().auto_shrink([false, false]);
                if let Some(offset) = offset_override {
                    scroll_area = scroll_area.vertical_scroll_offset(offset);
                }
                let out = scroll_area.show_viewport(ui, |ui, viewport| {
                    // viewport.min.y is the scroll offset used for this frame, so
                    // content coordinates below are independent of scrolling (FLIP-safe).
                    let scroll_y = viewport.min.y;
                    let max_w = (ui.available_width() * 0.72).min(560.0);
                    let now = Instant::now();
                    let mut seen = HashSet::new();
                    for item in snap.items.iter() {
                        seen.insert(item.id);
                        ui.push_id(item.id, |ui| {
                            let content_y = ui.cursor().top() - inner_min_y + scroll_y;

                            // Per-item spring enter, keyed by item id.
                            let mut enter = 1.0;
                            if !reduce_motion
                                && !matches!(item.kind, ItemKind::System(_))
                                && let Some(start) = self.item_enter.get(&item.id)
                            {
                                enter = egui::emath::easing::cubic_out(
                                    (start.elapsed().as_secs_f32() / theme::ITEM_ENTER_DURATION)
                                        .min(1.0),
                                );
                                if enter < 1.0 && visible_pass {
                                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                                }
                            }

                            // FLIP: glide items whose layout position shifted.
                            let mut flip_offset = 0.0;
                            if visible_pass && !reduce_motion {
                                if let Some(&prev_y) = self.prev_item_y.get(&item.id) {
                                    let delta = prev_y - content_y;
                                    if delta.abs() > 1.0 && !self.flip.contains_key(&item.id) {
                                        self.flip.insert(item.id, (delta, now));
                                    }
                                }
                                if let Some(&(delta, start)) = self.flip.get(&item.id) {
                                    let p = (start.elapsed().as_secs_f32() / theme::FLIP_DURATION)
                                        .min(1.0);
                                    if p >= 1.0 {
                                        self.flip.remove(&item.id);
                                    } else {
                                        flip_offset =
                                            delta * (1.0 - egui::emath::easing::cubic_out(p));
                                        ui.ctx().request_repaint_after(Duration::from_millis(16));
                                    }
                                }
                            } else if let Some(&(delta, start)) = self.flip.get(&item.id) {
                                // Second (glass) pass: read-only, same visual offset.
                                let p =
                                    (start.elapsed().as_secs_f32() / theme::FLIP_DURATION).min(1.0);
                                if p < 1.0 {
                                    flip_offset = delta * (1.0 - egui::emath::easing::cubic_out(p));
                                }
                            }

                            // Delivery tick (spinner / drawn check / error shake).
                            let tick = tick_visual(&self.tick_start, item, reduce_motion);
                            if visible_pass
                                && matches!(
                                    tick,
                                    TickVisual::Sent(p) | TickVisual::Failed(p) if p < 1.0
                                )
                            {
                                ui.ctx().request_repaint_after(Duration::from_millis(16));
                            }

                            let paint = |ui: &mut egui::Ui| {
                                ui.multiply_opacity(0.55 + 0.45 * enter);
                                match &item.kind {
                                    ItemKind::System(text) => {
                                        ui.vertical_centered(|ui| {
                                            ui.add_space(2.0);
                                            ui.label(
                                                RichText::new(text).size(12.0).color(theme::SUBTLE),
                                            );
                                            ui.add_space(2.0);
                                        });
                                    }
                                    ItemKind::Text(text) => {
                                        render_text_bubble(
                                            ui,
                                            item,
                                            text,
                                            backdrop_pass,
                                            max_w,
                                            tick,
                                        );
                                    }
                                    ItemKind::File(file) => {
                                        if render_file_bubble(
                                            ui,
                                            item,
                                            file,
                                            self.thumb_tex.get(&item.id),
                                            backdrop_pass,
                                            max_w,
                                            tick,
                                        ) {
                                            action = Some(TimelineAction::SaveFile(item.id));
                                        }
                                    }
                                    ItemKind::Voice(voice) => {
                                        render_voice_bubble(
                                            ui,
                                            item,
                                            voice,
                                            max_w,
                                            tick,
                                            &mut self.players,
                                        );
                                    }
                                }
                            };

                            let enter_offset = (1.0 - enter) * 8.0;
                            let mut delta = if item.mine {
                                egui::vec2(0.0, enter_offset)
                            } else {
                                egui::vec2(-enter_offset, 0.0)
                            };
                            delta.y += flip_offset;
                            if enter < 1.0 || flip_offset.abs() > 0.01 {
                                ui.with_visual_transform(
                                    egui::emath::TSTransform::from_translation(delta),
                                    paint,
                                );
                            } else {
                                ui.scope(paint);
                            }

                            if item.mine && item.delivery == Delivery::Failed {
                                ui.with_layout(Layout::top_down(Align::Max), |ui| {
                                    if ui.small_button("Retry").clicked() {
                                        action = Some(TimelineAction::Retry(item.id));
                                    }
                                });
                            }

                            if visible_pass {
                                self.prev_item_y.insert(item.id, content_y);
                            }
                        });
                        ui.add_space(10.0);
                    }
                    if visible_pass {
                        self.prev_item_y.retain(|id, _| seen.contains(id));
                        self.flip.retain(|id, _| seen.contains(id));
                    }
                });

                if visible_pass {
                    let offset = out.state.clamped_offset().y;
                    let content_h = out.content_size.y;
                    let inner_h = out.inner_rect.height();
                    let max_offset = (content_h - inner_h).max(0.0);
                    self.near_bottom = max_offset - offset < 48.0;
                    if self.near_bottom {
                        self.follow_bottom = true;
                    }
                    self.scroll_metrics = Some(ScrollMetrics {
                        offset,
                        content_h,
                        inner_h,
                    });
                }
            });

        action
    }

    fn render_qr_modal(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let id = egui::Id::unique("invite_qr_modal");
        let progress = widgets::sheet_progress(
            ctx,
            id.with("motion"),
            self.show_qr,
            self.settings.reduce_motion,
        );
        if !self.show_qr {
            return;
        }
        let response = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).fade_in(false).anchor(
                egui::Align2::CENTER_CENTER,
                [0.0, theme::SHEET_OFFSET * (1.0 - progress)],
            ))
            .backdrop_color(Color32::from_black_alpha(100).gamma_multiply(progress))
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                ui.multiply_opacity(progress);
                egui_glass::Glass::new(theme::glass(theme::SURFACE_1).with_corner_radius(20.0))
                    .inner_margin(Margin::same(20))
                    .preserve_theme(true)
                    .show(ui, |ui| {
                        ui.set_width(258.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("Share your invite").size(18.0).strong());
                            ui.label(
                                RichText::new("Scan with Tailglass or tailcatchat.")
                                    .size(12.0)
                                    .color(theme::MUTED),
                            );
                            ui.add_space(theme::SPACE_SM);
                            if let Some(tex) = &self.qr_tex {
                                Frame::new()
                                    .fill(Color32::WHITE)
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.image((tex.id(), Vec2::splat(212.0)));
                                    });
                            } else {
                                ui.label(
                                    RichText::new("Generating invite QR…").color(theme::MUTED),
                                );
                            }
                            ui.add_space(theme::SPACE_SM);
                            if let Some(url) = snap.invite_url.as_deref() {
                                let mut read_only_url = url;
                                ui.add(
                                    egui::TextEdit::singleline(&mut read_only_url)
                                        .id_salt("invite_link")
                                        .desired_width(f32::INFINITY),
                                )
                                .on_hover_text("Select the invite link to copy it manually.");
                            }
                            ui.horizontal(|ui| {
                                if let Some(url) = &snap.invite_url
                                    && ui.button("Copy link").clicked()
                                {
                                    ctx.copy_text(url.clone());
                                    self.show_toast("Invite link copied");
                                }
                                ui.button("Done").clicked()
                            })
                            .inner
                        })
                        .inner
                    })
                    .inner
            });
        self.show_qr = !(response.inner || response.should_close());
    }

    fn render_settings_modal(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let progress = widgets::sheet_progress(
            ctx,
            egui::Id::unique("settings_sheet_motion"),
            self.settings_draft.is_some(),
            self.settings.reduce_motion,
        );
        let Some(mut draft) = self.settings_draft.take() else {
            return;
        };
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut reset = false;

        egui::Window::new("Settings")
            .open(&mut open)
            .fade_in(!self.settings.reduce_motion)
            .collapsible(false)
            .resizable(false)
            .anchor(
                egui::Align2::CENTER_CENTER,
                [0.0, theme::SHEET_OFFSET * (1.0 - progress)],
            )
            .fixed_size([500.0, 390.0])
            .show(ctx, |ui| {
                widgets::tabs(
                    ui,
                    &mut self.settings_tab,
                    &[
                        (SettingsTab::General, "General"),
                        (SettingsTab::Identity, "Identity & Storage"),
                        (SettingsTab::Network, "Network"),
                    ],
                );
                ui.separator();
                ui.add_space(8.0);

                match self.settings_tab {
                    SettingsTab::General => {
                        widgets::settings_toggle(
                            ui,
                            &mut draft.enter_to_send,
                            "Press Enter to send (Shift+Enter for newline)",
                        );
                        widgets::settings_toggle(
                            ui,
                            &mut draft.notifications,
                            "Desktop notifications when unfocused",
                        );
                        widgets::settings_toggle(ui, &mut draft.reduce_motion, "Reduce motion");
                    }
                    SettingsTab::Identity => {
                        widgets::settings_toggle(
                            ui,
                            &mut draft.persist_identity,
                            "Keep my identity between launches",
                        );
                        ui.add_space(8.0);
                        if ui.button("Rotate identity key").clicked() {
                            match identity::rotate_key(&settings::config_dir()) {
                                Ok(_) => {
                                    self.show_toast("Identity rotated — applies on next launch")
                                }
                                Err(e) => self.show_toast(format!("Rotate failed: {e}")),
                            }
                        }
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Downloads folder")
                                .size(12.0)
                                .color(theme::MUTED),
                        );
                        let mut dl = draft.downloads_dir.display().to_string();
                        if ui
                            .add(egui::TextEdit::singleline(&mut dl).desired_width(f32::INFINITY))
                            .changed()
                        {
                            draft.downloads_dir = std::path::PathBuf::from(dl);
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
                            RichText::new(
                                "Stored at ~/.config/tailglass-chat/settings.json (0600).",
                            )
                            .size(11.5)
                            .color(theme::SUBTLE),
                        );
                    }
                    SettingsTab::Network => {
                        ui.label(
                            RichText::new("Custom relay map URL")
                                .size(12.0)
                                .color(theme::MUTED),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.derp_map_url)
                                .hint_text("Leave blank to use the default relays")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Changes to DERP map or identity mode apply on next launch.",
                            )
                            .size(11.5)
                            .color(theme::SUBTLE),
                        );
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.horizontal(|ui| {
                        if widgets::primary_action(ui, "Save", true, 76.0).clicked() {
                            save = true;
                        }
                        if ui.button("Restore defaults").clicked() {
                            reset = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.separator();
                });
            });

        if reset {
            draft = Settings::default();
            self.show_toast("Defaults restored in settings. Save to apply.");
        }
        if save {
            match draft.save() {
                Ok(()) => {
                    self.settings = draft;
                    theme::apply(ctx, self.settings.reduce_motion);
                    self.show_toast("Settings saved");
                    return;
                }
                Err(error) => {
                    tracing::warn!(%error, "could not save settings");
                    self.show_toast("Settings could not be saved");
                }
            }
        }
        self.settings_draft = open.then_some(draft);
    }

    fn render_toast(&mut self, ctx: &egui::Context, chat_rect: egui::Rect) {
        let Some((message, started)) = &self.toast else {
            return;
        };
        let elapsed = started.elapsed().as_secs_f32();
        let lifetime = 3.0;
        if elapsed >= lifetime {
            self.toast = None;
            return;
        }
        let duration = theme::animation_time(self.settings.reduce_motion);
        let progress = if duration > 0.0 {
            let linear = (elapsed / duration)
                .min((lifetime - elapsed) / duration)
                .min(1.0);
            egui::emath::easing::quadratic_out(linear)
        } else {
            1.0
        };
        if progress < 1.0 {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_secs_f32(
                (lifetime - elapsed - duration).max(0.0),
            ));
        }
        widgets::toast(ctx, chat_rect, message, progress);
    }
}

impl eframe::App for TailglassApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.waker_installed {
            let egui_ctx = ctx.clone();
            self.session.set_waker(Arc::new(move || {
                egui_ctx.request_repaint();
            }));
            self.waker_installed = true;
        }

        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(i.focused));
        if self.last_focused != Some(focused) {
            self.session.set_focused(focused);
            self.last_focused = Some(focused);
        }

        for event in self.session.drain_events() {
            if self.settings.notifications
                && let Event::Notify { title, body } = event
            {
                std::thread::spawn(move || {
                    if let Err(error) = notify_rust::Notification::new()
                        .appname("Tailglass Chat")
                        .summary(&title)
                        .body(&body)
                        .timeout(notify_rust::Timeout::Milliseconds(4000))
                        .show()
                    {
                        tracing::debug!(%error, "desktop notification failed");
                    }
                });
            }
        }

        let unread = self.session.snapshot().unread;
        if unread != self.last_unread {
            self.last_unread = unread;
            let title = if unread > 0 {
                format!("Tailglass Chat ({unread})")
            } else {
                "Tailglass Chat".to_string()
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let screen = ui.max_rect();
        egui_glass::show_backdrop_mapped(ui, screen, screen, theme::BG);
        self.handle_dropped_files(&ctx);
        let snap = self.session.snapshot();
        self.update_motion(&snap);
        self.sync_textures(&ctx, &snap);

        self.render_sidebar(ui, &snap);
        self.render_header(ui, &snap);
        self.render_composer(ui, &snap);
        let chat_rect = ui.available_rect_before_wrap();
        // Take the live backdrop out so the render closure can borrow `self`
        // mutably; it is put back afterwards.
        let action = if self.show_qr && self.live_backdrop.is_some() {
            let live = self.live_backdrop.take().expect("live backdrop checked");
            let mut first_pass = true;
            let mut action = None;
            live.run_with_quality(
                ui,
                theme::BG,
                egui_glass::LiveBackdropQuality::Balanced,
                |ui| {
                    let requested = self.render_timeline(ui, &snap, !first_pass);
                    if first_pass {
                        // Only the visible pass can submit application commands.
                        action = requested;
                        first_pass = false;
                    }
                },
            );
            self.live_backdrop = Some(live);
            action
        } else {
            self.render_timeline(ui, &snap, false)
        };
        match action {
            Some(TimelineAction::ShareInvite) => self.show_qr = true,
            Some(TimelineAction::SaveFile(id)) => {
                self.session.save_file(id);
                self.show_toast("Saved to Downloads");
            }
            Some(TimelineAction::Retry(id)) => self.session.retry(id),
            None => {}
        }
        self.render_qr_modal(&ctx, &snap);
        self.render_settings_modal(&ctx, &snap);
        self.render_peer_switch(&ctx, &snap);
        self.render_toast(&ctx, chat_rect);
    }
}

// ---- Bubble helpers (guaranteed non-overlapping layout) -------------------

fn render_text_bubble(
    ui: &mut egui::Ui,
    item: &ChatItem,
    text: &str,
    backdrop_pass: bool,
    max_w: f32,
    tick: TickVisual,
) {
    let layout = if item.mine {
        Layout::top_down(Align::Max)
    } else {
        Layout::top_down(Align::Min)
    };
    ui.with_layout(layout, |ui| {
        let (fill, stroke, text_color) = if item.mine {
            (theme::CONTROL_ACCENT, Stroke::NONE, Color32::WHITE)
        } else {
            (
                theme::SURFACE_2,
                Stroke::new(1.0_f32, theme::BORDER),
                theme::TEXT,
            )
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
        if !backdrop_pass {
            resp.context_menu(|ui| {
                if ui.button("Copy message").clicked() {
                    ui.ctx().copy_text(text.to_owned());
                    ui.close();
                }
            });
        }
        ui.add_space(2.0);
        render_meta(ui, item, tick);
        if let Some(err) = &item.error
            && item.delivery == Delivery::Failed
        {
            ui.label(RichText::new(err).size(10.5).color(theme::ERR));
        }
    });
}

fn render_file_bubble(
    ui: &mut egui::Ui,
    item: &ChatItem,
    file: &FileItem,
    thumb: Option<&TextureHandle>,
    backdrop_pass: bool,
    max_w: f32,
    tick: TickVisual,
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
                    let size = sz * scale;
                    if backdrop_pass {
                        // The live renderer owns a separate texture atlas.
                        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                        ui.painter().rect_filled(rect, 4.0, theme::SURFACE_3);
                    } else {
                        ui.image((tex.id(), size));
                    }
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
        render_meta(ui, item, tick);
    });
    save_clicked
}

fn render_voice_bubble(
    ui: &mut egui::Ui,
    item: &ChatItem,
    voice: &VoiceItem,
    max_w: f32,
    tick: TickVisual,
    players: &mut HashMap<u64, audio::Player>,
) {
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
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Voice note · {}s", voice.duration))
                            .size(13.0)
                            .color(theme::TEXT),
                    );
                    let playing = players.get(&item.id).is_some_and(|p| p.is_playing());
                    let label = if playing { "Playing…" } else { "Play" };
                    if ui.add_enabled(!playing, egui::Button::new(label)).clicked() {
                        if let Some(player) = players.get(&item.id) {
                            player.play();
                        } else {
                            let pcm = voice
                                .pcm
                                .as_ref()
                                .map(|pcm| pcm.as_ref().clone())
                                .or_else(|| chat_core::voice::decode_opus_to_pcm(&voice.data));
                            match pcm {
                                Some(pcm) => match audio::Player::new(pcm) {
                                    Ok(player) => {
                                        player.play();
                                        players.insert(item.id, player);
                                    }
                                    Err(e) => tracing::warn!(%e, "voice playback unavailable"),
                                },
                                None => tracing::warn!("voice note has no decodable PCM"),
                            }
                        }
                    }
                    if playing {
                        ui.ctx().request_repaint_after(Duration::from_millis(250));
                    }
                });
            });
        ui.add_space(2.0);
        render_meta(ui, item, tick);
    });
}

fn tick_visual(
    tick_start: &HashMap<u64, Instant>,
    item: &ChatItem,
    reduce_motion: bool,
) -> TickVisual {
    if !item.mine {
        return TickVisual::None;
    }
    let progress = |duration: f32| {
        if reduce_motion {
            1.0
        } else {
            tick_start.get(&item.id).map_or(1.0, |start| {
                egui::emath::easing::cubic_out((start.elapsed().as_secs_f32() / duration).min(1.0))
            })
        }
    };
    match item.delivery {
        Delivery::Sending => TickVisual::Sending,
        Delivery::Sent => TickVisual::Sent(progress(theme::TICK_DURATION)),
        Delivery::Failed => TickVisual::Failed(progress(0.3)),
    }
}

/// Meta line with an animated delivery tick (replaces the old text status).
fn render_meta(ui: &mut egui::Ui, item: &ChatItem, tick: TickVisual) {
    let meta_color = if item.delivery == Delivery::Failed {
        theme::ERR
    } else {
        theme::SUBTLE
    };
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format_meta(item))
                .size(11.0)
                .color(meta_color),
        );
        match tick {
            TickVisual::None => {}
            TickVisual::Sending => {
                ui.add(egui::Spinner::new().size(9.0));
            }
            TickVisual::Sent(progress) => paint_check(ui, progress, meta_color),
            TickVisual::Failed(progress) => paint_error(ui, progress),
        }
    });
}

/// A checkmark that draws itself on `Delivery::Sent`.
fn paint_check(ui: &mut egui::Ui, progress: f32, color: Color32) {
    if progress <= 0.0 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    let p0 = rect.min + egui::vec2(1.0, 6.0);
    let p1 = rect.min + egui::vec2(4.5, 9.5);
    let p2 = rect.min + egui::vec2(11.0, 2.0);
    let l1 = (p1 - p0).length();
    let l2 = (p2 - p1).length();
    let drawn = progress.clamp(0.0, 1.0) * (l1 + l2);
    let stroke = Stroke::new(1.6, color);
    if drawn <= l1 {
        let t = drawn / l1.max(0.001);
        ui.painter().line_segment([p0, p0 + (p1 - p0) * t], stroke);
    } else {
        ui.painter().line_segment([p0, p1], stroke);
        let t = ((drawn - l1) / l2.max(0.001)).min(1.0);
        ui.painter().line_segment([p1, p1 + (p2 - p1) * t], stroke);
    }
}

/// An error icon with a short shake on `Delivery::Failed`.
fn paint_error(ui: &mut egui::Ui, progress: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    let shake = if progress < 1.0 {
        (progress * 30.0).sin() * 2.0 * (1.0 - progress)
    } else {
        0.0
    };
    let center = rect.center() + egui::vec2(shake, 0.0);
    let color = theme::ERR;
    ui.painter()
        .circle_stroke(center, 5.0, Stroke::new(1.4, color));
    ui.painter().line_segment(
        [
            center + egui::vec2(0.0, -2.6),
            center + egui::vec2(0.0, 0.8),
        ],
        Stroke::new(1.4, color),
    );
    ui.painter()
        .circle_filled(center + egui::vec2(0.0, 2.8), 0.8, color);
}

fn format_meta(item: &ChatItem) -> String {
    let who = if item.mine { "You" } else { "Peer" };
    let time = item
        .local_time()
        .map_or_else(|| "—".into(), |time| time.format("%H:%M").to_string());
    // Delivery is shown as an animated icon by `render_meta`, not as text.
    format!("{who} · {time}")
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).strong().color(theme::SUBTLE));
}

fn status_dot(
    ui: &mut egui::Ui,
    color: Color32,
    conn: Option<ConnState>,
    pop: f32,
    reduce_motion: bool,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
    let center = rect.center();
    let live = matches!(conn, Some(ConnState::DirectUdp | ConnState::Relayed));
    if live {
        // Soft glow while the peer path is live.
        ui.painter()
            .circle_filled(center, 7.0, color.gamma_multiply(0.22));
    }
    // One-shot scale pop when the connection becomes live.
    let scale = if pop < 1.0 {
        1.0 + 0.35 * (std::f32::consts::PI * pop).sin()
    } else {
        1.0
    };
    ui.painter().circle_filled(center, 4.0 * scale, color);
    // Pulse ring while bootstrapping.
    if conn == Some(ConnState::Bootstrapping) && !reduce_motion {
        let time = ui.ctx().input(|i| i.time) as f32;
        let phase = (time * 1.1) % 1.0;
        let ring = color.gamma_multiply(0.5 * (1.0 - phase));
        ui.painter()
            .circle_stroke(center, 4.0 + 6.0 * phase, Stroke::new(1.2, ring));
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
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
    let img = ColorImage::new([dim, dim], pixels);
    Some(ctx.load_texture("invite-qr", img, TextureOptions::NEAREST))
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    // Reuse a valid saved session; otherwise ask before opening the browser so
    // launching from the app menu never forces a browser sign-in.
    let account = match chat_auth::saved_account() {
        Ok(Some(account)) => Some(account),
        _ => {
            let choice = rfd::MessageDialog::new()
                .set_title("Tailglass Chat")
                .set_description(
                    "Sign in to sync contacts and presence? You can also continue as a guest.",
                )
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if choice == rfd::MessageDialogResult::Yes {
                match chat_auth::sign_in() {
                    Ok(account) => Some(account),
                    Err(err) => {
                        rfd::MessageDialog::new()
                            .set_title("Tailglass sign-in")
                            .set_description(err.to_string())
                            .set_level(rfd::MessageLevel::Error)
                            .show();
                        None
                    }
                }
            } else {
                None
            }
        }
    };

    let handle = account
        .as_ref()
        .map(|account| account.handle.clone())
        .unwrap_or_else(|| "guest".to_string());
    let initial_invite = std::env::args()
        .skip(1)
        .find(|a| a.starts_with("tc") || a.contains("#invite="));

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        multisampling: 0,
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Tailglass Chat · @{handle}"))
            .with_inner_size([1020.0, 680.0])
            .with_min_inner_size([640.0, 440.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Tailglass Chat",
        options,
        Box::new(move |cc| Ok(Box::new(TailglassApp::new(cc, initial_invite, account)?))),
    )
}
