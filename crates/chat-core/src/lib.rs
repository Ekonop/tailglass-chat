//! UI-agnostic core for Tailglass Chat.
//!
//! Portable layers (also compiled to WebAssembly for the web client):
//! - [`wire`]: the Tailcatchat `TCH1` envelope codec (ports 1/100/101/102/103).
//! - [`invite`]: `tc…` and `#invite=` parsing/generation.
//!
//! Native-only layers (background `tokio` runtime + `tailcat` socket transport):
//! - [`transport`]: the swappable networking seam; [`tailcat_transport`] backs it.
//! - [`session`]: identity, handshake, send/receive, connection state.
//! - [`events`]: immutable snapshots and the wake-on-change bus.
//! - [`files`], [`image`], [`voice`]: media handling with strict bounds.

// Always available: no async runtime, no sockets.
pub mod invite;
pub mod wire;

pub use invite::{TcAddress, parse_invite};
pub use wire::{Limits, Meta};

// Native-only: these pull in tokio and the `tailcat` crate (feature = "native").
#[cfg(feature = "native")]
pub mod events;
#[cfg(feature = "native")]
pub mod files;
#[cfg(feature = "native")]
pub mod identity;
#[cfg(feature = "native")]
pub mod image;
#[cfg(feature = "native")]
pub mod session;
#[cfg(feature = "native")]
pub mod tailcat_transport;
#[cfg(feature = "native")]
pub mod transport;
#[cfg(feature = "native")]
pub mod voice;

#[cfg(feature = "native")]
pub use events::{ConnState, Delivery, Event, ItemKind, Snapshot, Waker};
#[cfg(feature = "native")]
pub use session::{Session, SessionConfig};
#[cfg(feature = "native")]
pub use transport::{PathKind, Transport, TransportStatus};

/// Masks a `tc…` address for logs: first 8 chars plus an ellipsis.
pub fn mask_addr(addr: &str) -> String {
    TcAddress::parse(addr)
        .map(|a| a.masked())
        .unwrap_or_else(|_| "tc…".into())
}
