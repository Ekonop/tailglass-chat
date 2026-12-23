# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project adheres to
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Web client skeleton (`web/`) targeting Vercel static deployment.
- Settings page.
- Documentation: architecture, deployment (Vercel + Neon), invite URL explainer.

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
