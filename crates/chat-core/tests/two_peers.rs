//! Hermetic two-peer integration test using `tailcat-rs`'s loopback DERP relay.
//!
//! Proves text, file, and voice notes cross the real transport and the real
//! `TCH1` envelope, with no public relays.

use std::sync::Arc;
use std::time::Duration;

use chat_core::events::{ItemKind, Snapshot};
use chat_core::session::{Session, SessionConfig};
use chat_core::wire::Limits;

fn wait_for<F: Fn(&Snapshot) -> bool>(session: &Session, secs: u64, pred: F) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    while std::time::Instant::now() < deadline {
        if pred(&session.snapshot()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn two_peers_exchange_text_file_and_voice() {
    // The relay must live in a tokio runtime; keep one alive for the test.
    let relay_rt = tokio::runtime::Runtime::new().unwrap();
    let (region, _guard) = relay_rt
        .block_on(tailcat::derp::start_local_relay())
        .unwrap();

    // Two independent transports pinned to the same local region. The server
    // address embeds the region, so clients need no DERP map URL.
    let t_a = Arc::new(region_transport(region.clone()));
    let t_b = Arc::new(region_transport(region.clone()));

    let cfg = || SessionConfig {
        limits: Limits::default(),
        downloads_dir: std::env::temp_dir(),
        ..Default::default()
    };
    let mut a = Session::new(t_a, cfg());
    let mut b = Session::new(t_b, cfg());

    // A listens; B listens (so it can reply); then A joins B's address.
    a.listen();
    b.listen();
    assert!(wait_for(&a, 20, |s| s.listening), "A should be listening");
    assert!(wait_for(&b, 20, |s| s.listening), "B should be listening");
    let b_addr = b.snapshot().local_addr.clone().expect("B address");

    a.join(&b_addr).expect("join");
    // Wait until A sees a connected peer.
    assert!(
        wait_for(&a, 30, |s| s.peer.as_ref().is_some_and(|p| {
            matches!(
                p.state,
                chat_core::ConnState::Relayed | chat_core::ConnState::DirectUdp
            )
        })),
        "A should connect to B; snapshot: {:?}",
        a.snapshot().peer
    );

    // Text A -> B.
    a.send_text("hello from A".to_owned());
    assert!(
        wait_for(&b, 20, |s| s.items.iter().any(
            |i| matches!(&i.kind, ItemKind::Text(t) if t == "hello from A")
        )),
        "B should receive the text"
    );

    // File A -> B (a small PNG so a thumbnail is produced).
    let dir = tempfile::tempdir().unwrap();
    let png = make_png();
    let path = dir.path().join("pic.png");
    std::fs::write(&path, &png).unwrap();
    a.send_file(path);
    assert!(
        wait_for(&b, 20, |s| s.items.iter().any(
            |i| matches!(&i.kind, ItemKind::File(f) if f.name == "pic.png" && f.thumb.is_some())
        )),
        "B should receive the file with a thumbnail"
    );

    // Voice A -> B.
    let pcm: Vec<i16> = (0..48_000)
        .map(|i| ((i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16)
        .collect();
    let voice = chat_core::voice::voice_from_pcm(&pcm, 1).unwrap();
    a.send_voice(voice);
    assert!(
        wait_for(&b, 20, |s| s.items.iter().any(
            |i| matches!(&i.kind, ItemKind::Voice(v) if v.duration == 1 && !v.data.is_empty())
        )),
        "B should receive the voice note"
    );

    a.shutdown();
    b.shutdown();
}

/// Builds a `TailcatTransport` that uses the given local region by starting
/// servers/clients with `region` injected. Because `tailcat-rs`'s public
/// `Client`/`Server` take a DERP map URL rather than a `Region`, we write a
/// minimal in-test transport that speaks to the local region directly.
fn region_transport(region: tailcat::Region) -> RegionTransport {
    RegionTransport {
        region,
        servers: std::sync::Mutex::new(None),
    }
}

/// A `Transport` that pins the local test region, used only by this test.
struct RegionTransport {
    region: tailcat::Region,
    servers: std::sync::Mutex<Option<Arc<tailcat::Server>>>,
}

impl chat_core::Transport for RegionTransport {
    fn start_listener(
        &self,
        incoming: tokio::sync::mpsc::Sender<chat_core::transport::Incoming>,
    ) -> chat_core::transport::BoxFuture<'_, anyhow::Result<String>> {
        Box::pin(async move {
            if let Some(addr) = self
                .servers
                .lock()
                .unwrap()
                .as_ref()
                .map(|s| s.tailcat_addr())
            {
                return Ok(addr);
            }
            use tailcat::{Server, ServerConfig, TcpHandler};
            let tx = incoming;
            let on_tcp = Arc::new(move |port: u16| {
                let tx = tx.clone();
                let handler: TcpHandler = Arc::new(move |stream| {
                    let tx = tx.clone();
                    Box::pin(async move {
                        let _ = tx
                            .send(chat_core::transport::Incoming {
                                port,
                                stream: Box::new(stream) as chat_core::transport::BoxConn,
                            })
                            .await;
                    })
                });
                Some(handler)
            });
            let server = Server::start(ServerConfig {
                region: Some(self.region.clone()),
                on_tcp: Some(on_tcp),
                ..Default::default()
            })
            .await?;
            let addr = server.tailcat_addr();
            *self.servers.lock().unwrap() = Some(Arc::new(server));
            Ok(addr)
        })
    }

    fn dial<'a>(
        &'a self,
        addr: &'a str,
        port: u16,
    ) -> chat_core::transport::BoxFuture<'a, anyhow::Result<chat_core::transport::BoxConn>> {
        Box::pin(async move {
            let client = tailcat::Client::connect(addr, None, None).await?;
            let stream = client.dial_tcp_port(port).await?;
            // Keep the client alive by leaking it into the returned stream's
            // lifetime via a wrapper.
            Ok(Box::new(KeepAlive {
                inner: stream,
                _client: Arc::new(client),
            }) as chat_core::transport::BoxConn)
        })
    }

    fn ping<'a>(
        &'a self,
        addr: &'a str,
    ) -> chat_core::transport::BoxFuture<'a, anyhow::Result<u32>> {
        Box::pin(async move {
            let client = tailcat::Client::connect(addr, None, None).await?;
            let d = client.ping().await?;
            client.close().await;
            Ok(d.as_millis() as u32)
        })
    }

    fn status<'a>(
        &'a self,
        _addr: &'a str,
    ) -> chat_core::transport::BoxFuture<'a, chat_core::transport::TransportStatus> {
        Box::pin(async move {
            chat_core::transport::TransportStatus {
                path: chat_core::transport::PathKind::Relayed,
                latency_ms: None,
            }
        })
    }

    fn close(&self) -> chat_core::transport::BoxFuture<'_, ()> {
        Box::pin(async move {
            let server = self.servers.lock().unwrap().take();
            if let Some(s) = server {
                s.close().await;
            }
        })
    }
}

/// Wraps a stream so its owning client is not dropped mid-stream.
struct KeepAlive {
    inner: tokio::io::DuplexStream,
    _client: Arc<tailcat::Client>,
}

impl tokio::io::AsyncRead for KeepAlive {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for KeepAlive {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

fn make_png() -> Vec<u8> {
    use image::{ImageFormat, RgbaImage};
    let img = RgbaImage::from_fn(64, 64, |x, y| image::Rgba([x as u8, y as u8, 200, 255]));
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), ImageFormat::Png)
        .unwrap();
    buf
}
