"""通知ショートカットの元の値と、取り除いたキーの位置を保存する。"""

import json
import os
from pathlib import Path
import sys
import tempfile

from gi.repository import Gio

if len(sys.argv) != 3 or sys.argv[1] not in ("install", "restore"):
    raise SystemExit("使い方: keybinding.py <install|restore> <backup_file>")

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
            backup.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            os.chmod(backup.parent, 0o700)
            payload = json.dumps({
                "before": current,
                "default": settings.get_user_value(key) is None,
            })
            fd, tmp_name = tempfile.mkstemp(
                prefix=f".{backup.name}.",
                dir=backup.parent,
            )
            try:
                os.fchmod(fd, 0o600)
                with os.fdopen(fd, "w", encoding="utf-8") as handle:
                    handle.write(payload)
                    handle.flush()
                    os.fsync(handle.fileno())
                os.replace(tmp_name, backup)
            except BaseException:
                try:
                    os.unlink(tmp_name)
                except OSError:
                    pass
                raise
        save(filtered)
elif mode == "restore" and backup.exists():
    original = json.loads(backup.read_text(encoding="utf-8"))
    if (
        not isinstance(original, dict)
        or not isinstance(original.get("before"), list)
        or not all(isinstance(v, str) for v in original["before"])
        or not isinstance(original.get("default"), bool)
    ):
        raise SystemExit("バックアップファイルの形式が不正です")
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
