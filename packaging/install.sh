#!/usr/bin/env bash
# Install or switch complete, immutable runtime generations.
set -Eeuo pipefail
umask 077
here=$(cd -- "$(dirname -- "$0")" && pwd)
root=$(realpath -m -- "${AGENT_MEMORY_INSTALL_ROOT:-$HOME/.local/opt/agent-memory-kit}")
launcher="$HOME/.local/bin/amk"
export PATH="$HOME/.local/bin:$PATH"

die() { echo "Error: $*" >&2; exit 1; }
switch_link() {
  local scratch
  scratch=$(mktemp -d -- "$(dirname -- "$2")/.amk-switch.XXXXXXXX")
  ln -s -- "$1" "$scratch/link"
  mv -Tf -- "$scratch/link" "$2"
  rmdir -- "$scratch"
}
owned() {
  local path=$1
  [[ "$path" == "$root/runtime/amk" || ( "$path" == "$root/releases/"*/amk && -f "${path%/amk}/RELEASE" ) ]]
}
if [[ ${1:-} == --help ]]; then
  echo 'Usage: ./install.sh [--vault PATH] | --rollback'
  exit 0
fi
mkdir -p "$root/releases" "$HOME/.local/bin"
exec 9>"$root/.release.lock"
flock 9
active=
if [[ -L "$launcher" ]]; then
  active=$(realpath -e -- "$launcher") || die "Broken launcher at $launcher"
  owned "$active" || die "Existing launcher belongs to another installation: $launcher"
elif [[ -e "$launcher" ]]; then
  die "Existing file at $launcher is not a managed link"
fi
if [[ ${1:-} == --rollback ]]; then
  [[ $# == 1 && -n "$active" && -L "$root/previous-release" ]] || die 'No previous runtime available'
  old=$(realpath -e "$root/previous-release")
  owned "$old" && [[ -x "$old" ]] || die 'Invalid previous runtime'
  switch_link "$old" "$launcher"
  echo "Restored $old"
  exit 0
fi
[[ $# == 0 || ( $# == 2 && $1 == --vault && -n $2 ) ]] || die 'Expected --vault PATH or --rollback'
[[ $(uname -sm) == 'Linux x86_64' ]] || die 'Ubuntu x86_64 required'
(cd "$here" && sha256sum --quiet -c MANIFEST.sha256)
version=$(<"$here/VERSION")
[[ $version =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$ ]] || die 'Invalid release identifier'
if command -v basic-memory >/dev/null; then
  [[ $(basic-memory --version) == 'Basic Memory version: 1.1.0' ]] || die 'This package requires Basic Memory 1.1.0'
fi
# The source installer configures the shared vault and the detected clients.
AMK_SETUP_BIN="$here/bin/amk-setup" BASIC_MEMORY_VERSION=1.1.0 UV_PYTHON=3.14 \
  "$here/setup/install.sh" --without-bref "$@"
dest="$root/releases/$version"
if [[ -d "$dest" ]]; then
  cmp "$here/VERSION" "$dest/RELEASE"
  for bin in "$here"/bin/*; do cmp "$bin" "$dest/${bin##*/}"; done
else
  stage=$(mktemp -d "$root/releases/.staging.XXXXXXXX")
  trap 'rm -rf -- "$stage"' EXIT
  install -m755 "$here"/bin/* "$stage/"
  ln "$stage/amk" "$stage/amk-resolve"
  install -m644 "$here/VERSION" "$stage/RELEASE"
  client_path=
  for name in codex copilot node basic-memory git; do
    if cmd=$(type -P "$name"); then client_path+="$(dirname -- "$cmd"):"; fi
  done
  printf '%s\n' "${client_path}$HOME/.local/bin:/usr/bin:/bin" >"$stage/handoff-path"
  mv -T -- "$stage" "$dest"
  trap - EXIT
fi
if [[ "$active" != "$dest/amk" ]]; then
  if [[ -n "$active" ]]; then switch_link "$active" "$root/previous-release"; fi
  switch_link "$dest/amk" "$launcher"
fi
echo "Installed Agent Memory Kit $version at $launcher"
