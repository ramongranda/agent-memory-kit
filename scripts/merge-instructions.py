#!/usr/bin/env python3
"""Insert or refresh one managed instruction block without replacing user rules."""

from __future__ import annotations

import argparse
import shutil
import re
from pathlib import Path

BEGIN = "<!-- BEGIN agent-memory-kit managed section -->"
END = "<!-- END agent-memory-kit managed section -->"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("target", type=Path)
    parser.add_argument("template", type=Path)
    parser.add_argument("--project", default="global")
    args = parser.parse_args()

    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]*", args.project):
        parser.error("invalid project name")
    target = args.target.expanduser()
    block = args.template.read_text(encoding="utf-8").strip().replace("{{project}}", args.project)
    if BEGIN not in block or END not in block:
        parser.error("template is missing the managed block markers")

    target.parent.mkdir(parents=True, exist_ok=True)
    if not target.exists():
        target.write_text(block + "\n", encoding="utf-8")
        print(f"Created {target}")
        return 0

    original = target.read_text(encoding="utf-8")
    has_begin = BEGIN in original
    has_end = END in original
    if has_begin != has_end:
        parser.error(f"{target} has an incomplete managed block; leaving it unchanged")

    if has_begin:
        start = original.index(BEGIN)
        finish = original.index(END, start) + len(END)
        updated = original[:start] + block + original[finish:]
    else:
        backup = target.with_name(target.name + ".agent-memory-kit.bak")
        if not backup.exists():
            shutil.copy2(target, backup)
            print(f"Backed up existing instructions to {backup}")
        prefix = original.rstrip()
        updated = (prefix + "\n\n" if prefix else "") + block + "\n"

    if updated != original:
        target.write_text(updated, encoding="utf-8")
        print(f"Updated {target}")
    else:
        print(f"Already up to date: {target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
