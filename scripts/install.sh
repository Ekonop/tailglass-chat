#!/usr/bin/env bash
# Install Tailglass Chat for the current user (no root required).
#
# Builds a release binary if needed, then installs:
#   ~/.local/bin/tailglass-chat-egui
#   ~/.local/share/applications/tailglass-chat-egui.desktop
#   ~/.local/share/icons/hicolor/<n>x<n>/apps/tailglass-chat-egui.png
#
# Legacy artifacts of the removed rust-glass client (`tailglass-chat`) are
# cleaned up.
#
# Usage:
#   ./scripts/install.sh             # build if needed, then install
#   ./scripts/install.sh --no-build  # install an existing target/release binary
#   ./scripts/install.sh --uninstall
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_SRC="$ROOT/target/release/tailglass-chat-egui"
BIN_DST="$HOME/.local/bin/tailglass-chat-egui"
LAUNCHER_DST="$HOME/.local/bin/tailglass-launch"
DESKTOP_DST="$HOME/.local/share/applications/tailglass-chat-egui.desktop"
ICON_ROOT="$HOME/.local/share/icons/hicolor"
ICON_SRC="$ROOT/assets/tailglass-chat.png"
ICON_NAME="tailglass-chat-egui"

# Remove artifacts of the removed rust-glass client (binary `tailglass-chat`).
cleanup_legacy() {
    rm -f "$HOME/.local/bin/tailglass-chat" \
          "$HOME/.local/share/applications/tailglass-chat.desktop" \
          "$ICON_ROOT"/*/apps/tailglass-chat.png 2>/dev/null || true
}

if [[ "${1:-}" == "--uninstall" ]]; then
    rm -f "$BIN_DST" "$DESKTOP_DST" "$LAUNCHER_DST"
    cleanup_legacy
    rm -f "$ICON_ROOT"/*/apps/"$ICON_NAME".png 2>/dev/null || true
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$HOME/.local/share/applications" || true
    echo "Uninstalled tailglass-chat-egui."
    exit 0
fi

if [[ "${1:-}" != "--no-build" ]]; then
    echo "Building release binary..."
    ( cd "$ROOT" && cargo build --release --bin tailglass-chat-egui )
fi

if [[ ! -x "$BIN_SRC" ]]; then
    echo "error: $BIN_SRC not found; run without --no-build" >&2
    exit 1
fi

echo "Installing binary -> $BIN_DST"
install -Dm755 "$BIN_SRC" "$BIN_DST"
install -Dm755 "$ROOT/scripts/launch.sh" "$LAUNCHER_DST"
cleanup_legacy

if [[ -f "$ICON_SRC" ]]; then
    for s in 512 256 128 64 48 32; do
        dir="$ICON_ROOT/${s}x${s}/apps"
        mkdir -p "$dir"
        if command -v python3 >/dev/null 2>&1 && python3 -c "import PIL" 2>/dev/null; then
            python3 -c "from PIL import Image; Image.open('$ICON_SRC').resize(($s,$s), Image.LANCZOS).save('$dir/$ICON_NAME.png')"
        else
            cp "$ICON_SRC" "$dir/$ICON_NAME.png"
        fi
    done
fi

mkdir -p "$(dirname "$DESKTOP_DST")"
# Use the absolute binary path: desktop launchers (plasmashell, GNOME Shell) do
# not inherit the login shell PATH, so a bare "tailglass-chat-egui" may not resolve.
cat > "$DESKTOP_DST" <<DESK
[Desktop Entry]
Type=Application
Name=Tailglass Chat
GenericName=Peer-to-peer chat
Comment=Encrypted, serverless peer-to-peer chat over Tailcat
TryExec=$BIN_DST
Exec="$LAUNCHER_DST" "$BIN_DST" %U
Icon=$ICON_NAME
Terminal=false
Categories=Network;InstantMessaging;Chat;
Keywords=chat;p2p;tailcat;wireguard;encrypted;
StartupNotify=false
StartupWMClass=tailglass-chat-egui
DESK

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$HOME/.local/share/applications" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$ICON_ROOT" >/dev/null 2>&1 || true
# Refresh the KDE application menu so the entry appears without a logout.
if command -v kbuildsycoca6 >/dev/null 2>&1; then kbuildsycoca6 >/dev/null 2>&1 || true;
elif command -v kbuildsycoca5 >/dev/null 2>&1; then kbuildsycoca5 >/dev/null 2>&1 || true; fi

echo "Installed. Launch from your app menu (Tailglass Chat) or run: tailglass-chat-egui"
echo "Make sure ~/.local/bin is on your PATH."
