#!/usr/bin/env python3
"""cargo metadata からバイナリ配布用のサードパーティライセンス一覧を生成する。"""

import json
import subprocess
import sys
from pathlib import Path

out_path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("dist/THIRD-PARTY-NOTICES.txt")
raw = subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked"],
    text=True,
)
meta = json.loads(raw)
packages = sorted(
    (p for p in meta["packages"] if p.get("source") is not None),
    key=lambda p: (p["name"].lower(), p["version"]),
)

lines = [
    "ClipDeck Third-Party Software Notices",
    "=====================================",
    "",
    "This binary distribution statically links the following open-source Rust crates:",
    "",
]
for pkg in packages:
    name = pkg["name"]
    version = pkg["version"]
    lic = pkg.get("license") or "Unknown"
    repo = pkg.get("repository") or pkg.get("homepage") or ""
    authors = ", ".join(pkg.get("authors") or [])
    entry = f"- {name} {version} — {lic}"
    if repo:
        entry += f" ({repo})"
    lines.append(entry)
    if authors:
        lines.append(f"  Authors: {authors}")

out_path.parent.mkdir(parents=True, exist_ok=True)
out_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
