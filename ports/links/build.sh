#!/bin/sh
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
sdk=$port/../../sdk/c
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
case "${YARIX_C_TARGET:-}" in x86_64-*) cpu_flags="-mcmodel=large -mno-red-zone";; *) cpu_flags=;; esac
for src in "$port"/upstream/*.c "$port"/render.c; do
    "${CLANG:-clang}" --target="${YARIX_C_TARGET:-aarch64-none-elf}" $cpu_flags -ffreestanding -ffunction-sections -fdata-sections \
        -fno-stack-protector -Os -DHAVE_CONFIG_H -I"$sdk/include" -I"$port" -I"$port/upstream" \
        -include "$port/libc.h" -c "$src" -o "$tmp/$(basename "$src" .c).o"
done
"$sdk/cc" "$port/entry.c" -o "$1" "$tmp"/*.o
