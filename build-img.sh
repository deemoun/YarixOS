#!/bin/sh
set -eu
cd "$(dirname "$0")"
exec cargo xtask image --release --check "$@"
