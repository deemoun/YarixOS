#!/bin/sh
set -eu
# A relative device allows captured games to keep turning at desktop edges.
export YARIX_GAME_MOUSE="${YARIX_GAME_MOUSE:-1}"
export YARIX_LAUNCH_DIR="$PWD"
cd "$(dirname "$0")"

if ! command -v qemu-system-aarch64 >/dev/null 2>&1; then
    echo "Install qemu-system-aarch64 first (on macOS: brew install qemu)." >&2
    exit 1
fi
exec cargo xtask run "$@"
