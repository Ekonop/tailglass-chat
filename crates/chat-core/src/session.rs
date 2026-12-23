//! Session manager: identity, listener, peer handshake, send/receive, and
//! connection-state tracking. Runs on a background `tokio` runtime and never
//! blocks the caller.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::events::{
    ChatItem, ConnState, Delivery, Event, FileItem, ItemKind, Peer, Snapshot, ThumbImage,
    VoiceItem, Waker,
};
use crate::files::{SafeName, detect_mime, is_image};
use crate::image::{ImageLimits, thumbnail};
use crate::invite::{TcAddress, default_invite_url, parse_invite};
use crate::transport::{Incoming, PathKind, Transport};
use crate::wire::{self, Limits, Meta};

/// Hard cap on a single inbound stream we will read into memory.
const MAX_STREAM: usize = 128 * 1024 * 1024;

/// Configuration for a session.
#[derive(Clone)]
pub struct SessionConfig {
    pub limits: Limits,
    pub image_limits: ImageLimits,
    /// Downloads directory for saved files.
    pub downloads_dir: PathBuf,
    /// Whether the window is currently focused (affects notifications).
    pub focused: Arc<std::sync::atomic::AtomicBool>,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            image_limits: ImageLimits::default(),
            downloads_dir: default_downloads(),
            focused: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }
    }
}

fn default_downloads() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_DOWNLOAD_DIR") {
        return PathBuf::from(x);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Downloads");
    }
    PathBuf::from(".")
}

/// Commands the UI sends to the runtime.
enum Command {
    Listen,
    Join(String),
    SendText(String),
    SendFile(PathBuf),
    SendVoice(VoiceItem),
    SendTyping(bool),
    SendDone {
        id: u64,
        addr: String,
        label: &'static str,
        result: Result<(), String>,
    },
    SaveFile {
        id: u64,
    },
    Retry(u64),
    LeaveRoom,
    NewRoom,
    AcceptPeer,
    DeclinePeer,
    SetFocused(bool),
    TypingExpired,
    Shutdown,
}

struct CoreState {
    local_addr: Option<String>,
    invite_url: Option<String>,
    listening: bool,
    peer: Option<Peer>,
    peer_addr: Option<String>,
    /// A peer switch awaiting user confirmation (None = no pending request).
    pending_peer_addr: Option<String>,
    items: Vec<ChatItem>,
    banner: Option<String>,
    unread: u32,
    next_id: u64,
    /// When the peer's typing indicator expires (None = not typing).
    typing_until: Option<std::time::Instant>,
}

impl Default for CoreState {
    fn default() -> Self {
        Self {
            local_addr: None,
            invite_url: None,
            listening: false,
            peer: None,
            peer_addr: None,
            pending_peer_addr: None,
            items: Vec::new(),
            banner: None,
            unread: 0,
            next_id: 1,
            typing_until: None,
        }
    }
}

impl CoreState {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            local_label: self
                .local_addr
                .as_deref()
                .and_then(|a| TcAddress::parse(a).ok())
                .map(|a| a.masked())
                .unwrap_or_default(),
            local_addr: self.local_addr.clone(),
            invite_url: self.invite_url.clone(),
            listening: self.listening,
            peer: self.peer.clone(),
            pending_peer: self.pending_peer_addr.as_deref().map(|addr| Peer {
                label: mask(addr),
                state: ConnState::Bootstrapping,
                latency_ms: None,
            }),
            items: Arc::new(self.items.clone()),
            banner: self.banner.clone(),
            unread: self.unread,
            peer_typing: self
                .typing_until
                .is_some_and(|until| until > std::time::Instant::now()),
        }
    }
}

/// The UI-facing session handle.
pub struct Session {
    runtime: Option<tokio::runtime::Runtime>,
    cmd_tx: mpsc::UnboundedSender<Command>,
    latest: Arc<Mutex<Arc<Snapshot>>>,
    events: Arc<Mutex<Vec<Event>>>,
    waker: Waker,
    focused: Arc<std::sync::atomic::AtomicBool>,
    downloads_dir: PathBuf,
}

impl Session {
    /// Creates a session with the given transport and configuration.
    pub fn new(transport: Arc<dyn Transport>, config: SessionConfig) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("chat-core")
            .build()
            .expect("build tokio runtime");

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (incoming_tx, incoming_rx) = mpsc::channel(32);
        let latest = Arc::new(Mutex::new(Arc::new(Snapshot::default())));
        let events = Arc::new(Mutex::new(Vec::new()));
        let waker = Waker::default();
        let focused = config.focused.clone();
        let downloads_dir = config.downloads_dir.clone();

        let driver = Driver {
            transport,
            config,
            state: CoreState::default(),
            latest: latest.clone(),
            events: events.clone(),
            waker: waker.clone(),
            cmd_tx: cmd_tx.clone(),
            incoming_tx,
            downloads_dir: downloads_dir.clone(),
        };
        runtime.spawn(driver.run(cmd_rx, incoming_rx));

        Self {
            runtime: Some(runtime),
            cmd_tx,
            latest,
            events,
            waker,
            focused,
            downloads_dir,
        }
    }

    /// The latest snapshot for rendering.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.latest.lock().unwrap().clone()
    }

    /// Drains queued events (notifications).
    pub fn drain_events(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    /// Replaces the waker callback in place so the background driver wakes the UI.
    pub fn set_waker(&mut self, cb: Arc<dyn Fn() + Send + Sync>) {
        self.waker.set_callback(cb);
    }

    /// The waker, so the UI can query `take()`.
    pub fn waker(&self) -> &Waker {
        &self.waker
    }

    pub fn downloads_dir(&self) -> &PathBuf {
        &self.downloads_dir
    }

    /// Starts the local listener.
    pub fn listen(&self) {
        let _ = self.cmd_tx.send(Command::Listen);
    }

    /// Joins a room from a raw `tc…` address or a `#invite=` URL.
    pub fn join(&self, input: &str) -> Result<(), String> {
        let addr = parse_invite(input).map_err(|e| e.to_string())?;
        let _ = self.cmd_tx.send(Command::Join(addr.as_str().to_owned()));
        Ok(())
    }

    /// Sends a text message to the active peer.
    pub fn send_text(&self, text: String) {
        if !text.trim().is_empty() {
            let _ = self.cmd_tx.send(Command::SendText(text));
        }
    }

    /// Sends a file to the active peer.
    pub fn send_file(&self, path: PathBuf) {
        let _ = self.cmd_tx.send(Command::SendFile(path));
    }

    /// Sends a voice note to the active peer.
    pub fn send_voice(&self, voice: VoiceItem) {
        let _ = self.cmd_tx.send(Command::SendVoice(voice));
    }

    /// Sends a typing indicator to the active peer (ephemeral, best-effort).
    pub fn send_typing(&self, typing: bool) {
        let _ = self.cmd_tx.send(Command::SendTyping(typing));
    }

    /// Saves a received file to the downloads directory.
    pub fn save_file(&self, id: u64) {
        let _ = self.cmd_tx.send(Command::SaveFile { id });
    }

    /// Retries a failed send (no-op unless the item's delivery is `Failed`).
    pub fn retry(&self, id: u64) {
        let _ = self.cmd_tx.send(Command::Retry(id));
    }

    /// Leaves the current room and stops listening.
    pub fn leave_room(&self) {
        let _ = self.cmd_tx.send(Command::LeaveRoom);
    }

    /// Leaves the current room and starts a fresh listener.
    pub fn new_room(&self) {
        let _ = self.cmd_tx.send(Command::NewRoom);
    }

    /// Accepts a pending peer-switch request.
    pub fn accept_peer(&self) {
        let _ = self.cmd_tx.send(Command::AcceptPeer);
    }

    /// Declines a pending peer-switch request.
    pub fn decline_peer(&self) {
        let _ = self.cmd_tx.send(Command::DeclinePeer);
    }

    /// Tells the core whether the window is focused (for notifications).
    pub fn set_focused(&self, focused: bool) {
        self.focused
            .store(focused, std::sync::atomic::Ordering::SeqCst);
        let _ = self.cmd_tx.send(Command::SetFocused(focused));
    }

    /// Tears down the session.
    pub fn shutdown(&mut self) {
        let _ = self.cmd_tx.send(Command::Shutdown);
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_secs(2));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.runtime.is_some() {
            self.shutdown();
        }
    }
}

struct Driver {
    transport: Arc<dyn Transport>,
    config: SessionConfig,
    state: CoreState,
    latest: Arc<Mutex<Arc<Snapshot>>>,
    events: Arc<Mutex<Vec<Event>>>,
    waker: Waker,
    cmd_tx: mpsc::UnboundedSender<Command>,
    incoming_tx: mpsc::Sender<Incoming>,
    downloads_dir: PathBuf,
}

impl Driver {
    fn publish(&self) {
        let snap = Arc::new(self.state.snapshot());
        *self.latest.lock().unwrap() = snap;
        self.waker.wake();
    }

    fn push_event(&self, e: Event) {
        self.events.lock().unwrap().push(e);
        self.waker.wake();
    }

    async fn run(
        mut self,
        mut cmd_rx: mpsc::UnboundedReceiver<Command>,
        mut incoming_rx: mpsc::Receiver<Incoming>,
    ) {
        let mut tick = tokio::time::interval(Duration::from_secs(3));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(Command::Listen) => self.do_listen().await,
                        Some(Command::Join(addr)) => self.do_join(&addr).await,
                        Some(Command::SendText(text)) => self.do_send_text(text),
                        Some(Command::SendFile(path)) => self.do_send_file(path).await,
                        Some(Command::SendVoice(voice)) => self.do_send_voice(voice),
                        Some(Command::SendTyping(typing)) => self.do_send_typing(typing),
                        Some(Command::TypingExpired) => {
                            if self
                                .state
                                .typing_until
                                .is_some_and(|until| until <= std::time::Instant::now())
                            {
                                self.state.typing_until = None;
                                self.publish();
                            }
                        }
                        Some(Command::SendDone {
                            id,
                            addr,
                            label,
                            result,
                        }) => self.handle_send_done(id, &addr, label, result),
                        Some(Command::SaveFile { id }) => self.do_save_file(id),
                        Some(Command::Retry(id)) => self.do_retry(id),
                        Some(Command::LeaveRoom) => self.do_leave_room(false).await,
                        Some(Command::NewRoom) => self.do_leave_room(true).await,
                        Some(Command::AcceptPeer) => self.do_accept_peer(),
                        Some(Command::DeclinePeer) => self.do_decline_peer(),
                        Some(Command::SetFocused(f)) => {
                            self.config.focused.store(f, std::sync::atomic::Ordering::SeqCst);
                            if f { self.state.unread = 0; self.publish(); }
                        }
                        Some(Command::Shutdown) | None => break,
                    }
                }
                incoming = incoming_rx.recv() => {
                    if let Some(inc) = incoming {
                        self.handle_incoming(inc).await;
                    }
                }
                _ = tick.tick() => {
                    self.refresh_path().await;
                }
            }
        }
        self.transport.close().await;
    }

    async fn handle_incoming(&mut self, inc: Incoming) {
        let inbound = read_inbound(inc, self.config.limits, self.config.image_limits).await;
        self.handle_inbound(inbound);
    }

    async fn do_listen(&mut self) {
        match self
            .transport
            .start_listener(self.incoming_tx.clone())
            .await
        {
            Ok(addr) => {
                self.state.local_addr = Some(addr.clone());
                self.state.listening = true;
                if let Ok(tc) = TcAddress::parse(&addr) {
                    self.state.invite_url = Some(default_invite_url(&tc));
                }
                self.state.banner = None;
                tracing::info!(addr = %mask(&addr), "listening");
                self.publish();
            }
            Err(e) => {
                self.state.banner = Some(format!("Could not start listener: {e}"));
                self.publish();
            }
        }
    }

    async fn do_join(&mut self, addr: &str) {
        if !self.state.listening {
            self.do_listen().await;
        }
        let our_addr = self.state.local_addr.clone().unwrap_or_default();
        self.state.peer_addr = Some(addr.to_owned());
        self.state.peer = Some(Peer {
            label: TcAddress::parse(addr)
                .map(|a| a.masked())
                .unwrap_or_else(|_| "peer".into()),
            state: ConnState::Bootstrapping,
            latency_ms: None,
        });
        self.state.banner = None;
        self.publish();

        match send_envelope(
            &self.transport,
            addr,
            &Meta::Hello { reply_to: our_addr },
            &[],
        )
        .await
        {
            Ok(()) => match self.transport.ping(addr).await {
                Ok(ms) => {
                    let path = self.transport.status(addr).await.path;
                    let state = match path {
                        PathKind::Direct => ConnState::DirectUdp,
                        PathKind::Relayed | PathKind::None => ConnState::Relayed,
                    };
                    self.set_peer_state(addr, state, Some(ms));
                }
                Err(e) => {
                    let already_live = matches!(
                        self.state.peer.as_ref().map(|p| p.state),
                        Some(ConnState::Relayed | ConnState::DirectUdp)
                    );
                    if !already_live {
                        self.state.banner = Some(format!("Peer unreachable: {e}"));
                        self.set_peer_state(addr, ConnState::Error, None);
                    }
                }
            },
            Err(e) => {
                let already_live = matches!(
                    self.state.peer.as_ref().map(|p| p.state),
                    Some(ConnState::Relayed | ConnState::DirectUdp)
                );
                if !already_live {
                    self.state.banner = Some(format!("Handshake failed: {e}"));
                    self.set_peer_state(addr, ConnState::Error, None);
                }
            }
        }
    }

    fn set_peer_state(&mut self, addr: &str, state: ConnState, latency: Option<u32>) {
        self.state.peer = Some(Peer {
            label: TcAddress::parse(addr)
                .map(|a| a.masked())
                .unwrap_or_else(|_| "peer".into()),
            state,
            latency_ms: latency,
        });
        self.publish();
    }

    async fn refresh_path(&mut self) {
        let Some(addr) = self.state.peer_addr.clone() else {
            return;
        };
        if !matches!(
            self.state.peer.as_ref().map(|p| p.state),
            Some(ConnState::Relayed) | Some(ConnState::DirectUdp)
        ) {
            return;
        }
        let st = self.transport.status(&addr).await;
        let new_state = match st.path {
            PathKind::Direct => ConnState::DirectUdp,
            PathKind::Relayed => ConnState::Relayed,
            PathKind::None => return, // keep current live state instead of flickering to Connecting
        };
        let changed = self.state.peer.as_ref().map(|p| p.state) != Some(new_state);
        if changed {
            self.set_peer_state(&addr, new_state, st.latency_ms);
        }
    }

    fn spawn_send(&self, id: u64, addr: String, label: &'static str, meta: Meta, payload: Vec<u8>) {
        let transport = self.transport.clone();
        let tx = self.cmd_tx.clone();
        tokio::spawn(async move {
            let res = send_envelope(&transport, &addr, &meta, &payload)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(Command::SendDone {
                id,
                addr,
                label,
                result: res,
            });
        });
    }

    fn handle_send_done(
        &mut self,
        id: u64,
        addr: &str,
        label: &'static str,
        result: Result<(), String>,
    ) {
        match result {
            Ok(()) => {
                self.set_delivery(id, Delivery::Sent, None);
                self.state.banner = None;
                let needs_promote = !matches!(
                    self.state.peer.as_ref().map(|p| p.state),
                    Some(ConnState::DirectUdp | ConnState::Relayed)
                );
                if needs_promote {
                    self.set_peer_state(addr, ConnState::Relayed, None);
                    return;
                }
            }
            Err(e) => {
                self.set_delivery(id, Delivery::Failed, Some(e.clone()));
                self.state.banner = Some(format!("{label} failed: {e}"));
                self.set_peer_state(addr, ConnState::Error, None);
                return;
            }
        }
        self.publish();
    }

    fn do_send_text(&mut self, text: String) {
        let Some(addr) = self.state.peer_addr.clone() else {
            self.state.banner = Some("No peer to send to".into());
            self.publish();
            return;
        };
        let id = self.new_item(true, ItemKind::Text(text.clone()), Delivery::Sending);
        self.publish();
        self.spawn_send(id, addr, "Send", Meta::Text, text.into_bytes());
    }

    async fn do_send_file(&mut self, path: PathBuf) {
        let Some(addr) = self.state.peer_addr.clone() else {
            self.state.banner = Some("No peer to send to".into());
            self.publish();
            return;
        };
        let data = match tokio::fs::read(&path).await {
            Ok(d) => d,
            Err(e) => {
                self.state.banner = Some(format!("Cannot read file: {e}"));
                self.publish();
                return;
            }
        };
        if data.len() > self.config.limits.max_file {
            self.state.banner = Some(format!(
                "File is {} bytes, over the {} byte limit",
                data.len(),
                self.config.limits.max_file
            ));
            self.publish();
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let mime = detect_mime(&name, data.get(..32).unwrap_or(&data));
        let thumb = make_thumb(&data, &mime, &self.config.image_limits);
        let item = FileItem {
            name: name.clone(),
            mime: mime.clone(),
            size: data.len() as u64,
            thumb,
            data: Arc::new(data.clone()),
            saved_to: None,
        };
        let id = self.new_item(true, ItemKind::File(item), Delivery::Sending);
        self.publish();
        let meta = Meta::File { name, mime };
        self.spawn_send(id, addr, "File send", meta, data);
    }

    fn do_send_voice(&mut self, voice: VoiceItem) {
        let Some(addr) = self.state.peer_addr.clone() else {
            self.state.banner = Some("No peer to send to".into());
            self.publish();
            return;
        };
        if voice.data.len() > self.config.limits.max_voice {
            self.state.banner = Some("Voice note is too large".into());
            self.publish();
            return;
        }
        let meta = Meta::Voice {
            mime: voice.mime.clone(),
            duration: voice.duration,
        };
        let data = voice.data.as_ref().clone();
        let id = self.new_item(true, ItemKind::Voice(voice), Delivery::Sending);
        self.publish();
        self.spawn_send(id, addr, "Voice send", meta, data);
    }

    fn do_send_typing(&mut self, typing: bool) {
        let Some(addr) = self.state.peer_addr.clone() else {
            return;
        };
        let transport = self.transport.clone();
        tokio::spawn(async move {
            // Best-effort: typing is ephemeral, so failures are swallowed.
            let _ = send_envelope(&transport, &addr, &Meta::Typing { typing }, &[]).await;
        });
    }

    fn do_save_file(&mut self, id: u64) {
        let Some(item) = self.state.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        let ItemKind::File(f) = &mut item.kind else {
            return;
        };
        let path = crate::files::unique_path(&self.downloads_dir, &f.name);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&path, f.data.as_slice()) {
            Ok(()) => {
                f.saved_to = Some(path.clone());
                self.state.banner = Some(format!("Saved to {}", path.display()));
            }
            Err(e) => self.state.banner = Some(format!("Save failed: {e}")),
        }
        self.publish();
    }

    fn do_retry(&mut self, id: u64) {
        let Some(addr) = self.state.peer_addr.clone() else {
            self.state.banner = Some("No peer to send to".into());
            self.publish();
            return;
        };
        let Some(item) = self.state.items.iter().find(|i| i.id == id) else {
            return;
        };
        if item.delivery != Delivery::Failed {
            return;
        }
        let (meta, payload) = match &item.kind {
            ItemKind::Text(text) => (Meta::Text, text.clone().into_bytes()),
            ItemKind::File(f) => (
                Meta::File {
                    name: f.name.clone(),
                    mime: f.mime.clone(),
                },
                f.data.as_ref().clone(),
            ),
            ItemKind::Voice(v) => (
                Meta::Voice {
                    mime: v.mime.clone(),
                    duration: v.duration,
                },
                v.data.as_ref().clone(),
            ),
            ItemKind::System(_) => return,
        };
        self.set_delivery(id, Delivery::Sending, None);
        self.publish();
        self.spawn_send(id, addr, "Retry", meta, payload);
    }

    async fn do_leave_room(&mut self, new_room: bool) {
        self.transport.close().await;
        self.state.local_addr = None;
        self.state.invite_url = None;
        self.state.listening = false;
        self.state.peer = None;
        self.state.peer_addr = None;
        self.state.pending_peer_addr = None;
        self.state.typing_until = None;
        self.state.banner = Some(
            if new_room {
                "Starting a new room…"
            } else {
                "Left room"
            }
            .into(),
        );
        self.publish();
        if new_room {
            self.do_listen().await;
        }
    }

    fn do_accept_peer(&mut self) {
        let Some(addr) = self.state.pending_peer_addr.take() else {
            return;
        };
        self.state.peer_addr = Some(addr.clone());
        let label = TcAddress::parse(&addr)
            .map(|a| a.masked())
            .unwrap_or_else(|_| "peer".into());
        let state = match self.state.peer.as_ref().map(|p| p.state) {
            Some(s @ (ConnState::DirectUdp | ConnState::Relayed)) => s,
            _ => ConnState::Relayed,
        };
        self.state.peer = Some(Peer {
            label,
            state,
            latency_ms: None,
        });
        self.state.banner = Some("Peer connected".into());
        self.publish();
    }

    fn do_decline_peer(&mut self) {
        let Some(addr) = self.state.pending_peer_addr.take() else {
            return;
        };
        self.state.banner = Some(format!("Ignored connection request from {}", mask(&addr)));
        self.publish();
    }

    fn new_item(&mut self, mine: bool, kind: ItemKind, delivery: Delivery) -> u64 {
        let id = self.state.next_id;
        self.state.next_id += 1;
        self.state.items.push(ChatItem {
            id,
            mine,
            kind,
            timestamp: now_unix(),
            delivery,
            error: None,
        });
        id
    }

    fn set_delivery(&mut self, id: u64, delivery: Delivery, error: Option<String>) {
        if let Some(item) = self.state.items.iter_mut().find(|i| i.id == id) {
            item.delivery = delivery;
            item.error = error;
        }
    }

    fn handle_inbound(&mut self, inbound: Inbound) {
        if !matches!(&inbound, Inbound::Control(_)) {
            // A real item means the peer stopped typing.
            self.state.typing_until = None;
        }
        match inbound {
            Inbound::Control(Meta::Hello { reply_to }) => {
                if TcAddress::parse(&reply_to).is_ok() {
                    let switching = self
                        .state
                        .peer_addr
                        .as_deref()
                        .is_some_and(|current| current != reply_to);
                    if switching {
                        // A different peer is asking to take over: ask the user
                        // instead of silently adopting it.
                        self.state.pending_peer_addr = Some(reply_to);
                        self.publish();
                        return;
                    }
                    self.state.peer_addr = Some(reply_to.clone());
                    let label = TcAddress::parse(&reply_to)
                        .map(|a| a.masked())
                        .unwrap_or_else(|_| "peer".into());
                    let state = match self.state.peer.as_ref().map(|p| p.state) {
                        Some(s @ (ConnState::DirectUdp | ConnState::Relayed)) => s,
                        _ => ConnState::Relayed,
                    };
                    self.state.peer = Some(Peer {
                        label,
                        state,
                        latency_ms: None,
                    });
                    self.state.banner = Some("Peer connected".into());
                    self.publish();
                }
            }
            Inbound::Control(Meta::Typing { typing }) => {
                self.state.typing_until = if typing {
                    Some(std::time::Instant::now() + Duration::from_secs(4))
                } else {
                    None
                };
                if typing {
                    let tx = self.cmd_tx.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(4)).await;
                        let _ = tx.send(Command::TypingExpired);
                    });
                }
                self.publish();
            }
            Inbound::Control(_) => {
                // RTC signaling is Phase 2; ignore for now.
            }
            Inbound::Text(text) => {
                self.new_item(false, ItemKind::Text(text), Delivery::Sent);
                self.state.unread += 1;
                if !matches!(
                    self.state.peer.as_ref().map(|p| p.state),
                    Some(ConnState::DirectUdp | ConnState::Relayed)
                ) && let Some(addr) = self.state.peer_addr.clone()
                {
                    self.state.banner = None;
                    self.set_peer_state(&addr, ConnState::Relayed, None);
                }
                self.publish();
                self.notify("New message");
            }
            Inbound::File { name, mime, data } => {
                let thumb = make_thumb(&data, &mime, &self.config.image_limits);
                let item = FileItem {
                    name: SafeName::new(&name).name,
                    mime,
                    size: data.len() as u64,
                    thumb,
                    data: Arc::new(data),
                    saved_to: None,
                };
                self.new_item(false, ItemKind::File(item), Delivery::Sent);
                self.state.unread += 1;
                self.publish();
                self.notify("File received");
            }
            Inbound::Voice {
                mime,
                duration,
                data,
            } => {
                let voice = crate::voice::voice_from_encoded(&mime, duration, data);
                self.new_item(false, ItemKind::Voice(voice), Delivery::Sent);
                self.state.unread += 1;
                self.publish();
                self.notify("Voice note");
            }
            Inbound::Legacy(bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                self.new_item(false, ItemKind::Text(text), Delivery::Sent);
                self.state.unread += 1;
                self.publish();
            }
            Inbound::Error(e) => {
                self.state.banner = Some(e);
                self.publish();
            }
        }
    }

    fn notify(&self, title: &str) {
        if !self
            .config
            .focused
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            self.push_event(Event::Notify {
                title: title.to_owned(),
                body: String::new(),
            });
        }
    }
}

/// An inbound item decoded off the wire.
enum Inbound {
    Control(Meta),
    Text(String),
    File {
        name: String,
        mime: String,
        data: Vec<u8>,
    },
    Voice {
        mime: String,
        duration: u32,
        data: Vec<u8>,
    },
    Legacy(Vec<u8>),
    Error(String),
}

/// Sends one `TCH1` envelope with explicit timeouts so a slow peer close can
/// never stall outbound sends or freeze the session loop.
async fn send_envelope(
    transport: &Arc<dyn Transport>,
    addr: &str,
    meta: &Meta,
    payload: &[u8],
) -> anyhow::Result<()> {
    let port = meta.port();
    let mut conn =
        match tokio::time::timeout(Duration::from_secs(25), transport.dial(addr, port)).await {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => {
                transport.forget(addr).await;
                return Err(e);
            }
            Err(_) => {
                transport.forget(addr).await;
                return Err(anyhow::anyhow!("dial timed out (25s)"));
            }
        };
    let wire = wire::encode(meta, payload);
    tokio::time::timeout(Duration::from_secs(15), async {
        conn.write_all(&wire).await?;
        conn.shutdown().await // half-close, like closeWrite()
    })
    .await
    .map_err(|_| anyhow::anyhow!("write timed out"))??;
    let mut sink = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), conn.read_to_end(&mut sink)).await;
    Ok(())
}

async fn read_inbound(mut inc: Incoming, limits: Limits, image_limits: ImageLimits) -> Inbound {
    let _ = image_limits;
    let mut buf = Vec::new();
    let mut limited = (&mut inc.stream).take(MAX_STREAM as u64);
    if let Err(e) = limited.read_to_end(&mut buf).await {
        return Inbound::Error(format!("Read failed: {e}"));
    }
    match inc.port {
        wire::CONTROL_PORT => match wire::decode(&buf, &limits) {
            Ok((meta, _)) => Inbound::Control(meta),
            Err(e) => Inbound::Error(format!("Bad control message: {e}")),
        },
        wire::CHAT_PORT => match wire::decode(&buf, &limits) {
            Ok((Meta::Text, payload)) => {
                Inbound::Text(String::from_utf8_lossy(&payload).into_owned())
            }
            Ok((meta, _)) => Inbound::Error(format!("Unexpected chat type {}", meta.type_name())),
            Err(e) => Inbound::Error(format!("Bad chat message: {e}")),
        },
        wire::FILE_PORT => match wire::decode(&buf, &limits) {
            Ok((Meta::File { name, mime }, payload)) => Inbound::File {
                name,
                mime,
                data: payload,
            },
            Ok((meta, _)) => Inbound::Error(format!("Unexpected file type {}", meta.type_name())),
            Err(e) => Inbound::Error(format!("Bad file message: {e}")),
        },
        wire::VOICE_PORT => match wire::decode(&buf, &limits) {
            Ok((Meta::Voice { mime, duration }, payload)) => Inbound::Voice {
                mime,
                duration,
                data: payload,
            },
            Ok((meta, _)) => Inbound::Error(format!("Unexpected voice type {}", meta.type_name())),
            Err(e) => Inbound::Error(format!("Bad voice message: {e}")),
        },
        wire::LEGACY_PORT => Inbound::Legacy(buf),
        other => Inbound::Error(format!("Ignoring connection on port {other}")),
    }
}

fn make_thumb(data: &[u8], mime: &str, limits: &ImageLimits) -> Option<Arc<ThumbImage>> {
    if !is_image(mime) {
        return None;
    }
    thumbnail(data, limits).ok().map(|t| {
        Arc::new(ThumbImage {
            width: t.width,
            height: t.height,
            rgba: Arc::new(t.rgba),
        })
    })
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn mask(addr: &str) -> String {
    TcAddress::parse(addr)
        .map(|a| a.masked())
        .unwrap_or_else(|_| "tc…".into())
}
