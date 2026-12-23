# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project adheres to
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Web client skeleton (`web/`) targeting Vercel static deployment.
- Settings page.
- Documentation: architecture, deployment (Vercel + Neon), invite URL explainer.
- `chat-ui-eframe` motion: per-item spring enter, FLIP layout glide, smooth
  lerped scrolling, animated connection status dot, and painted delivery ticks
  (spinner / drawn check / error shake).
- Typing indicator: new `typing` envelope metadata on control port 100
  (`chat_core::wire::Meta::Typing`) with a 4-second expiry and
  `Snapshot::peer_typing`. The eframe composer sends throttled typing signals
  and the header shows "Peer is typing…".
- Native voice notes: record from the eframe composer (mono 48 kHz PCM encoded
  to WebM/Opus via `chat_core::voice`) and play received notes back.
- Retry button on failed outgoing messages (`Session::retry`).
- Leave room / New room / Start room controls in the eframe sidebar
  (`Session::leave_room` / `new_room`).
- Peer-switch confirmation dialog when another peer connects
  (`Session::accept_peer` / `decline_peer`, `Snapshot::pending_peer`).
- Native contacts list and 30-second presence lease renewal using the desktop
  account session. `chat_auth::sign_in` now returns `Account { handle, token }`.

### Removed
- Native rust-glass chat client `crates/chat-ui` (binary `tailglass-chat`) removed.
  `crates/chat-ui-eframe` (binary `tailglass-chat-egui`) is now the only native
  client. Known feature-parity gap vs. the removed client:
  - Diagnostics badge (Direct UDP / DERP Relayed + latency) — the eframe client
    shows connection state but not the latency badge.

### Changed
- `scripts/install.sh` now builds and installs `tailglass-chat-egui`
  (previously `tailglass-chat`).

## [0.1.0] - 2026-12-23

### Added
- Native Linux chat client (`tailglass-chat`) on `rust-glass` with `tailcat` transport.
- Wire-compatible `TCH1` codec for ports 1/100/101/102/103.
- Invite parsing/generation (`tc…`, `#invite=`, query fallback) and QR.
- Bidirectional Port 100 handshake.
- Text messaging, file transfers (inline image previews), push-to-talk voice notes
  encoded as WebM/Opus.
- Diagnostics badge (Direct UDP / DERP Relayed + latency).
- Linux desktop notifications, connector `scripts/install.sh`, AppImage-ready build.

### Security
- Addresses masked in logs; strict inbound bounds; filename sanitization; `0600`
  identity files.
