#!/bin/sh
# Build and boot in a graphical QEMU window. --no-build uses existing media.
set -eu
cd "$(dirname "$0")"
case "${1:-}" in
    --standalone) shift; exec python3 xtask/tests/x86_live.py --interactive "$@" ;;
    --native) shift ;;
esac
exec python3 xtask/tests/x86_live.py --native --interactive "$@"
