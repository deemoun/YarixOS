#!/bin/sh
# Build and boot in a graphical QEMU window. --no-build uses existing media.
set -eu
cd "$(dirname "$0")"
exec python3 xtask/tests/x86_live.py --interactive "$@"
