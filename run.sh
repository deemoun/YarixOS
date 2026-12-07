#!/bin/sh
set -eu
export YARIX_LAUNCH_DIR="$PWD"
cd "$(dirname "$0")"

if ! command -v qemu-system-aarch64 >/dev/null 2>&1; then
    echo "Install qemu-system-aarch64 first (on macOS: brew install qemu)." >&2
    exit 1
fi
exec cargo xtask run "$@"
