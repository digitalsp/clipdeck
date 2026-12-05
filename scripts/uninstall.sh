#!/usr/bin/env bash
set -euo pipefail
purge=false
case "${1:-}" in
    '') ;;
    --purge) purge=true ;;
    *) echo '使い方: uninstall.sh [--purge]' >&2; exit 2 ;;
esac
if (( $# > 1 )); then exit 2; fi
root=$(cd -- "$(dirname -- "$0")/.." && pwd)
uuid=clipdeck@clipdeck.dev
data="${XDG_DATA_HOME:-$HOME/.local/share}"
ext="$data/gnome-shell/extensions/$uuid"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
state="${XDG_STATE_HOME:-$HOME/.local/state}/clipdeck"
if [[ -e "$config/systemd/user/clipdeck.service" ]]; then
    systemctl --user disable --now clipdeck.service
    rm -f -- "$config/systemd/user/clipdeck.service"
    systemctl --user daemon-reload
fi
if [[ -d "$ext" ]]; then
    gnome-extensions disable "$uuid" 2>/dev/null || true
    /usr/bin/python3 - "$uuid" <<'PY'
import sys
from gi.repository import Gio
uuid = sys.argv[1]
s = Gio.Settings.new("org.gnome.shell")
enabled = s.get_strv("enabled-extensions")
if uuid in enabled:
    s.set_strv("enabled-extensions", [v for v in enabled if v != uuid])
    Gio.Settings.sync()
PY
    rm -f -- "$ext/"{metadata.json,extension.js} "$ext/schemas/"{gschemas.compiled,org.gnome.shell.extensions.clipdeck.gschema.xml}
    rmdir -- "$ext/schemas" "$ext"
fi
if [[ -f "$state/toggle-message-tray.json" ]]; then
    /usr/bin/python3 "$root/scripts/keybinding.py" restore "$state/toggle-message-tray.json"
    rmdir --ignore-fail-on-non-empty "$state"
fi
rm -f -- "$HOME/.local/bin/clipdeck"
rm -f -- "$data/icons/hicolor/scalable/apps/clipdeck.svg" "$data/applications/clipdeck.desktop"
for sz in 48 64 128 256 512; do
    rm -f -- "$data/icons/hicolor/${sz}x${sz}/apps/clipdeck.png"
done
gtk-update-icon-cache -f -t "$data/icons/hicolor" 2>/dev/null || true
update-desktop-database "$data/applications" 2>/dev/null || true
if [[ $purge == true ]]; then
    rm -rf -- "$data/clipdeck" "$config/clipdeck"
fi
