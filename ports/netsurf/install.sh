#!/bin/sh
set -eu
arch=${YARIX_C_TARGET:-aarch64-none-elf}
gzip -dc "$(dirname "$0")/packages/dom-${arch%%-*}.gz" > "$1"
