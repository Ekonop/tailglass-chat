# Architecture — Tailglass Chat

A cross-platform desktop, encrypted, serverless peer-to-peer chat client. It is wire
compatible with [tailscale/tailcatchat](https://github.com/tailscale/tailcatchat),
rendered with `eframe`/`egui` (crate `crates/chat-ui-eframe`, binary
`tailglass-chat-egui`), and backed by [spullara/tailcat-rs](https://github.com/spullara/tailcat-rs).

> **Status note:** the original native UI was the `crates/chat-ui` client on
> [MasterKPG/rust-glass](https://github.com/MasterKPG/rust-glass); that client has
> since been **removed**, and `crates/chat-ui-eframe` is now the only native client.
> Sections 1.x below record the original transport and UI investigation (including
> the rust-glass capability audit) for historical context; the current-state
> description is in section 2 and the appendix.

This document records the original transport and UI investigation. The
[messaging, privacy, and scale architecture](privacy-and-scale.md) covers the
current encryption boundaries and the proposed username, group, presence, and
offline delivery design.

## 1. Pre-flight inspection

Reference checkouts used for inspection (outside `src/`):

| Repo | Commit inspected | Role |
| --- | --- | --- |
| `tailscale/tailcatchat` | `c170a67` | Wire protocol and UX reference (Go WASM bridge + plain JS) |
| `MasterKPG/rust-glass` | `92ca11a` (v0.4.0) | UI shell |
| `spullara/tailcat-rs` | `b24e19b` | Transport |

### 1.1 Toolchain and GPU

| Check | Result |
| --- | --- |
| `rustc` | 1.99.0 (stable, x86_64-unknown-linux-gnu) |
| `cargo` | 1.99.0 |
| `rust-glass` `rust-version` | `1.90` (workspace edition 2024) — satisfied |
| `tailcat-rs` `rust-version` | `1.91`, pins `rust-toolchain.toml` channel `1.97.1` — rustup auto-installs it |
| Vulkan | 1.4.370, Mesa 26.3.2 |
| GPU | AMD Radeon 780M (RADV/radeonsi), unified memory |
| Display | Wayland (`wayland-1`) with X11 (`:0`) also present |
| `wgpu` | 30.0.2 (rust-glass dependency) builds and runs |

Both reference crates were compiled on this machine:

- `cargo build -p rust-glass` → success in 2m13s (dev, deps optimized).
- `cargo build --lib` in `tailcat-rs` → success in 1m15s.

### 1.2 rust-glass capability audit (desktop chat client) — historical

> Historical: the rust-glass client was evaluated here and later removed in favor
> of `crates/chat-ui-eframe`. Kept for the record of the evaluation.

`rust-glass` is a standalone immediate-mode framework inspired by `egui`. It is
**not** an `egui` plugin, and `egui` is not embedded in it. The audit below maps
each required desktop-chat primitive to a concrete `rust-glass` API.

| Primitive | Available | API |
| --- | --- | --- |
| Multi-line text input | Yes | `TextEdit::new(&mut String).rows(n)`; multi-line wraps and accepts Enter |
| IME / composition | Yes | `Event::Preedit` / `Ime` in `app.rs`; text fields render composition underlined at caret |
| Virtualized scroll list | Yes | `ScrollArea::show_rows(ui, row_height, count, |ui, range|)` lays out only visible rows |
| Image rendering | Yes | `ctx.add_image(w, h, rgba) -> ImageId`; `Painter::image` / `ui.image` |
| Clipboard read/write | Partial | Write: `ctx.copy_text`. Read: host injects `Event::Paste` on Ctrl+V; there is **no** programmatic clipboard *read* API |
| Window file drag-and-drop | Yes | `App::file_dropped(&mut self, ctx, path)` |
| Keyboard shortcuts | Yes | `ctx.input.modifiers.command` + `ctx.input.take_key(Key::Char('s'))` |
| Keyboard **release** | **No** | `app.rs` emits `Event::Key` only on `ElementState::Pressed`; `Input` has no key-up |
| Focus management | Yes | `ctx.focusable`, `ctx.set_focus`, `focus_ring`, Tab traversal |
| Accessibility | Yes | AccessKit via `accesskit_winit`; roles/labels through `ctx.access_*` |
| Crisp text | Yes | `cosmic-text` shaping, `pixels_per_point`-aware |
| Animations / springs | Yes | `ctx.animate`, `Spring`, `Tuning::{SNAP,SMOOTH,PRESS,BOUNCY}`, `reduce_motion` |
| Glass materials | Yes | `Panel`, `Material`, `Glass`, `ctx.prepare_glass` |
| Headless testing | Yes | `Headless::new(w, h, ppp)` + `step`/`settle`/`pixels` |

**Gaps found, and the bridge chosen for each:**

1. **No keyboard-release event.** The `tailcatchat` push-to-talk gesture is
   "hold Enter ≥100 ms in an empty composer, release to send". rust-glass only
   reports key presses.
   *Bridge:* model PTT on **key-press + timer**, not on release. When Enter is
   pressed in an empty composer we start a 100 ms timer (`ctx.request_repaint_after`);
   if the timer fires while focus is still in the composer and the composer is
   still empty, recording starts. Recording stops on: a second Enter press, the
   mic button click, focus loss, or an explicit "send" action. The dedicated mic
   button (click to start, click to stop) is the primary, fully supported path;
   the Enter-hold gesture is a convenience layered on the press-only model. This
   is documented in the UI and does not affect wire compatibility.
2. **No programmatic clipboard read.** `ctx.copy_text` writes; reads arrive only
   as `Event::Paste` from the host on Ctrl+V.
   *Bridge:* a "Paste invite" action focuses the invite field and asks the user to
   press Ctrl+V (the host then delivers `Event::Paste`). The invite field also
   accepts typed input, a CLI argument, and `xdg-open`/URL-handler launches, so a
   clipboard read is never on the critical path.

No hard Linux blocker was found. At the time, the `egui`/`eframe` fallback crate
described in the brief was therefore **not** needed and the UI shell stayed on
`rust-glass`. (Superseded: the rust-glass client was later removed and the native
client moved to `crates/chat-ui-eframe`.)

### 1.3 Transport decision: `tailcat-rs` vs Go `libtailcat`

`tailcat-rs` (`spullara/tailcat-rs`, crate name **`tailcat`**, version `0.1.0`,
compatibility baseline upstream `tailscale/tailcat@83921d7`) is the default.

- Public API used: `Server::start(ServerConfig{..})`, `Server::tailcat_addr()`,
  `Server::listen`, `Server::status()`, `Client::connect(addr, key, derp_map)`,
  `Client::ping()`, `Client::dial_tcp_port(port)`, `Client::status()`,
  `Client::drain_tcp()`, plus `derp::start_local_relay()` for hermetic tests.
- `ServerConfig.on_tcp: Option<Arc<dyn Fn(u16) -> Option<TcpHandler>>>` lets one
  listener dispatch by port exactly like `tailcatchat`'s `srv.OnTCP`.
- `TcpHandler` receives a `tokio::io::DuplexStream` (ordinary `AsyncRead/AsyncWrite`),
  so wire code never touches packet internals.
- Address is `tc` + unpadded URL-safe base64 of CBOR (`ConnInfo`), identical to the
  Go `ConnBlob`.

**Spike result (decisive):** a two-peer loopback run over `derp::start_local_relay()`
succeeded. Peer A dialed port 101, wrote a real `TCH1` envelope, half-closed, and
peer B received `port=101 meta={"type":"text","v":1} payload="hello from peer A"`.
A direct UDP path was discovered (`direct_endpoint=Some([2606:4700:...])`), and
`ping` returned in ~84 ms. This proves the envelope framing and the transport
semantics match `tailcatchat`.

Why not Go `cmd/libtailcat` (cgo): it would add a Go toolchain and cgo to the build,
and cannot be tested hermetically without spinning Go processes. `tailcat-rs` is pure
Rust, builds in this environment, and already passed the interop spike. `libtailcat`
remains an option behind the `Transport` trait if upstream drifts.

**`Transport` trait (swappable seam):** `chat-core` defines a trait that abstracts
"start a listener that yields (port, duplex stream) connections" and "dial a peer
address on a port and return a duplex stream", plus `ping()` and `status()`. The
`tailcat-rs` implementation is one impl. A future `libtailcat` or test double is
another. No UI code names `tailcat` directly.

### 1.4 Exact `tailcatchat` wire protocol (from source, not README)

Read from `web/app.js` and `main_js.go`.

**Envelope (`packEnvelope` / `unpackEnvelope` in `web/app.js`):**

```
offset 0  : magic "TCH1"            (4 bytes: 0x54 0x43 0x48 0x31)
offset 4  : header length           (4 bytes, big-endian u32)
offset 8  : JSON metadata           (header length bytes, UTF-8, JSON object)
offset 8+N: payload                 (rest of stream, raw bytes)
```

- The JSON metadata is `{ ...meta, v: 1 }`. `v` is always `1`.
- `unpackEnvelope` rejects `len < 8`, a bad magic, or `length > bytes.len()-8`
  with "not a Tailcatchat message" / "invalid message header".
- **EOF semantics:** each chat item is its own TCP stream. The sender writes the
  whole envelope, calls `closeWrite` (half-close), then drains reads until EOF
  and closes. The receiver reads all bytes to EOF, then unpacks. There is no
  length-prefixed framing beyond the single header; the stream boundary *is* the
  message boundary. This means a message must fit one stream (bounded by our size
  limits).

**Ports:**

| Port | Purpose | Metadata `type` | Payload |
| --- | --- | --- | --- |
| 1 | Legacy raw Tailcat text/files | none | raw bytes (text UTF-8 or file bytes) |
| 100 | Peer handshake / control | `hello` (with `replyTo`), `rtc-offer`, `rtc-answer`, `rtc-hangup` | empty for `hello`; SDP in metadata for RTC |
| 101 | Text | `text` | UTF-8 message bytes |
| 102 | File | `file` (with `name`, `mime`) | file bytes |
| 103 | Voice note | `voice` (with `mime`, `duration` seconds) | audio bytes |

**Handshake (Port 100):** the invitee starts its own listener, then sends
`{type:"hello", replyTo:<own tc address>}` to the host's address on port 100. The
host's `receiveControl` calls `connectToAddress(meta.replyTo)`, making the session
bidirectional. Both sides now hold each other's address.

**Invite format:** canonical is `#invite=<url-encoded tc address>`; a bare
`#tc…` fragment is also accepted. Parser (`inviteAddressFromHash`): read
`location.hash`, `URLSearchParams` decode `invite`, else if the raw fragment starts
with `tc` use it decoded; require the result to start with `tc`.

**Voice format:** `MediaRecorder` default in Chromium is `audio/webm;codecs=opus`
(container WebM, codec Opus). `duration` is whole seconds, `max(1, round(ms/1000))`.
The receiver plays the blob directly, so our outbound voice must be WebM/Opus to be
playable in the browser without transcoding. We produce Opus frames and mux them into
a WebM container (or, if that proves fragile, Ogg/Opus, which Chromium also plays).

**Multi-peer vs 1:1:** `tailcatchat` is a **1:1** model. `currentAddress()` is a
single peer address; `sendControl`/`sendEnvelope` always target it. The listener can
accept many inbound connections, but the UI tracks one peer at a time. We mirror this
(one active peer per session) while keeping the core able to represent several peers.

**WebRTC signaling (Phase 2):** `rtc-offer` (with `mode`, `description`), `rtc-answer`
(with `description`), `rtc-hangup`, all on port 100. Glare policy: current caller wins.

## 2. Architecture

A Cargo workspace with zero UI logic in the core.

```
tailglass-chat/
  Cargo.toml                 # workspace
  crates/
    chat-core/               # UI-agnostic: transport, codec, session, media, events
      src/
        lib.rs
        invite.rs            # parse/generate tc… and #invite= URLs
        wire.rs              # TCH1 envelope codec, ports, size bounds
        transport.rs         # Transport trait + tailcat-rs impl
        session.rs           # identity, peer, connection state machine, reconnect
        events.rs            # bounded channel bus + immutable snapshots
        files.rs             # filename sanitize, MIME, safe save
        image.rs             # bounded thumbnail decode
        voice.rs             # Opus encode/decode + WebM/Ogg mux (feature gated)
      tests/                 # codec round-trips, invite, sanitize, two-peer integration
    chat-ui-eframe/          # eframe/egui desktop binary (tailglass-chat-egui)
      src/main.rs
  docs/architecture.md
  README.md
```

### 2.1 chat-core

- **`Transport` trait.** Async, runtime-agnostic surface:
  `start_listener() -> ListenerHandle`, `dial(addr, port) -> Stream`, `ping(addr)`,
  `status()`. The `tailcat-rs` impl owns a `tokio` runtime on a dedicated
  background thread; the GPU/render thread never blocks on it. Events are pushed to
  the UI through a bounded `std::sync::mpsc` (or `crossbeam`) plus a `Waker`.
- **Wire codec.** `wire.rs` encodes/decodes the `TCH1` envelope exactly as
  `packEnvelope`/`unpackEnvelope`. Unit tests use golden fixtures copied from real
  `tailcatchat` output. Strict bounds: max header length, max payload per port,
  max JSON depth/size.
- **Session manager.** Holds local identity (`PrivateKey`), the listener address,
  the active peer address, and a `ConnectionState` enum:
  `Disconnected`, `Bootstrapping`, `Relayed(Derp)`, `DirectUdp`, `Error`. It performs
  the Port 100 `hello` handshake, retries on stale server restarts, and parses/generates
  invites. Persistent key is written under `$XDG_CONFIG_HOME/tailglass-chat/` with
  `0600`; ephemeral by default.
- **Event bus.** Bounded channels. Snapshots are immutable; the UI reads the latest
  snapshot and drains deltas. Redraws are requested only when state changes (the
  `Waker` is called on change, never on a timer), so an idle window costs no GPU.
- **Media/file handlers.** Safe streaming with a configurable max size, MIME
  detection, bounded image thumbnailing, and voice capture/playback via `cpal`
  (PipeWire/PulseAudio/ALSA backend) with Opus.

### 2.2 chat-ui-eframe

The only native client: an `eframe`/`egui` 0.37 binary (`tailglass-chat-egui`) with
the `wgpu` renderer and the upstream `egui_glass` crate (see the appendix). It
renders immutable snapshots from `chat-core` and is deliberately thin: no
protocol, no I/O, no state machine. Every action becomes a message to the core.
(The former `crates/chat-ui` rust-glass binary rendered the same snapshots and has
been removed.)

## 3. Security model

- `tc…` addresses are bearer capabilities. They are masked in logs (first 8 chars +
  `…`), never written to crash dumps or telemetry, and shown in full only in explicit
  copy/QR surfaces.
- Inbound frames are size-bounded (header, JSON, per-port payload). Image decode is
  dimension- and byte-bounded. Voice notes are duration-bounded.
- Incoming filenames are sanitized (strip directories, reject `..` and absolute
  paths, dedupe without silent overwrite). Downloads are written only on explicit
  user action or to a dedicated downloads dir with collision-safe names.
- Identity/config files are `0600`.
- Dropped streams and peer restarts produce a clear state and a bounded retry, never
  an infinite hang.

## 4. Verification plan

1. Unit tests: invite parsing, `TCH1` codec round-trips for ports 1/100/101/102/103,
   filename sanitization, size/bound checks.
2. Integration test: two `chat-core` peers over `derp::start_local_relay()` exchanging
   text, a file, and a voice note (hermetic, no public relays).
3. Manual interop checklist: native↔native and native↔browser `tailcatchat`.
4. `cargo build --release`, README with system deps, and this document.

## Appendix: the eframe desktop shell

`crates/chat-ui-eframe` runs egui 0.37 through eframe's `wgpu` renderer. It
registers the upstream `egui_glass` pipeline once at startup. It uses glass
capsules for actions, a floating composer, a settings toolbar, and glass
surfaces for the invite dialog and toasts. On compatible GPUs, the surfaces
refract a shared static backdrop texture. While the invite dialog is open, a
Balanced live pass samples the conversation under the dialog. The regular
conversation view uses the static backdrop. The conversation remains on a dark
reading surface. Dialogs ease into position, the Settings selection capsule
slides between tabs, and new messages move into place without reflowing the
timeline. Reduce motion disables those transitions.

The eframe `logic` callback drains session events, including when the window is
hidden. The `ui` callback handles rendering and user input. The desktop shell
consumes immutable `chat_core::Snapshot`s and issues commands through
`chat_core::Session`.

The Linux desktop entry starts the binary through `tailglass-launch`, installed by
`scripts/install.sh`. The entry holds an exclusive lock for the life of the
launched process. Reopening from the menu works after the first window exits.

### Glass renderer comparison

| Crate tested or screened | Compatibility with Tailglass | Material and motion |
| --- | --- | --- |
| [`egui_glass` 0.2.0](https://github.com/heonny/egui-glass) | egui and egui-wgpu 0.37, wgpu 30. Static and live modes rendered on the native development machine. | Refraction, blur, beveled highlights, and finished glass controls. It is the closest fit to the rust-glass material. Egui drives movement between Tailglass UI states. |
| [`egui-shader-layers` 0.2.0](https://docs.rs/egui-shader-layers/0.2.0/egui_shader_layers/) | The published adapter uses egui and egui-wgpu 0.36. Screened against the Tailglass manifest. | General shader layers with blur and lens effects. The app supplies the finished widgets, their material styling, and their animation. |
| [`backdrop-blur-egui` 0.2.0](https://docs.rs/backdrop-blur-egui/0.2.0/backdrop_blur_egui/) | The published adapter uses egui 0.34 and wgpu 29. Screened against the Tailglass manifest. Its wgpu mode also requires an app-owned render loop. | Live frosting and tint. Its eframe integration uses Glow and the app supplies widget styling, refraction, and animation. |

The eframe test used the same moving glass panel over a registered striped
texture and egui-rendered text. Static glass sampled only the texture.
`LiveBackdrop` at Balanced quality also softened the text behind the panel while
its foreground controls stayed sharp. This was a visual test, with no GPU timing
or browser measurements. The invite dialog uses live glass on adapters that
support backdrop texture views. The off-screen pass repeats timeline layout,
so the visible pass alone can submit session commands. Attachment thumbnails
keep their space in the off-screen pass with a solid placeholder because
ordinary egui textures are local to their renderer.
