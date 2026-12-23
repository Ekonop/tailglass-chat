//! `tailcat-rs` implementation of [`Transport`].
//!
//! Owns a `tailcat::Server` (listener) and a cache of `tailcat::Client`s
//! (dials). Runs entirely on the caller's `tokio` runtime; the session layer
//! runs that runtime on a background thread so the GPU thread never blocks.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tailcat::{Client, PrivateKey, Server, ServerConfig, TcpHandler};
use tokio::sync::Mutex;

use crate::transport::{BoxConn, BoxFuture, Incoming, PathKind, Transport, TransportStatus};

/// Configuration for the tailcat backend.
#[derive(Clone, Default)]
pub struct TailcatConfig {
    /// Persistent node key; ephemeral when `None`.
    pub key: Option<PrivateKey>,
    /// Custom DERP map URL; the tailcat default when `None`.
    pub derp_map_url: Option<String>,
}

/// A `Transport` backed by `tailcat-rs`.
pub struct TailcatTransport {
    config: TailcatConfig,
    server: Mutex<Option<Arc<Server>>>,
    clients: Mutex<HashMap<String, Arc<Client>>>,
}

impl TailcatTransport {
    pub fn new(config: TailcatConfig) -> Self {
        Self {
            config,
            server: Mutex::new(None),
            clients: Mutex::new(HashMap::new()),
        }
    }

    async fn client_for(&self, addr: &str) -> anyhow::Result<Arc<Client>> {
        let mut clients = self.clients.lock().await;
        if let Some(c) = clients.get(addr) {
            return Ok(c.clone());
        }
        let client = Client::connect(
            addr,
            self.config.key.clone(),
            self.config.derp_map_url.as_deref(),
        )
        .await?;
        let client = Arc::new(client);
        clients.insert(addr.to_owned(), client.clone());
        Ok(client)
    }

    /// Drops a cached client so the next dial reconnects (used after errors).
    pub async fn forget(&self, addr: &str) {
        let mut clients = self.clients.lock().await;
        if let Some(c) = clients.remove(addr) {
            c.close().await;
        }
    }
}

impl Transport for TailcatTransport {
    fn start_listener(
        &self,
        incoming: tokio::sync::mpsc::Sender<Incoming>,
    ) -> BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move {
            let mut guard = self.server.lock().await;
            if let Some(server) = guard.as_ref() {
                return Ok(server.tailcat_addr());
            }
            let tx = incoming;
            let on_tcp = Arc::new(move |port: u16| {
                let tx = tx.clone();
                let handler: TcpHandler = Arc::new(move |stream| {
                    let tx = tx.clone();
                    Box::pin(async move {
                        let _ = tx
                            .send(Incoming {
                                port,
                                stream: Box::new(stream) as BoxConn,
                            })
                            .await;
                    })
                });
                Some(handler)
            });
            let server = Server::start(ServerConfig {
                key: self.config.key.clone(),
                derp_map_url: self.config.derp_map_url.clone(),
                on_tcp: Some(on_tcp),
                ..Default::default()
            })
            .await?;
            let addr = server.tailcat_addr();
            *guard = Some(Arc::new(server));
            Ok(addr)
        })
    }

    fn dial<'a>(&'a self, addr: &'a str, port: u16) -> BoxFuture<'a, anyhow::Result<BoxConn>> {
        Box::pin(async move {
            let client = self.client_for(addr).await?;
            let stream = client.dial_tcp_port(port).await?;
            Ok(Box::new(stream) as BoxConn)
        })
    }

    fn ping<'a>(&'a self, addr: &'a str) -> BoxFuture<'a, anyhow::Result<u32>> {
        Box::pin(async move {
            let client = self.client_for(addr).await?;
            let d = client.ping().await?;
            Ok(d.as_millis().min(u128::from(u32::MAX)) as u32)
        })
    }

    fn status<'a>(&'a self, addr: &'a str) -> BoxFuture<'a, TransportStatus> {
        Box::pin(async move {
            let clients = self.clients.lock().await;
            let Some(client) = clients.get(addr) else {
                return TransportStatus {
                    path: PathKind::None,
                    latency_ms: None,
                };
            };
            match client.status().await {
                Ok(status) => {
                    let direct = status.peers.iter().any(|p| p.direct_endpoint.is_some());
                    TransportStatus {
                        path: if direct {
                            PathKind::Direct
                        } else {
                            PathKind::Relayed
                        },
                        latency_ms: None,
                    }
                }
                Err(_) => TransportStatus {
                    path: PathKind::None,
                    latency_ms: None,
                },
            }
        })
    }

    fn forget<'a>(&'a self, addr: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            TailcatTransport::forget(self, addr).await;
        })
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Some(server) = self.server.lock().await.take() {
                server.close().await;
            }
            let clients: Vec<Arc<Client>> =
                self.clients.lock().await.drain().map(|(_, c)| c).collect();
            for c in clients {
                c.close().await;
            }
        })
    }
}

/// Waits for a client to be reachable, retrying the ping a few times while the
/// peer's DERP connection comes up. Mirrors tailcatchat's `pingUntil`.
pub async fn ping_until(client: &Client, attempts: u32) -> anyhow::Result<Duration> {
    let mut last = None;
    for _ in 0..attempts {
        match client.ping().await {
            Ok(d) => return Ok(d),
            Err(e) => {
                last = Some(e);
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("ping failed")))
}
