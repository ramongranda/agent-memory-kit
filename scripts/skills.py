"""Manage reviewed AMK and optional SkyVektor skills using only the standard library."""

import argparse
import hashlib
import json
import os
import shutil
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKS = {
    "amk": "guide recall learn correction recipes handoff history maintenance onboarding",
    "skyvektor": "guide inspect automate test verify recover teach compare diagnose",
}
FILES = {"SKILL.md", "agents/openai.yaml"}
OWNER = ".amk-skills-v1"


def destinations():
    home = Path.home()
    return {
        "codex": Path(os.environ.get("CODEX_HOME", home / ".codex")) / "skills",
        "copilot": Path(os.environ.get("COPILOT_HOME", home / ".copilot")) / "skills",
        "claude": Path(os.environ.get("CLAUDE_CONFIG_DIR", home / ".claude"))
        / "skills",
        "opencode": Path(os.environ.get("XDG_CONFIG_HOME", home / ".config"))
        / "opencode/skills",
    }


def digest(folder, installed=False):
    expected = FILES | {"agents"}
    if installed:
        expected = expected | {OWNER}
    if folder.is_symlink() or not folder.is_dir():
        raise ValueError(f"Expected a real directory at {folder}")
    paths = list(folder.rglob("*"))
    if (
        any(p.is_symlink() for p in paths)
        or {p.relative_to(folder).as_posix() for p in paths} != expected
    ):
        raise ValueError(f"Unexpected or missing files in {folder}")
    if any(not p.is_file() for p in paths if p != folder / "agents"):
        raise ValueError(f"Invalid file in {folder}")
    hashes = [hashlib.sha256((folder / f).read_bytes()).digest() for f in sorted(FILES)]
    return hashlib.sha256(b"".join(hashes)).hexdigest()


def catalog(root, prefix):
    base = root / "skills"
    names = {prefix + "-" + suffix for suffix in PACKS[prefix].split()}
    if base.is_symlink() or {p.name for p in base.iterdir()} != names:
        raise ValueError(f"Unexpected skill set in {base}")
    result = {}
    for name in sorted(names):
        folder = base / name
        fingerprint = digest(folder)
        lines = (folder / "SKILL.md").read_text(encoding="utf-8").splitlines()
        if (
            len(lines) < 7
            or lines[:2] != ["---", "name: " + name]
            or lines[3] != "---"
            or not lines[2].startswith("description: ")
            or not isinstance(json.loads(lines[2][13:]), str)
            or len(lines[2]) < 40
            or len(lines[2]) > 1039
            or not lines[5].startswith("# ")
        ):
            raise ValueError(f"Invalid frontmatter or instructions for {name}")
        ui = (folder / "agents/openai.yaml").read_text(encoding="utf-8")
        if f"Use ${name} " not in ui:
            raise ValueError(f"Wrong invocation in {name}")
        result[name] = (folder, fingerprint)
    return result


def sync(pack, roots, action):
    changes = []
    for base in dict.fromkeys(roots):
        if not base.is_absolute() or base.is_symlink():
            raise ValueError(f"Unsafe destination {base}")
        for name, (src, wanted) in pack.items():
            dest = base / name
            if dest.is_symlink():
                raise ValueError(f"Refusing link {dest}")
            exists = dest.exists()
            if exists:
                current = digest(dest, installed=True)
                if (dest / OWNER).read_text() != name + " " + current:
                    raise ValueError(f"Unmanaged or locally edited skill {dest}")
                if action != "remove" and current == wanted:
                    continue
                if action == "install":
                    raise ValueError(f"Use update for {dest}")
            elif action == "remove":
                continue
            if action == "check":
                raise ValueError(f"Missing or outdated skill {dest}")
            changes.append((src, dest, wanted, exists))

    # Check every destination before changing any profile.
    for src, dest, wanted, exists in changes:
        dest.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            new = Path(tmp) / "new"
            old = Path(tmp) / "old"
            if action != "remove":
                shutil.copytree(src, new, symlinks=True)
                if digest(new) != wanted:
                    raise ValueError("Source changed during installation")
                (new / OWNER).write_text(dest.name + " " + wanted)
            if exists:
                dest.rename(old)
            try:
                if exists and (old / OWNER).read_text() != dest.name + " " + digest(
                    old, installed=True
                ):
                    raise ValueError(f"Changed during installation: {dest}")
                if action != "remove":
                    new.rename(dest)
            except BaseException:
                if exists:
                    old.rename(dest)
                raise
    return len(changes)


def main():
    clients = destinations()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "action", choices=["validate", "install", "update", "check", "remove"]
    )
    parser.add_argument(
        "--skyvektor", type=Path, help="Also include this trusted SkyVektor checkout"
    )
    parser.add_argument("--client", choices=clients, action="append")
    args = parser.parse_args()
    pack = catalog(ROOT, "amk")
    if args.skyvektor:
        pack.update(catalog(args.skyvektor.resolve(), "skyvektor"))
    changed = 0
    if args.action != "validate":
        if not args.client:
            parser.error("Choose at least one --client")
        changed = sync(pack, [clients[name] for name in args.client], args.action)
    print(json.dumps({"action": args.action, "skills": len(pack), "changed": changed}))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        raise SystemExit(str(error)) from None
