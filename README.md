<div align="center">

<img src="assets/tailglass-chat.png" width="112" alt="Tailglass Chat icon" />

# Tailglass Chat

**Encrypted peer-to-peer chat — native on Linux, in the browser, wire-compatible with [tailcatchat](https://github.com/tailscale/tailcatchat).**

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Rust](https://img.shields.io/badge/rust-1.91%2B-orange.svg)](https://www.rust-lang.org)
[![UI](https://img.shields.io/badge/UI-eframe%2Fegui-6E8BFF.svg)](https://github.com/emilk/egui)
[![Transport](https://img.shields.io/badge/transport-tailcat--rs-blueviolet.svg)](https://github.com/spullara/tailcat-rs)
[![PRs welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](CONTRIBUTING.md)
[![Deploy web client with Vercel](https://vercel.com/button)](https://vercel.com/new/clone?repository-url=https://github.com/Ekonop/tailglass-chat&root-directory=web&build-command=npm%20run%20build&output-directory=dist)

Tailglass accounts use the web sign-in page on every platform. Chat messages
travel over the end-to-end encrypted [Tailcat](https://github.com/tailscale/tailcat)
connection. The Vercel and Neon backend handles accounts and encrypted profiles.

</div>

---

## Table of contents

- [What it is](#what-it-is)
- [Features](#features)
- [Screenshots](#screenshots)
- [Quick start](#quick-start)
- [How the invite URL works](#how-the-invite-url-works)
- [Architecture](#architecture)
- [Messaging privacy and scale](docs/privacy-and-scale.md)
- [Wire protocol](#wire-protocol)
- [Building from source](#building-from-source)
- [Web build & deployment](#web-build--deployment)
- [Security model](#security-model)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)
- [Credits](#credits)

## What it is

Tailglass Chat is a native desktop messenger (and a browser client) built on three
pieces:

| Layer | Crate / project | Role |
| --- | --- | --- |
| **Transport** | [`tailcat`](https://github.com/spullara/tailcat-rs) 0.1 (Rust) | WireGuard-encrypted TCP streams over DERP relays with direct-UDP upgrade. No daemon, no root, no TUN. |
| **Wire format** | [`tailscale/tailcatchat`](https://github.com/tailscale/tailcatchat) | The `TCH1` envelope and ports 100/101/102/103 used for handshake, text, files, and voice. |
| **UI** | [`eframe`/`egui`](https://github.com/emilk/egui) 0.37 + [`egui_glass`](https://github.com/heonny/egui-glass) | GPU-rendered, Liquid-Glass-style immediate mode UI on `wgpu` + `winit`. |

Because the wire format matches `tailcatchat` byte-for-byte, a Tailglass user can
chat with someone using the official browser app at
`https://tailscale.github.io/tailcatchat` and vice versa.

## Features

- **Start / join rooms** — generate a `tc…` address (ephemeral by default), copy a
  full `#invite=` URL, or scan a QR code.
- **Bidirectional handshake** — an automatic Port 100 `hello` exchange so both peers
  can send immediately.
- **Text messaging** — local-time timestamps, delivery status (`Sending…` / `Sent` / `Failed`
  with inline errors), `Enter` to send, `Shift+Enter` for a newline, non-blocking
  sends, and auto-scroll.
- **File transfers** — native file picker and window drag-and-drop, inline image
  previews, safe save to Downloads (collision-safe filenames), path-traversal and
  size limits.
- **Voice notes** — record a voice note from the native composer (WebM/Opus via
  `chat-core`) and play received notes back natively and in the browser.
- **Typing indicator** — a real `typing` envelope meta type on the control port
  with a 4-second expiry; the native header shows "Peer is typing…".
- **Contacts & presence (native)** — the desktop client lists account contacts
  and renews a presence lease every 30 seconds.
- **Diagnostics** — a live badge showing **Direct UDP** vs **DERP Relayed** with peer
  latency.
- **Desktop client** — `tailglass-chat-egui` (`eframe`/`egui` 0.37 with `wgpu`,
  cross-platform Linux/macOS/Windows).
- **Desktop integration** — `--invite` CLI launch, custom DERP map setting
  (`~/.config/tailglass-chat/settings.json`), and clean teardown.

## Screenshots

<div align="center">
<table>
<tr>
<td align="center"><b>Conversation</b><br/><sub>(add a screenshot to <code>docs/screenshots/</code>)</sub></td>
<td align="center"><b>QR invite</b><br/><sub>(add a screenshot)</sub></td>
</tr>
</table>
</div>

> Want to contribute screenshots? See [`docs/screenshots/README.md`](docs/screenshots/README.md).

## Quick start

**Linux (native):**

```bash
git clone https://github.com/Ekonop/tailglass-chat.git
cd tailglass-chat
cargo build --release --bin tailglass-chat-egui
./scripts/install.sh --no-build     # installs to ~/.local (no root)
```

Then open **Tailglass Chat** from your app launcher, or run:

```bash
tailglass-chat-egui                                   # start a room
tailglass-chat-egui "https://…/#invite=tc…"           # join from an invite
```

> On KDE/Wayland the launcher uses an absolute `Exec` path (see the
> install script) because `plasmashell` does not inherit your shell `PATH`.

## How the invite URL works

A Tailglass/Tailcatchat invite is **just a Tailcat address in a URL fragment** — the
address is the whole secret. Nothing is sent to the web server that hosts the page.

```
https://tailscale.github.io/tailcatchat/#invite=tcpGFwWCCLCS…
└──────────── static page (no backend) ─────────┘└── fragment ──┘
```

**Why a fragment (`#…`)?** Browsers never transmit the fragment in HTTP requests,
`Referer` headers, or access logs. So even a fully static host learns nothing about
the room address. The hosting server only ever sees a request for `/index.html`.

**What the `tc…` string is.** It is not random text. It is:

```
"tc" + base64url( CBOR( ConnInfo ) )
ConnInfo = { p: node public key, k: disco public key,
             q: WireGuard preshared key, r: DERP regions, i: region id }
```

So `tc…` encodes everything a client needs to reach the room owner: their Curve25519
node key, their disco key, a pre-shared key, and the DERP relay region to meet at.
Decoding it is enough to `ping` and `dial` the peer — which is exactly why it must be
treated as a **bearer capability**: whoever has the string can connect.

**How a join completes (the Port 100 handshake):**

1. The invitee opens the link, parses `#invite=tc…`, and starts **their own**
   listener (so they get their own `tc…` address).
2. They dial the host's address on **port 100** and send
   `{"type":"hello","replyTo":"<invitee address>","v":1}`.
3. The host receives `hello`, adopts `replyTo`, and now both sides hold each other's
   addresses — messaging is bidirectional.
4. Chat items then flow on ports 101 (text), 102 (files), 103 (voice).

**Accepted invite forms** (the parser is lenient, `crates/chat-core/src/invite.rs`):

| Input | Parsed |
| --- | --- |
| `tcpGFwWC…` | raw address |
| `https://…/#invite=tcpGFwWC…` | canonical |
| `https://…/#tcpGFwWC…` | bare fragment |
| `https://…/?invite=tcpGFwWC…` | query fallback |

The canonical form Tailglass generates is `#invite=<url-encoded address>` against
`https://tailscale.github.io/tailcatchat/` (configurable).

## Architecture

A Cargo workspace with **zero UI logic in the core**, so the same `chat-core` drives
both the native window and the web client.

```
tailglass-chat/
├── crates/
│   ├── chat-core/          # UI-agnostic
│   │   ├── wire.rs         #   TCH1 envelope codec (ports 1/100/101/102/103)
│   │   ├── invite.rs       #   tc… / #invite= parsing + generation
│   │   ├── transport.rs    #   Transport trait (the swappable seam)
│   │   ├── tailcat_transport.rs  # tailcat-rs impl (native)
│   │   ├── session.rs       #   identity, handshake, state machine, reconnect
│   │   ├── events.rs        #   snapshots + wake-on-change bus
│   │   ├── files.rs         #   sanitize, MIME, safe save
│   │   ├── image.rs         #   bounded thumbnail decode
│   │   └── voice.rs         #   Opus <-> WebM/Ogg
│   └── chat-ui-eframe/     # eframe/egui desktop binary (tailglass-chat-egui)
├── web/                    # browser client (wasm + Vite)
├── docs/                   # architecture.md, deployment, screenshots
└── scripts/                # install.sh, web build
```

The networking runs on a background `tokio` runtime; the render thread never blocks.
The UI reads immutable snapshots and is woken only when state changes, so an idle
window costs no GPU time.

## Wire protocol

Read directly from `tailcatchat`'s `web/app.js` (not guessed). Every chat item is its
own TCP stream carrying one envelope:

```
offset 0   : magic "TCH1"                 (4 bytes)
offset 4   : header length                (u32, big-endian)
offset 8   : JSON metadata { ...meta, v:1 } (header length bytes, UTF-8)
offset 8+N : payload                      (rest of stream, raw bytes)
```

| Port | Purpose | `type` | Payload |
| --- | --- | --- | --- |
| 1 | Legacy raw Tailcat text/files | — | raw bytes |
| 100 | Handshake + WebRTC signaling | `hello` / `rtc-*` | — |
| 101 | Text | `text` | UTF-8 |
| 102 | Files | `file` (`name`, `mime`) | bytes |
| 103 | Voice notes | `voice` (`mime`, `duration`) | WebM/Opus |

The stream boundary **is** the message boundary: the sender writes the envelope,
half-closes (`closeWrite`), then drains to EOF. See
[`docs/architecture.md`](docs/architecture.md) for the full write-up and golden
fixtures.

## Building from source

**Dependencies (Linux):** a Vulkan driver, `pipewire`/`pulseaudio` dev libs,
`clang` + `mold` (recommended linker), and `libxkbcommon`. On Arch/CachyOS:

```bash
sudo pacman -S --needed vulkan-radeon pipewire pipewire-pulse libxkbcommon clang mold sccache
```

Build and test (the native client requires Rust 1.95 or later and a
`wgpu`-compatible adapter):

```bash
cargo build --release --bin tailglass-chat-egui
cargo test -p chat-core --features voice
```

The project enables `mold` + `sccache` for fast dev loops via `.cargo/config.toml`.

## Web build & deployment

The browser client runs the **same** `chat-core` wire codec, but with a transport
that speaks DERP over WebSocket (browsers cannot do raw UDP hole-punching). This is
provided by the `tailcat-web` wasm engine that backs `tailcatchat`.

```bash
cd web
npm install
npm run build        # builds chat-core (wasm32) + Vite bundle into web/dist
npm run preview      # local preview
```

Deploy to **Vercel** as a static site:

```bash
cd web
vercel link          # create/link a project
vercel --prod        # deploy web/dist
```

Full, step-by-step instructions (project setup, build command, output directory,
custom domain, and the Neon integration) live in
[**`docs/deployment.md`**](docs/deployment.md).

> **Note:** a static host can *serve* the app but cannot provide the encrypted
> transport's relay — the browser still reaches DERP relays directly, exactly like
> the official `tailcatchat`. Your hosting provider never sees message content.

## Security model

- **`tc…` addresses are bearer capabilities.** They are masked in logs (first 8
  chars), never written to telemetry or crash dumps, and shown in full only on
  explicit copy/QR surfaces.
- **Strict bounds** on inbound JSON, header size, per-port payload size, file size,
  image decode dimensions, and voice-note duration — defense against OOM/DoS.
- **Filenames are sanitized** (no `..`, no absolute paths, no silent overwrite);
  downloads go through an explicit user action or a dedicated downloads directory.
- **Identity/config files are `0600`.**
- **Dropped streams and peer restarts** surface a clear state and a bounded retry —
  never a silent infinite hang.

To report a vulnerability, see [`SECURITY.md`](SECURITY.md).

## Roadmap

- [x] Native text, files, and voice over Tailcat
- [x] Wire compatibility with browser `tailcatchat`
- [x] Invite parsing, QR, `--invite` launch
- [x] Web client (wasm transport + Vite) deployable to Vercel
- [ ] Optional encrypted profiles/sync via Neon Postgres (designed — see [`docs/deployment.md`](docs/deployment.md))
- [x] Settings page (notifications, autoplay, downloads, custom DERP map)
- [ ] Phase 2: WebRTC voice/video/screen share over the control stream
- [ ] In-app text-to-speech (Chotu-TTS, sub-1MB ONNX) — see [`docs/tts-voice-cloning.md`](docs/tts-voice-cloning.md)
- [x] Reverse OTP phone verification (WhatsApp Cloud API, zero SMS cost) — see [`docs/phone-verification.md`](docs/phone-verification.md)
- [ ] Peer key allowlisting / approval prompt

## Contributing

Contributions are welcome! Please read [**CONTRIBUTING.md**](CONTRIBUTING.md) and the
[**Code of Conduct**](CODE_OF_CONDUCT.md). Good first issues are labeled
[`good first issue`](../../labels/good%20first%20issue). For larger changes, open an
issue first so we can agree on the approach.

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

Dual-licensed under **[MIT](LICENSE-MIT)** OR **[Apache-2.0](LICENSE-APACHE)**, at
your option. Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this project shall be dual-licensed as above, without any
additional terms or conditions.

## Credits

Standing on the shoulders of:

- [**tailscale/tailcat**](https://github.com/tailscale/tailcat) and
  [**spullara/tailcat-rs**](https://github.com/spullara/tailcat-rs) — the transport.
- [**tailscale/tailcatchat**](https://github.com/tailscale/tailcatchat) — the wire format & UX.
- [**emilk/egui**](https://github.com/emilk/egui) and
  [**heonny/egui-glass**](https://github.com/heonny/egui-glass) — the native UI framework and glass materials.
- [**BoringTun**](https://github.com/cloudflare/boringtun) — WireGuard in userspace.

<div align="center"><sub>Built with Rust. Encrypted by default. No servers in the middle.</sub></div>
