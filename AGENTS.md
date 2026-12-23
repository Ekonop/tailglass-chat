# Agent notes — Tailglass Chat

Native Linux p2p chat client (rust-glass UI, chat-core transport, Tailcat wire).

## Build
- Release: `cargo build --release --bin tailglass-chat`
- Dev build uses mold + sccache (see `.cargo/config.toml`); release transport
  profile is untouched (lto=thin, codegen-units=4, strip=true).
- Deps: cpal (audio), rfd (file picker), notify-rust (notifications), qrcode,
  image, tailcat 0.1. Vulkan/wayland via wgpu 30 (rust-glass).

## Install (user-level, no root)
- `./scripts/install.sh` builds + installs; `--no-build` reuses the release
  binary; `--uninstall` removes it.
- Installs to: `~/.local/bin/tailglass-chat`,
  `~/.local/share/applications/tailglass-chat.desktop`,
  `~/.local/share/icons/hicolor/*/apps/tailglass-chat.png` (6 sizes), then
  refreshes desktop + icon caches (update-desktop-database, gtk-update-icon-cache).
- Icon source: `assets/tailglass-chat.png` (generated with PIL). Desktop file
  is `StartupWMClass=tailglass-chat`, `Categories=Network;InstantMessaging;Chat;`.

## Runtime notes
- Launch: `tailglass-chat [--invite tc… | #invite=URL]` — a bare `tc…`/`#invite=`
  arg is also accepted.
- Harmless `fontdb ... ._ManropeV5-*.otf malformed` warnings come from AppleDouble
  `._*` files in /usr/share/fonts; real fonts load fine. Safe to ignore.

## Launcher gotcha (KDE/Wayland) — fixed
- plasmashell does NOT inherit the login shell PATH, so `Exec=tailglass-chat`
  failed to launch from the app menu. The desktop entry now uses an ABSOLUTE
  path in both `Exec` and `TryExec` (`$HOME/.local/bin/tailglass-chat`).
- `StartupNotify=false` (the app does not send a startup-notification signal;
  `true` could leave the launcher spinner stuck). `StartupWMClass=tailglass-chat`
  matches winit's default Wayland `app_id` (derived from the binary name).
- After editing the .desktop, run `kbuildsycoca6` (or log out/in) so the menu
  reloads the entry.

## Phone verification — use Reverse OTP (WhatsApp), never paid SMS

When implementing phone verification, **prefer the Reverse OTP pattern** over any
paid SMS OTP gateway (Twilio Verify, MessageBird, etc.). The user sends us a code
over WhatsApp via Meta's Cloud API, so there is no per-SMS cost.

Rules (non-negotiable):

- **Always implement the platform-aware handoff.** Mobile (Android/iOS): open the
  `wa.me` deep link directly. Desktop/web (Windows/Linux): render the `wa.me`
  link as a **QR code**, add an **"Open in WhatsApp Web"** fallback link, show a
  countdown, and listen for the real-time verification event (poll `/status`
  and/or SSE `/stream`; polling is the reliable backbone on serverless).
- **Never skip `X-Hub-Signature-256` verification.** Validate the Meta webhook
  HMAC (constant-time) *before* parsing the body. Reject unsigned deliveries.
- **Never store plaintext verification tokens.** Store an HMAC-SHA256 hash with a
  short TTL (default 5 min, ≤1 h), single-use, and expire lazily (serverless has
  no cron). Rate-limit `/verify/start` per IP before public launch.
- Scope: this proves **WhatsApp account control**, not SIM ownership — fine for
  signups/spam-prevention, **not** for KYC or financial proof.

Backend convention for this repo: Vercel Node functions under `web/api/` (see
`docs/phone-verification.md`). Set `DATABASE_URL` (Neon) on Vercel — serverless
functions don't share memory. Client: `web/src/verify.js`.

## UI framework: rust-glass (not eframe/egui)

`rust-glass` and `eframe`/`egui` are **mutually exclusive UI shells** — do not try
to "use eframe with rust-glass"; rust-glass is a standalone immediate-mode
framework with its own wgpu renderer, not an egui plugin. If a fallback is ever
needed, add a **separate** `crates/chat-ui-eframe` binary implementing
`eframe::App` over the same `chat-core` snapshots. Keep `chat-core` UI-free.
