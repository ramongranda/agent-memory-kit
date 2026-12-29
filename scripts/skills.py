"""Compatibility entry point and client for the native skill manager used by benchmarks."""
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target/debug/amk-skills"


def binary():
    if not BINARY.is_file():
        subprocess.run(["cargo", "build", "--locked", "-p", "amk-setup", "--bin", "amk-skills"], cwd=ROOT, check=True)
    return BINARY


def call(action, payload=None):
    proc = subprocess.run([binary(), action], input=json.dumps(payload, default=str), capture_output=True, text=True)
    if proc.returncode:
        raise ValueError(proc.stderr.strip())
    return json.loads(proc.stdout)


def catalog(root, prefix):
    return {name: (Path(path), digest) for name, (path, digest) in call("catalog", dict(root=root, prefix=prefix)).items()}


def destinations():
    return {name: Path(path) for name, path in call("destinations").items()}


def sync(pack, roots, action):
    return call("sync", [pack, list(roots), action])


if __name__ == "__main__":
    os.execv(binary(), [str(BINARY), *sys.argv[1:]])
