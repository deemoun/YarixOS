#!/bin/sh
set -eu
cd "$(dirname "$0")"
case "${1:-}" in
    --standalone) shift; exec cargo xtask x86-live "$@" ;;
    --native) shift ;;
esac
exec cargo xtask x86-native "$@"
