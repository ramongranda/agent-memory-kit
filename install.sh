#!/usr/bin/env bash
set -Eeuo pipefail

PROJECT_NAME="${AGENT_MEMORY_PROJECT:-global}"
VAULT_PATH="${AGENT_MEMORY_VAULT:-$HOME/Obsidian/SharedAgentMemory}"
BASIC_MEMORY_VERSION="${BASIC_MEMORY_VERSION:-1.1.0}"
BREF_REF="${BREF_REF:-v0.4.9}"
RUST_TOOLCHAIN="${RUST_TOOLCHAIN:-nightly-2026-12-29}"
INSTALL_ROOT="${AGENT_MEMORY_INSTALL_ROOT:-$HOME/.local/opt/agent-memory-kit}"
CONFIG_ROOT="${XDG_CONFIG_HOME:-$HOME/.config}"
DATA_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}"
CACHE_ROOT="${XDG_CACHE_HOME:-$HOME/.cache}/agent-memory-kit"
INSTALL_BREF=1
INSTALL_AMK=0

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"

usage() {
  cat <<'USAGE'
Usage: ./install.sh [--vault PATH] [--without-bref] [--help]

Install a local Basic Memory project and configure detected MCP clients.
By default, also builds Bref and installs a user-level desktop launcher.

Options:
  --vault PATH   Use PATH instead of ~/Obsidian/SharedAgentMemory
  --without-bref Configure the shared memory backend without installing Bref
  --with-amk     Install the optional scoped CLI and MCP server (requires cargo)
  --help         Show this help

Environment overrides:
  AGENT_MEMORY_PROJECT       Basic Memory project name (default: global)
  BASIC_MEMORY_VERSION       Basic Memory version to install if missing
  BREF_REF                   Bref git tag or ref
  RUST_TOOLCHAIN             Rust toolchain used to build Bref
  AGENT_MEMORY_INSTALL_ROOT  User-level installation directory
USAGE
}

fail() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

while (($#)); do
  case "$1" in
    --vault)
      (($# >= 2)) || fail "--vault requires a path"
      VAULT_PATH="$2"
      shift 2
      ;;
    --with-amk)
      INSTALL_AMK=1
      shift
      ;;
    --without-bref)
      INSTALL_BREF=0
      shift
      ;;
    --help|-h)
      usage
      exit 0
      ;;
    *)
      fail "unknown option: $1 (use --help)"
      ;;
  esac
done

[[ "$PROJECT_NAME" =~ ^[a-zA-Z0-9][a-zA-Z0-9_-]*$ ]] || fail "invalid project name"
VAULT_PATH="$(realpath -m -- "$VAULT_PATH")"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

install_bref_build_dependencies() {
  [[ -r /etc/os-release ]] || fail "cannot identify this Linux distribution"
  # shellcheck disable=SC1091
  . /etc/os-release
  case "${ID:-} ${ID_LIKE:-}" in
    *ubuntu*|*debian*|*linuxmint*) ;;
    *) fail "Bref's automated build currently targets Ubuntu and Debian-based systems with apt" ;;
  esac
  command -v apt-get >/dev/null || fail "apt-get is required to install Bref build dependencies"
  command -v sudo >/dev/null || fail "sudo is required to install Bref build dependencies"

  printf 'Installing Bref build dependencies with apt...\n'
  sudo -v
  sudo apt-get update
  sudo apt-get install -y \
    build-essential \
    ca-certificates \
    curl \
    fonts-noto-color-emoji \
    git \
    libfontconfig-dev \
    libfreetype-dev \
    libvulkan-dev \
    libwayland-dev \
    libxcb-xkb-dev \
    libxcb1-dev \
    libxkbcommon-dev \
    libxkbcommon-x11-dev \
    pkg-config
}

ensure_uv() {
  if command -v uv >/dev/null; then
    return
  fi

  command -v curl >/dev/null || fail "curl is required to install uv"
  local temp_dir
  temp_dir="$(mktemp -d)"
  curl -fsSL https://astral.sh/uv/install.sh -o "$temp_dir/uv-install.sh"
  if sh "$temp_dir/uv-install.sh"; then
    :
  else
    local status=$?
    rm -rf -- "$temp_dir"
    return "$status"
  fi
  rm -rf -- "$temp_dir"
  export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
  command -v uv >/dev/null || fail "uv installation completed but uv is not on PATH"
}

ensure_basic_memory() {
  ensure_uv
  if ! command -v basic-memory >/dev/null; then
    printf 'Installing Basic Memory %s with uv...\n' "$BASIC_MEMORY_VERSION"
    uv tool install "basic-memory==$BASIC_MEMORY_VERSION"
  else
    printf 'Using existing Basic Memory at %s\n' "$(command -v basic-memory)"
  fi
  BASIC_MEMORY_BIN="$(command -v basic-memory)"
}

prepare_vault() {
  local projects_json
  projects_json="$(basic-memory project list --local --json)"
  if python3 - "$projects_json" "$PROJECT_NAME" "$VAULT_PATH" <<'PY'
import json
import os
import sys

data = json.loads(sys.argv[1])
name, expected = sys.argv[2], os.path.realpath(sys.argv[3])
project = next((p for p in data.get("projects", []) if p.get("name") == name), None)
if project is None:
    raise SystemExit(3)
actual = os.path.realpath(os.path.expanduser(project.get("local_path") or project.get("path") or ""))
if actual != expected:
    print(f"Project {name!r} already points to {actual}, not {expected}.", file=sys.stderr)
    print("No existing project path was changed. Choose another project name or move it explicitly.", file=sys.stderr)
    raise SystemExit(2)
print(f"Using Basic Memory project {name!r} at {expected}")
PY
  then
    :
  else
    local status=$?
    if ((status == 3)); then
      basic-memory project add "$PROJECT_NAME" "$VAULT_PATH" --local
    else
      exit "$status"
    fi
  fi
  mkdir -p "$VAULT_PATH/Global" "$VAULT_PATH/Projects" \
    "$VAULT_PATH/Environment" "$VAULT_PATH/Handovers"
  local policy="$VAULT_PATH/Global/Agent Memory Policy.md"
  if [[ ! -e "$policy" ]]; then
    install -m 0644 "$SCRIPT_DIR/templates/agent-memory-policy.md" "$policy"
  fi
}

preflight_clients() {
  CODEX_MEMORY_STATE=absent
  if command -v codex >/dev/null; then
    CODEX_MEMORY_STATE="$(codex mcp list --json | python3 "$SCRIPT_DIR/scripts/check-codex-mcp.py" "$BASIC_MEMORY_BIN" "$PROJECT_NAME")"
  fi
  if has_copilot; then
    python3 "$SCRIPT_DIR/scripts/merge-copilot-mcp.py" "$HOME/.copilot/mcp-config.json" "$BASIC_MEMORY_BIN" "$PROJECT_NAME" --check
  fi
}

has_copilot() {
  command -v copilot >/dev/null || {
    command -v code >/dev/null && code --list-extensions 2>/dev/null | grep -ix 'github\.copilot-chat' >/dev/null
  }
}

configure_codex() {
  command -v codex >/dev/null || return 0
  if [[ "$CODEX_MEMORY_STATE" == absent ]]; then
    codex mcp add --env BASIC_MEMORY_NO_PROMOS=1 basic-memory -- \
      "$BASIC_MEMORY_BIN" mcp --project "$PROJECT_NAME"
  fi
  python3 "$SCRIPT_DIR/scripts/merge-instructions.py" \
    "$HOME/.codex/AGENTS.md" "$SCRIPT_DIR/templates/shared-memory-instructions.md" --project "$PROJECT_NAME"
}

configure_copilot() {
  has_copilot || return 0

  python3 "$SCRIPT_DIR/scripts/merge-copilot-mcp.py" \
    "$HOME/.copilot/mcp-config.json" "$BASIC_MEMORY_BIN" "$PROJECT_NAME"
  python3 "$SCRIPT_DIR/scripts/merge-instructions.py" \
    "$HOME/.copilot/copilot-instructions.md" "$SCRIPT_DIR/templates/shared-memory-instructions.md" --project "$PROJECT_NAME"
}

install_bref() {
  install_bref_build_dependencies

  if ! command -v rustup >/dev/null; then
    local temp_dir
    temp_dir="$(mktemp -d)"
    curl -fsSL https://sh.rustup.rs -o "$temp_dir/rustup-init.sh"
    if sh "$temp_dir/rustup-init.sh" -y --profile minimal --default-toolchain none; then
      :
    else
      local status=$?
      rm -rf -- "$temp_dir"
      return "$status"
    fi
    rm -rf -- "$temp_dir"
    export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
  fi

  command -v git >/dev/null || fail "git is required to retrieve Bref"
  rustup toolchain install "$RUST_TOOLCHAIN" --profile minimal

  local source_dir="$CACHE_ROOT/bref-$BREF_REF"
  mkdir -p "$CACHE_ROOT" "$INSTALL_ROOT/bref"
  if [[ ! -d "$source_dir/.git" ]]; then
    git clone --depth 1 --branch "$BREF_REF" \
      https://github.com/alarboulletmarin/bref.git "$source_dir"
  else
    git -C "$source_dir" fetch --depth 1 origin "refs/tags/$BREF_REF:refs/tags/$BREF_REF"
    git -C "$source_dir" checkout --detach "$BREF_REF"
  fi

  cargo "+$RUST_TOOLCHAIN" install --path "$source_dir" --locked \
    --root "$INSTALL_ROOT/bref" --force

  mkdir -p "$HOME/.local/bin"
  cat > "$HOME/.local/bin/bref" <<EOF
#!/usr/bin/env sh
exec "$INSTALL_ROOT/bref/bin/bref" "\$@"
EOF
  chmod 0755 "$HOME/.local/bin/bref"

  local icon_dir="$DATA_ROOT/icons/hicolor/scalable/apps"
  local apps_dir="$DATA_ROOT/applications"
  mkdir -p "$icon_dir" "$apps_dir" "$CONFIG_ROOT/bref"
  install -m 0644 "$source_dir/dev.andrea.Bref.svg" "$icon_dir/dev.andrea.Bref.svg"
  sed \
    -e "s|^Exec=bref --capture$|Exec=$HOME/.local/bin/bref --capture|" \
    -e "s|^Exec=bref$|Exec=$HOME/.local/bin/bref|" \
    -e "s|^Icon=dev.andrea.Bref$|Icon=$icon_dir/dev.andrea.Bref.svg|" \
    "$source_dir/dev.andrea.Bref.desktop" > "$apps_dir/dev.andrea.Bref.desktop"

  local bref_config="$CONFIG_ROOT/bref/config"
  if [[ ! -f "$bref_config" ]]; then
    printf '%s\n' "$VAULT_PATH" > "$bref_config"
  elif [[ "$(head -n 1 "$bref_config")" != "$VAULT_PATH" ]]; then
    printf 'Bref already has a different vault configured in %s; leaving it unchanged. Open %s in Bref to use this vault.\n' \
      "$bref_config" "$VAULT_PATH"
  fi
}

printf 'Shared vault: %s\n' "$VAULT_PATH"
ensure_basic_memory
preflight_clients
prepare_vault
configure_codex
configure_copilot
if ((INSTALL_AMK)); then
  "$SCRIPT_DIR/scripts/install-runtime.sh"
fi

if ((INSTALL_BREF)); then
  install_bref
else
  printf 'Skipped Bref installation.\n'
fi

printf '\nInstallation complete.\n'
printf 'Basic Memory project: %s\n' "$PROJECT_NAME"
printf 'Markdown vault: %s\n' "$VAULT_PATH"
printf 'Other MCP clients: see %s/docs/clients.md\n' "$SCRIPT_DIR"
