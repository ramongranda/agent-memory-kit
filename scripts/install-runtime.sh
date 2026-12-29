#!/usr/bin/env bash
set -euo pipefail
repo_dir="$(cd -- "$(dirname -- "$0")/.." && pwd)"
binary="$(command -v basic-memory)"
python_bin="$(dirname -- "$(realpath "$binary")")/python"
"$python_bin" -c 'from fastmcp import FastMCP; from mcp import ClientSession'
cargo build --manifest-path "$repo_dir/Cargo.toml" --locked --release
runtime_dir="${AGENT_MEMORY_INSTALL_ROOT:-$HOME/.local/opt/agent-memory-kit}/runtime"
mkdir -p "$runtime_dir" "$HOME/.local/bin"
install -m 755 "$repo_dir/target/release/amk" "$runtime_dir/amk-resolve"
install -m 644 "$repo_dir"/amk_runtime/*.py "$runtime_dir/"
python3 - "$python_bin" "$runtime_dir" "$HOME/.local/bin/amk" <<'PY'
import os, shlex, sys
from pathlib import Path
python, runtime, target = sys.argv[1:]
script = '#!/bin/sh\nexec '+shlex.join([python,str(Path(runtime)/'app.py')])+' "$@"\n'
path=Path(target)
if path.exists() and path.read_text()!=script:
    sys.exit(f"Conflicting launcher at {path}")
path.write_text(script)
os.chmod(path,0o755)
PY
