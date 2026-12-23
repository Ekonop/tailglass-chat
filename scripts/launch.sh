#!/usr/bin/env bash
# Single-instance lock for the Tailglass desktop client (tailglass-chat-egui).
# The desktop entry launches the app through this wrapper.
set -euo pipefail

state_dir="${XDG_RUNTIME_DIR:-${XDG_CONFIG_HOME:-"$HOME/.config"}}/tailglass-chat"
(umask 077 && mkdir -p -- "$state_dir")

# flock holds the lock while the app runs. Its children, including the
# sign-in browser, should not keep the lock after the app exits.
exec flock --nonblock --conflict-exit-code 0 --close "$state_dir/launcher.lock" "$@"
