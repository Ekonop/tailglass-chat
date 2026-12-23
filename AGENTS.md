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
