//! Tailglass Chat — a rust-glass desktop client for Tailcatchat.
//!
//! The UI is intentionally thin: it renders immutable snapshots from
//! `chat-core` and turns user actions into commands. All networking, protocol,
//! and state live in the core.

mod audio;
mod qr;
mod settings;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chat_core::events::{ChatItem, ConnState, Delivery, FileItem, ItemKind, Snapshot, VoiceItem};
use chat_core::session::{Session, SessionConfig};
use chat_core::tailcat_transport::{TailcatConfig, TailcatTransport};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use settings::Settings;

// ---- Palette (dark-first, Linear-inspired, one accent) ---------------------

const BG: Color = Color::hex(0x0E0F12);
const ACCENT: Color = Color::hex(0x6E8BFF);
const OK: Color = Color::hex(0x3FB950);
const WARN: Color = Color::hex(0xD29922);
const ERR: Color = Color::hex(0xF85149);
const INFO: Color = Color::hex(0x58A6FF);
const MUTED: Color = Color::hex(0x8B949E);

const SIDEBAR_W: f32 = 268.0;
const GAP: f32 = 12.0;

pub struct ChatApp {
    session: Session,
    composer: String,
    invite_input: String,
    show_qr: bool,
    show_invite_sheet: bool,
    qr_image: Option<ImageId>,
    qr_for: Option<String>,
    thumb_images: std::collections::HashMap<u64, ImageId>,
    players: std::collections::HashMap<u64, audio::Player>,
    playing: Option<u64>,
    recorder: Option<audio::Recorder>,
    recording: bool,
    record_started: Option<Instant>,
    enter_press_at: Option<Instant>,
    last_peer: bool,
    waker_installed: bool,
    notify: bool,
    show_settings: bool,
    settings: Settings,
}

impl ChatApp {
    fn new(initial_invite: Option<String>) -> Self {
        let settings = Settings::load();
        let derp = if settings.derp_map_url.trim().is_empty() {
            None
        } else {
            Some(settings.derp_map_url.clone())
        };
        let key = match chat_core::identity::load_or_create_key(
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
        let mut cfg = SessionConfig::default();
        cfg.downloads_dir = settings.downloads_dir.clone();
        let session = Session::new(transport, cfg);

        let app = Self {
            session,
            composer: String::new(),
            invite_input: String::new(),
            show_qr: false,
            show_invite_sheet: false,
            qr_image: None,
            qr_for: None,
            thumb_images: std::collections::HashMap::new(),
            players: std::collections::HashMap::new(),
            playing: None,
            recorder: None,
            recording: false,
            record_started: None,
            enter_press_at: None,
            last_peer: false,
            waker_installed: false,
            notify: settings.notifications,
            show_settings: false,
            settings,
        };

        app.session.listen();
        if let Some(inv) = initial_invite {
            let _ = app.session.join(&inv);
        }
        app
    }

    fn snapshot(&self) -> Arc<Snapshot> {
        self.session.snapshot()
    }

    fn sync_images(&mut self, ctx: &mut Context, snap: &Snapshot) {
        for item in snap.items.iter() {
            if let ItemKind::File(f) = &item.kind {
                if let Some(thumb) = &f.thumb {
                    if !self.thumb_images.contains_key(&item.id) {
                        let id =
                            ctx.add_image(thumb.width, thumb.height, thumb.rgba.as_ref().clone());
                        self.thumb_images.insert(item.id, id);
                    }
                }
            }
        }
    }

    fn drain_core_events(&mut self) {
        for ev in self.session.drain_events() {
            if let chat_core::events::Event::Notify { title, body } = ev {
                if self.notify {
                    send_notification(&title, &body);
                }
            }
        }
    }

    // ---- Background --------------------------------------------------------

    fn background(&self, ctx: &mut Context) {
        let screen = ctx.screen;
        ctx.background().fill(screen, 0.0, BG);
        let glow = Rect::from_center_size(
            vec2(screen.max.x * 0.82, screen.min.y + screen.height() * 0.22),
            vec2(screen.width() * 0.7, screen.height() * 0.7),
        );
        ctx.background().gradient(
            glow,
            Corner::Radius(400.0),
            Color::hex(0x1B2A4A),
            Color::TRANSPARENT,
            vec2(0.4, 0.6),
        );
        let glow2 = Rect::from_center_size(
            vec2(screen.min.x + screen.width() * 0.1, screen.max.y),
            vec2(screen.width() * 0.6, screen.height() * 0.6),
        );
        ctx.background().gradient(
            glow2,
            Corner::Radius(400.0),
            Color::hex(0x241B3A),
            Color::TRANSPARENT,
            vec2(0.5, 0.2),
        );
    }

    // ---- Sidebar -----------------------------------------------------------

    fn sidebar(&mut self, ctx: &mut Context, snap: &Snapshot, area: Rect) {
        let mut want_qr = false;
        let mut want_sheet = false;
        let mut do_join = false;
        let mut copy_invite = false;
        let mut want_settings = false;
        Panel::new("sidebar", area).padding(16.0).show(ctx, |ui| {
            ui.styled_text(
                "Tailglass",
                TextStyle::new(19.0).weight(Weight::Bold),
                Color::WHITE,
            );
            ui.caption("Encrypted · serverless chat");
            ui.space(14.0);

            let label = if snap.listening {
                format!("Room · {}", nonempty(&snap.local_label, "starting…"))
            } else {
                "Not listening".to_owned()
            };
            ui.styled_text(
                &label,
                TextStyle::new(13.0).weight(Weight::Semibold),
                Color::WHITE,
            );
            ui.space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Copy invite").clicked() {
                    copy_invite = true;
                }
                if ui.button("QR").clicked() {
                    want_qr = true;
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Room details").clicked() {
                    want_sheet = true;
                }
                if ui.button("Settings").clicked() {
                    want_settings = true;
                }
            });

            ui.space(16.0);
            ui.separator();
            ui.space(12.0);

            ui.caption("PEER");
            ui.space(6.0);
            match &snap.peer {
                Some(peer) => {
                    ui.styled_text(
                        &peer.label,
                        TextStyle::new(14.0).weight(Weight::Semibold),
                        Color::WHITE,
                    );
                    ui.space(4.0);
                    status_badge(ui, peer.state, peer.latency_ms);
                }
                None => {
                    ui.secondary("No peer yet. Share your invite, or paste one below.");
                }
            }

            ui.space(16.0);
            ui.separator();
            ui.space(12.0);
            ui.caption("JOIN A ROOM");
            ui.space(6.0);
            ui.text_edit(&mut self.invite_input, "Paste tc… or invite URL");
            ui.space(6.0);
            if ui.prominent_button("Join").clicked() {
                do_join = true;
            }

            let h = ui.available_height();
            if h > 28.0 {
                ui.space(h - 28.0);
            }
            ui.caption("Addresses are secret bearer tokens.");
        });

        if copy_invite {
            if let Some(url) = &snap.invite_url {
                ctx.copy_text(url.clone());
                ctx.toast(Some(Icon::Check), "Invite copied");
            }
        }
        if do_join {
            match self.session.join(&self.invite_input) {
                Ok(()) => {
                    ctx.toast(Some(Icon::Link), "Connecting…");
                    self.invite_input.clear();
                }
                Err(e) => ctx.toast(Some(Icon::Warning), format!("Invalid invite: {e}")),
            }
        }
        self.show_qr |= want_qr;
        self.show_invite_sheet |= want_sheet;
        self.show_settings |= want_settings;
    }

    // ---- Conversation ------------------------------------------------------

    fn conversation(&mut self, ctx: &mut Context, snap: &Snapshot, area: Rect) {
        let composer_h = 92.0;
        let list = Rect {
            min: area.min,
            max: vec2(area.max.x, area.max.y - composer_h - GAP),
        };
        self.timeline(ctx, snap, list);
        let composer = Rect {
            min: vec2(area.min.x, area.max.y - composer_h),
            max: area.max,
        };
        self.composer(ctx, snap, composer);
    }

    fn timeline(&mut self, ctx: &mut Context, snap: &Snapshot, area: Rect) {
        let items = snap.items.clone();
        let mut play_request: Option<(u64, VoiceItem)> = None;
        let mut save_request: Option<u64> = None;
        let thumbs = self.thumb_images.clone();
        let playing = self.playing;
        let progress = |id: u64| self.voice_progress(id);

        region(ctx, "timeline", area, |ui| {
            if items.is_empty() {
                ui.space(48.0);
                ui.horizontal_centered(|ui| {
                    ui.styled_text(
                        "No messages yet",
                        TextStyle::new(22.0).weight(Weight::Semibold),
                        Color::WHITE,
                    );
                });
                ui.space(8.0);
                ui.horizontal_centered(|ui| {
                    if snap.peer.is_some() {
                        ui.secondary("Say hello below — or hold Enter in an empty composer to record a voice note.");
                    } else {
                        ui.secondary("Copy your invite and send it to a friend, or paste their invite to join.");
                    }
                });
                return;
            }
            ScrollArea::new()
                .id("messages")
                .fade(16.0, 16.0)
                .insets(8.0, 14.0)
                .show(ui, |ui| {
                    for item in items.iter() {
                        match &item.kind {
                            ItemKind::System(text) => {
                                ui.horizontal_centered(|ui| ui.caption(text));
                            }
                            ItemKind::Text(text) => text_bubble(ui, item, text),
                            ItemKind::File(f) => {
                                if file_bubble(ui, item, f, thumbs.get(&item.id).copied()) {
                                    save_request = Some(item.id);
                                }
                            }
                            ItemKind::Voice(v) => {
                                if voice_bubble(
                                    ui,
                                    item,
                                    v,
                                    playing == Some(item.id),
                                    progress(item.id),
                                ) {
                                    play_request = Some((item.id, v.clone()));
                                }
                            }
                        }
                        ui.space(10.0);
                    }
                });
        });

        if let Some((id, v)) = play_request {
            self.toggle_voice(id, &v);
        }
        if let Some(id) = save_request {
            self.session.save_file(id);
        }
    }

    fn voice_progress(&self, id: u64) -> f32 {
        self.players
            .get(&id)
            .map(|p| (p.position() / p.duration().max(0.001)).clamp(0.0, 1.0))
            .unwrap_or(0.0)
    }

    fn toggle_voice(&mut self, id: u64, v: &VoiceItem) {
        if self.playing == Some(id) {
            if let Some(p) = self.players.get(&id) {
                p.toggle();
                if !p.is_playing() {
                    self.playing = None;
                }
            }
            return;
        }
        for p in self.players.values() {
            p.pause();
        }
        if !self.players.contains_key(&id) {
            let pcm = v
                .pcm
                .as_ref()
                .map(|p| p.as_ref().clone())
                .or_else(|| chat_core::voice::decode_opus_to_pcm(&v.data));
            match pcm.map(audio::Player::new) {
                Some(Ok(p)) => {
                    self.players.insert(id, p);
                }
                Some(Err(e)) => {
                    tracing::warn!("playback unavailable: {e}");
                    return;
                }
                None => return,
            }
        }
        if let Some(p) = self.players.get(&id) {
            p.seek(0.0);
            p.play();
            self.playing = Some(id);
        }
    }

    // ---- Composer ----------------------------------------------------------

    fn composer(&mut self, ctx: &mut Context, snap: &Snapshot, area: Rect) {
        let can_send = snap.peer.is_some();
        let mut send = false;
        let mut attach = false;
        let mut mic = false;
        // Snapshot input state before borrowing `ctx` inside the closure.
        let shift_held = ctx.input.modifiers.shift;
        let enter_pressed = ctx.input.take_key(Key::Enter);

        {
            Panel::new("composer", area).padding(12.0).show(ctx, |ui| {
                if self.recording {
                    let secs = self
                        .record_started
                        .map(|t| t.elapsed().as_secs_f32())
                        .unwrap_or(0.0);
                    ui.horizontal_centered(|ui| {
                        ui.styled_text(
                            &format!("Recording… {:.1}s — click the mic to stop and send", secs),
                            TextStyle::new(13.0).weight(Weight::Semibold),
                            ERR,
                        );
                    });
                }
                ui.horizontal_centered(|ui| {
                    if ui
                        .icon_button(if self.recording {
                            Icon::Pause
                        } else {
                            Icon::Volume
                        })
                        .clicked()
                    {
                        mic = true;
                    }
                    if ui.icon_button(Icon::Folder).clicked() {
                        attach = true;
                    }
                    let resp = ui.add_enabled(can_send, |ui| {
                        ui.add(TextEdit::new(&mut self.composer).hint(if can_send {
                            "Message · Enter sends · Shift+Enter newline"
                        } else {
                            "Waiting for a peer…"
                        }))
                    });
                    if ui.prominent_button("Send").clicked() {
                        send = true;
                    }
                    if resp.focused && !shift_held && enter_pressed {
                        send = true;
                    }
                });
            });
        }

        if mic {
            self.toggle_recording();
        }
        if attach {
            if let Some(path) = pick_file() {
                self.session.send_file(path);
            }
        }
        if send && can_send && !self.composer.trim().is_empty() {
            self.session.send_text(self.composer.clone());
            self.composer.clear();
        }
    }

    fn toggle_recording(&mut self) {
        if self.recording {
            self.stop_recording_and_send();
            return;
        }
        match audio::Recorder::new() {
            Ok(rec) => {
                rec.start();
                self.recorder = Some(rec);
                self.recording = true;
                self.record_started = Some(Instant::now());
            }
            Err(e) => tracing::warn!("microphone unavailable: {e}"),
        }
    }

    fn stop_recording_and_send(&mut self) {
        if let Some(mut rec) = self.recorder.take() {
            let pcm = rec.stop();
            rec.close();
            self.recording = false;
            let started = self.record_started.take();
            if pcm.len() > 4800 {
                let secs = started
                    .map(|t| t.elapsed().as_secs().max(1) as u32)
                    .unwrap_or(1);
                match chat_core::voice::voice_from_pcm(&pcm, secs) {
                    Ok(item) => self.session.send_voice(item),
                    Err(e) => tracing::warn!("encode failed: {e}"),
                }
            }
        }
    }

    // ---- Modals ------------------------------------------------------------

    fn modals(&mut self, ctx: &mut Context, snap: &Snapshot) {
        // QR modal.
        let mut open = self.show_qr;
        let invite = snap.invite_url.clone();
        let qr_image = &mut self.qr_image;
        let qr_for = &mut self.qr_for;
        let mut close_qr = false;
        modal(ctx, Id::new("qr"), &mut open, 340.0, |ui| {
            ui.heading("Scan to join");
            ui.space(8.0);
            if let Some(url) = &invite {
                if qr_for.as_deref() != Some(url.as_str()) {
                    if let Some((w, h, rgba)) = qr::render_qr(url, 6) {
                        if let Some(old) = qr_image.take() {
                            ui.ctx.remove_image(old);
                        }
                        *qr_image = Some(ui.ctx.add_image(w, h, rgba));
                        *qr_for = Some(url.clone());
                    }
                }
                if let Some(img) = *qr_image {
                    ui.horizontal_centered(|ui| {
                        ui.image(img, vec2(256.0, 256.0), Corner::Radius(12.0));
                    });
                }
                ui.space(8.0);
                ui.caption("Open tailcatchat on your phone and scan. Treat this as a secret.");
            } else {
                ui.secondary("Start listening first.");
            }
            ui.space(12.0);
            if ui.button("Close").clicked() {
                close_qr = true;
            }
        });
        if close_qr {
            open = false;
        }
        self.show_qr = open;

        // Raw address / invite sheet.
        let mut open = self.show_invite_sheet;
        let addr = snap.local_addr.clone();
        let url = snap.invite_url.clone();
        let mut copy_addr: Option<String> = None;
        let mut copy_url: Option<String> = None;
        let mut close_sheet = false;
        modal(ctx, Id::new("invite"), &mut open, 440.0, |ui| {
            ui.heading("Room details");
            ui.space(6.0);
            ui.caption("Raw address (secret)");
            if let Some(a) = &addr {
                let mut a = a.clone();
                ui.add_enabled(false, |ui| ui.text_edit(&mut a, ""));
                if ui.button("Copy raw address").clicked() {
                    copy_addr = Some(a);
                }
            } else {
                ui.secondary("Not listening yet.");
            }
            ui.space(10.0);
            ui.caption("Full invite URL");
            if let Some(u) = &url {
                let mut u = u.clone();
                ui.add_enabled(false, |ui| ui.text_edit(&mut u, ""));
                if ui.button("Copy invite URL").clicked() {
                    copy_url = Some(u);
                }
            }
            ui.space(12.0);
            if ui.button("Close").clicked() {
                close_sheet = true;
            }
        });
        if close_sheet {
            open = false;
        }
        self.show_invite_sheet = open;
        if let Some(a) = copy_addr {
            ctx.copy_text(a);
            ctx.toast(Some(Icon::Check), "Address copied");
        }
        if let Some(u) = copy_url {
            ctx.copy_text(u);
            ctx.toast(Some(Icon::Check), "Invite copied");
        }
    }

    fn settings_modal(&mut self, ctx: &mut Context) {
        let mut open = self.show_settings;
        let mut changed = false;
        let mut close = false;
        let before = self.settings.clone();
        modal(ctx, Id::new("settings"), &mut open, 480.0, |ui| {
            ui.heading("Settings");
            ui.space(10.0);

            ui.styled_text(
                "General",
                TextStyle::new(12.5).weight(Weight::Semibold),
                Color::WHITE,
            );
            ui.space(4.0);
            ui.caption("Display name");
            ui.text_edit(&mut self.settings.display_name, "Optional local label");
            ui.space(6.0);
            ui.toggle(
                &mut self.settings.enter_to_send,
                "Press Enter to send (Shift+Enter for newline)",
            );
            ui.toggle(
                &mut self.settings.notifications,
                "Desktop notifications when unfocused",
            );
            ui.toggle(
                &mut self.settings.autoplay_voice,
                "Auto-play received voice notes",
            );
            ui.space(12.0);

            ui.styled_text(
                "Identity & Storage",
                TextStyle::new(12.5).weight(Weight::Semibold),
                Color::WHITE,
            );
            ui.space(4.0);
            ui.toggle(
                &mut self.settings.persist_identity,
                "Persist identity key across launches",
            );
            ui.space(6.0);
            ui.caption("Downloads folder");
            let mut dl = self.settings.downloads_dir.display().to_string();
            if ui.text_edit(&mut dl, "~/Downloads").changed() {
                self.settings.downloads_dir = std::path::PathBuf::from(dl);
            }
            ui.space(12.0);

            ui.styled_text(
                "Network",
                TextStyle::new(12.5).weight(Weight::Semibold),
                Color::WHITE,
            );
            ui.space(4.0);
            ui.caption("Custom DERP map URL (blank = default public relays)");
            ui.text_edit(&mut self.settings.derp_map_url, "https://…/derpmap.json");
            ui.caption("Changing the DERP map or identity mode applies on next launch.");
            ui.space(14.0);

            ui.horizontal(|ui| {
                if ui.prominent_button("Save").clicked() {
                    changed = true;
                    close = true;
                }
                if ui.button("Reset defaults").clicked() {
                    self.settings = Settings::default();
                    changed = true;
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
            ui.space(6.0);
            ui.caption("Stored at ~/.config/tailglass-chat/settings.json (0600).");
        });
        if changed {
            self.settings.save();
            self.notify = self.settings.notifications;
        } else if close && self.settings.notifications != before.notifications {
            self.notify = self.settings.notifications;
        }
        if close {
            open = false;
        }
        self.show_settings = open;
    }

    fn banner(&mut self, ctx: &mut Context, snap: &Snapshot) {
        if let Some(msg) = &snap.banner {
            let r = Rect::from_min_size(vec2(GAP + SIDEBAR_W + GAP, GAP), vec2(340.0, 34.0));
            Panel::new("banner", r)
                .padding(10.0)
                .order(Order::Bar)
                .show(ctx, |ui| {
                    ui.styled_text(
                        msg,
                        TextStyle::new(12.5).weight(Weight::Medium),
                        Color::WHITE,
                    );
                });
        }
    }

    fn poll_enter_ptt(&mut self, ctx: &mut Context) {
        let empty = self.composer.trim().is_empty();
        let pressed = ctx.input.take_key(Key::Enter);
        let has_peer = self.last_peer;

        if pressed && empty && has_peer && !self.recording {
            match self.enter_press_at {
                None => {
                    self.enter_press_at = Some(Instant::now());
                    ctx.request_repaint_after(Duration::from_millis(110));
                }
                Some(_) => self.enter_press_at = None,
            }
        }
        if let Some(t0) = self.enter_press_at {
            if t0.elapsed() >= Duration::from_millis(100) {
                self.toggle_recording();
                self.enter_press_at = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(110));
            }
        }
    }
}

impl App for ChatApp {
    fn setup(&mut self, ctx: &mut Context) {
        ctx.theme.dark = true;
        ctx.theme.accent = ACCENT;
    }

    fn update(&mut self, ctx: &mut Context, _info: &FrameInfo) {
        if !self.waker_installed {
            if let Some(w) = ctx.waker() {
                self.session.set_waker(Arc::new(move || w.wake()));
                self.waker_installed = true;
            }
        }
        self.drain_core_events();
        let snap = self.snapshot();
        self.last_peer = snap.peer.is_some();
        self.sync_images(ctx, &snap);
        self.poll_enter_ptt(ctx);

        self.background(ctx);

        let screen = ctx.screen;
        let side =
            Rect::from_min_size(vec2(GAP, GAP), vec2(SIDEBAR_W, screen.height() - GAP * 2.0));
        let main = Rect {
            min: vec2(side.max.x + GAP, GAP),
            max: vec2(screen.max.x - GAP, screen.max.y - GAP),
        };

        self.sidebar(ctx, &snap, side);
        self.conversation(ctx, &snap, main);
        self.banner(ctx, &snap);
        self.modals(ctx, &snap);
        self.settings_modal(ctx);

        if self.recording || self.playing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        self.session.shutdown();
        true
    }

    fn file_dropped(&mut self, _ctx: &mut Context, path: &std::path::Path) {
        self.session.send_file(path.to_path_buf());
    }
}

// ---- Bubbles (free functions) ----------------------------------------------

fn text_bubble(ui: &mut Ui, item: &ChatItem, text: &str) {
    let mine = item.mine;
    let max_w = (ui.available_width() * 0.72).max(160.0);
    let layout = ui.layout_text(text, &TextStyle::new(14.5));
    let bubble_w = (layout.size.x + 28.0).min(max_w);
    let avail = ui.available();
    let x = if mine { avail.width() - bubble_w } else { 0.0 };
    let r = Rect::from_min_size(
        avail.min + vec2(x, 0.0),
        vec2(bubble_w, layout.size.y + 22.0),
    );
    ui.painter().fill(
        r,
        Corner::Radius(16.0),
        if mine { ACCENT } else { Color::hex(0x1E2128) },
    );
    ui.painter()
        .text(r.min + vec2(14.0, 11.0), &layout, Color::WHITE);
    ui.reserve(vec2(0.0, r.height() + 18.0));
    ui.caption(&format!(
        "{} · {} · {}",
        if mine { "You" } else { "Peer" },
        clock(item.timestamp),
        delivery_label(item)
    ));
}

fn file_bubble(ui: &mut Ui, item: &ChatItem, f: &FileItem, image: Option<ImageId>) -> bool {
    let mut save = false;
    ui.card(|ui| {
        if let Some(img) = image {
            let max_w = (ui.available_width() * 0.5).clamp(120.0, 320.0);
            let ratio = f
                .thumb
                .as_ref()
                .map(|t| t.height as f32 / t.width.max(1) as f32)
                .unwrap_or(0.75);
            let h = (max_w * ratio).clamp(80.0, 260.0);
            ui.image(img, vec2(max_w, h), Corner::Radius(10.0));
            ui.space(6.0);
        }
        ui.styled_text(
            &f.name,
            TextStyle::new(14.0).weight(Weight::Semibold),
            Color::WHITE,
        );
        ui.caption(&format!(
            "{} · {} · {}",
            human_size(f.size),
            f.mime,
            if item.mine { "sent" } else { "received" }
        ));
        if let Some(saved) = &f.saved_to {
            ui.caption(&format!("Saved: {}", saved.display()));
        } else if ui.button("Save").clicked() {
            save = true;
        }
    });
    save
}

fn voice_bubble(
    ui: &mut Ui,
    _item: &ChatItem,
    v: &VoiceItem,
    playing: bool,
    progress: f32,
) -> bool {
    let mut toggle = false;
    ui.card(|ui| {
        ui.horizontal_centered(|ui| {
            if ui
                .icon_button(if playing { Icon::Pause } else { Icon::Play })
                .clicked()
            {
                toggle = true;
            }
            ui.styled_text(
                &format!("Voice note · {}s", v.duration),
                TextStyle::new(14.0).weight(Weight::Medium),
                Color::WHITE,
            );
        });
        ui.progress(progress);
    });
    toggle
}

// ---- Helpers ---------------------------------------------------------------

fn nonempty<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.is_empty() { fallback } else { s }
}

fn human_size(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

fn clock(unix: i64) -> String {
    let secs = unix.rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

fn delivery_label(item: &ChatItem) -> &'static str {
    match item.delivery {
        Delivery::Sending => "sending…",
        Delivery::Sent => "sent",
        Delivery::Failed => "failed",
    }
}

fn status_badge(ui: &mut Ui, state: ConnState, latency: Option<u32>) {
    let (color, mut text) = match state {
        ConnState::DirectUdp => (OK, "Direct UDP".to_owned()),
        ConnState::Relayed => (WARN, "Relayed (DERP)".to_owned()),
        ConnState::Bootstrapping => (INFO, "Connecting…".to_owned()),
        ConnState::Error => (ERR, "Error".to_owned()),
        ConnState::Disconnected => (MUTED, "Disconnected".to_owned()),
    };
    if let Some(ms) = latency {
        if matches!(state, ConnState::DirectUdp | ConnState::Relayed) {
            text = format!("{text} · {ms} ms");
        }
    }
    ui.horizontal_centered(|ui| {
        let r = ui.allocate(vec2(9.0, 9.0));
        ui.painter().fill(r, Corner::Capsule, color);
        ui.styled_text(&text, TextStyle::new(12.5).weight(Weight::Semibold), color);
    });
}

fn pick_file() -> Option<PathBuf> {
    rfd::FileDialog::new().set_title("Send a file").pick_file()
}

fn send_notification(title: &str, body: &str) {
    let summary = title.to_owned();
    let body = body.to_owned();
    std::thread::spawn(move || {
        let _ = notify_rust::Notification::new()
            .summary(&summary)
            .body(&body)
            .appname("Tailglass Chat")
            .timeout(notify_rust::Timeout::Milliseconds(4000))
            .show();
    });
}

fn main() -> Result<(), String> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let initial_invite = parse_cli_invite();
    let app = ChatApp::new(initial_invite);
    let options = Options {
        title: "Tailglass Chat".into(),
        size: (1080.0, 720.0),
        min_size: (760.0, 500.0),
        ..Default::default()
    };
    run(options, app)
}

fn parse_cli_invite() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--invite" || a == "-i" {
            return args.next();
        }
        if let Some(rest) = a.strip_prefix("--invite=") {
            return Some(rest.to_owned());
        }
        if a.starts_with("tc") || a.contains("#invite=") {
            return Some(a);
        }
    }
    None
}
