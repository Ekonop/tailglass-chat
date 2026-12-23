//! The transport seam. All networking lives behind [`Transport`] so the
//! `tailcat-rs` backend can be swapped for Go `libtailcat` or a test double
//! without touching the session or UI.

use std::future::Future;
use std::pin::Pin;

use tokio::io::{AsyncRead, AsyncWrite};

/// An async, bidirectional byte stream (one Tailcat TCP stream).
pub trait Conn: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Conn for T {}

pub type BoxConn = Box<dyn Conn>;
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What the transport reports about the active path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    /// Traffic goes through a DERP relay.
    Relayed,
    /// A direct UDP path was discovered.
    Direct,
    /// Not connected.
    None,
}

/// A snapshot of transport-level diagnostics.
#[derive(Clone, Debug)]
pub struct TransportStatus {
    pub path: PathKind,
    /// Round-trip latency in milliseconds, if measured.
    pub latency_ms: Option<u32>,
}

/// A connection accepted on the listener.
pub struct Incoming {
    pub port: u16,
    pub stream: BoxConn,
}

/// The networking backend.
///
/// Methods are object-safe via boxed futures. An implementation owns its own
/// `tokio` resources and must be created on, and called from, a `tokio`
/// runtime.
pub trait Transport: Send + Sync {
    /// Starts the local listener and returns the raw `tc…` address. Inbound
    /// connections are delivered on `incoming`.
    fn start_listener(
        &self,
        incoming: tokio::sync::mpsc::Sender<Incoming>,
    ) -> BoxFuture<'_, anyhow::Result<String>>;

    /// Dials `addr` on `port` and returns the stream, after a successful ping.
    fn dial<'a>(&'a self, addr: &'a str, port: u16) -> BoxFuture<'a, anyhow::Result<BoxConn>>;

    /// Pings `addr`, returning latency in milliseconds.
    fn ping<'a>(&'a self, addr: &'a str) -> BoxFuture<'a, anyhow::Result<u32>>;

    /// Reports the path kind and latency for `addr` if currently known.
    fn status<'a>(&'a self, addr: &'a str) -> BoxFuture<'a, TransportStatus>;

    /// Drops any cached connection/client for `addr` so the next dial reconnects.
    fn forget<'a>(&'a self, _addr: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Releases resources.
    fn close(&self) -> BoxFuture<'_, ()>;
}
