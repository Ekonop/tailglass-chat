//! Events pushed from the transport/session to the UI, and the immutable
//! snapshots the UI renders.
//!
//! The core runs on background `tokio` threads. The UI thread drains a bounded
//! channel and never blocks on I/O. A [`Waker`] is invoked whenever new events
//! arrive so an idle window stays idle.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Local, NaiveTime};

/// Connection state of the active peer, mirroring the UI badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnState {
    Disconnected,
    /// Handshake in progress; DERP may still be coming up.
    Bootstrapping,
    /// Connected through a DERP relay.
    Relayed,
    /// Connected over a direct UDP path.
    DirectUdp,
    Error,
}

impl ConnState {
    pub fn label(self) -> &'static str {
        match self {
            ConnState::Disconnected => "Disconnected",
            ConnState::Bootstrapping => "Connecting…",
            ConnState::Relayed => "Relayed (DERP)",
            ConnState::DirectUdp => "Direct UDP",
            ConnState::Error => "Error",
        }
    }
}

/// Delivery status of an outbound message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sending,
    Sent,
    Failed,
}

/// A single chat item, owned by the core and shown read-only by the UI.
#[derive(Clone, Debug)]
pub struct ChatItem {
    pub id: u64,
    pub mine: bool,
    pub kind: ItemKind,
    /// Unix seconds when the item was created/received.
    pub timestamp: i64,
    pub delivery: Delivery,
    /// For inbound failures, a short reason.
    pub error: Option<String>,
}

impl ChatItem {
    /// Returns the time of day in the system time zone at this item's timestamp.
    pub fn local_time(&self) -> Option<NaiveTime> {
        DateTime::from_timestamp(self.timestamp, 0).map(|utc| utc.with_timezone(&Local).time())
    }
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    Text(String),
    File(FileItem),
    Voice(VoiceItem),
    System(String),
}

#[derive(Clone, Debug)]
pub struct FileItem {
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Inline thumbnail, if the file is a decodable image.
    pub thumb: Option<Arc<ThumbImage>>,
    /// Bytes, kept in memory for the session so the user can save it.
    pub data: Arc<Vec<u8>>,
    pub saved_to: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug)]
pub struct ThumbImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct VoiceItem {
    pub mime: String,
    pub duration: u32,
    /// Encoded audio bytes (WebM/Opus), playable by the browser.
    pub data: Arc<Vec<u8>>,
    /// Decoded mono PCM at 48 kHz for local playback, when available.
    pub pcm: Option<Arc<Vec<i16>>>,
}

/// A peer as shown in the sidebar.
#[derive(Clone, Debug)]
pub struct Peer {
    /// Masked address, safe to show.
    pub label: String,
    pub state: ConnState,
    /// Last measured round-trip latency in milliseconds, if known.
    pub latency_ms: Option<u32>,
}

/// The immutable snapshot the UI renders each frame.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Masked local address, or empty when not listening.
    pub local_label: String,
    /// Full local address for copy/QR (secret; only shown on explicit surfaces).
    pub local_addr: Option<String>,
    /// Full invite URL for copy/QR.
    pub invite_url: Option<String>,
    pub listening: bool,
    pub peer: Option<Peer>,
    /// A peer switch awaiting confirmation (see `Session::accept_peer`).
    pub pending_peer: Option<Peer>,
    pub items: Arc<Vec<ChatItem>>,
    /// A transient banner message (errors, notices).
    pub banner: Option<String>,
    pub unread: u32,
    /// True while the peer's typing indicator is active (see `Meta::Typing`).
    pub peer_typing: bool,
}

/// Events from the core to the UI.
#[derive(Clone, Debug)]
pub enum Event {
    /// A fresh snapshot replaced the previous one.
    Snapshot(Arc<Snapshot>),
    /// A file transfer progressed; `id` matches the ChatItem.
    TransferProgress { id: u64, done: u64, total: u64 },
    /// A voice note's playback position advanced, in seconds.
    VoiceProgress { id: u64, position: f32 },
    /// The user should be notified (window unfocused).
    Notify { title: String, body: String },
    /// The core wants the window to redraw (state changed).
    Wake,
}

/// A cheap, cloneable wake handle the core calls when state changes.
#[derive(Clone, Default)]
pub struct Waker(Arc<Inner>);

#[derive(Default)]
struct Inner {
    flag: AtomicBool,
    cb: std::sync::Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Waker {
    /// Creates a waker with a callback invoked on `wake`.
    pub fn new(cb: Arc<dyn Fn() + Send + Sync>) -> Self {
        let inner = Inner::default();
        *inner.cb.lock().unwrap() = Some(cb);
        Self(Arc::new(inner))
    }

    /// Updates the callback in place so all clones of this `Waker` stay wired.
    pub fn set_callback(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.0.cb.lock().unwrap() = Some(cb);
    }

    /// Signals that a redraw is needed.
    pub fn wake(&self) {
        self.0.flag.store(true, Ordering::SeqCst);
        let cb = self.0.cb.lock().unwrap().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    /// Returns whether a wake happened since the last call, clearing it.
    pub fn take(&self) -> bool {
        self.0.flag.swap(false, Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn waker_fires_callback_and_flag() {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let w = Waker::new(Arc::new(move || {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(!w.take());
        w.wake();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(w.take());
        assert!(!w.take());
    }

    #[test]
    fn conn_state_labels() {
        assert_eq!(ConnState::DirectUdp.label(), "Direct UDP");
        assert_eq!(ConnState::Relayed.label(), "Relayed (DERP)");
    }
}
