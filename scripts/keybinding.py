"""通知ショートカットの元の値と、取り除いたキーの位置を保存する。"""

import json
import os
from pathlib import Path
import sys

from gi.repository import Gio

mode, filename = sys.argv[1:]
backup = Path(filename)
settings = Gio.Settings.new("org.gnome.shell.keybindings")
key = "toggle-message-tray"
current = settings.get_strv(key)


def save(keys):
    if not settings.set_strv(key, keys):
        raise SystemExit("通知のショートカットを更新できません")
    Gio.Settings.sync()


if mode == "install":
    filtered = [v for v in current if v.lower() != "<super>v"]
    if filtered != current:
        if not backup.exists():
            backup.parent.mkdir(parents=True, exist_ok=True)
            temporary = backup.with_suffix(".tmp")
            temporary.write_text(json.dumps({
                "before": current,
                "default": settings.get_user_value(key) is None,
            }))
            os.replace(temporary, backup)
        save(filtered)
elif mode == "restore" and backup.exists():
    original = json.loads(backup.read_text())
    before = original["before"]
    filtered = [v for v in before if v.lower() != "<super>v"]
    if current == filtered and original["default"]:
        settings.reset(key)
        Gio.Settings.sync()
    elif current == filtered:
        save(before)
    elif not any(v.lower() == "<super>v" for v in current):
        for index, value in enumerate(before):
            if value.lower() == "<super>v":
                current.insert(index, value)
        save(current)
    backup.unlink()
