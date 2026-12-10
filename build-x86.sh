#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ "${1:-}" = "--native" ]; then
    shift
    exec cargo xtask x86-native "$@"
fi
exec cargo xtask x86-live "$@"
