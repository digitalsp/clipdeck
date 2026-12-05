#!/usr/bin/env bash
set -euo pipefail
umask 077
root=$(cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
uuid=clipdeck@clipdeck.dev
data="${XDG_DATA_HOME:-$HOME/.local/share}"
ext="$data/gnome-shell/extensions/$uuid"
config="${XDG_CONFIG_HOME:-$HOME/.config}"
backup="${XDG_STATE_HOME:-$HOME/.local/state}/clipdeck/toggle-message-tray.json"

cargo build --release --workspace --locked
target=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
install -Dm755 "$target/release/clipdeck" "$HOME/.local/bin/clipdeck.new"
mv -f -- "$HOME/.local/bin/clipdeck.new" "$HOME/.local/bin/clipdeck"
install -Dm644 assets/icons/clipdeck.svg "$data/icons/hicolor/scalable/apps/clipdeck.svg"
for sz in 48 64 128 256 512; do
    install -Dm644 "assets/icons/clipdeck-${sz}.png" "$data/icons/hicolor/${sz}x${sz}/apps/clipdeck.png"
done
install -d -m755 "$data/applications"
bin_escaped=$(printf '%s' "$HOME/.local/bin/clipdeck" | sed 's/[&|\\]/\\&/g')
sed "s|@CLIPDECK_BIN@|$bin_escaped|g" assets/clipdeck.desktop > "$data/applications/clipdeck.desktop.new"
chmod 644 "$data/applications/clipdeck.desktop.new"
mv -f -- "$data/applications/clipdeck.desktop.new" "$data/applications/clipdeck.desktop"
gtk-update-icon-cache -f -t "$data/icons/hicolor" 2>/dev/null || true
update-desktop-database "$data/applications" 2>/dev/null || true
install -Dm644 scripts/clipdeck.service "$config/systemd/user/clipdeck.service"
desktop=${XDG_CURRENT_DESKTOP:-}
if [[ ${desktop,,} == *gnome* && ${XDG_SESSION_TYPE:-} == wayland ]]; then
    install -d "$ext/schemas"
    install -m644 "gnome-extension/$uuid/"{extension.js,metadata.json} "$ext/"
    install -m644 "gnome-extension/$uuid/schemas/"*.xml "$ext/schemas/"
    glib-compile-schemas --strict "$ext/schemas"
    /usr/bin/python3 scripts/keybinding.py install "$backup"
    if ! gnome-extensions enable "$uuid" 2>/dev/null; then
        /usr/bin/python3 - "$uuid" <<'PY'
import sys
from gi.repository import Gio
uuid = sys.argv[1]
s = Gio.Settings.new("org.gnome.shell")
enabled = s.get_strv("enabled-extensions")
if uuid not in enabled:
    enabled.append(uuid)
    s.set_strv("enabled-extensions", enabled)
    Gio.Settings.sync()
PY
        echo 'GNOME Shell Wayland で新規拡張を読み込むため、一度再ログインしてください（次回ログイン時から自動で有効になります）。'
    fi
elif [[ ${XDG_SESSION_TYPE:-} == wayland ]]; then
    echo 'wlroots・KDE では wl-clipboard と貼り付け用ツールを用意し、デスクトップのショートカットに clipdeck toggle を登録してください。'
fi
systemctl --user daemon-reload
systemctl --user enable clipdeck.service
systemctl --user restart clipdeck.service
