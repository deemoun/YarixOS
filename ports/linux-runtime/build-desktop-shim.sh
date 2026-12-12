#!/bin/sh
set -eu
cd "$(dirname "$0")"
obj=$(mktemp)
trap 'rm -f "$obj"' EXIT
arch=${1:-aarch64}
case "$arch" in aarch64|x86_64) ;; *) exit 2 ;; esac
clang --target="$arch-linux-gnu" -Os -fPIC -ffreestanding -c desktop-spawn.c -o "$obj"
lld="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/rust-lld"
"$lld" -flavor gnu -shared -soname libyarix-desktop.so -o "$arch/lib/libyarix-desktop.so" "$obj"
clang --target="$arch-linux-gnu" -Os -ffreestanding -fno-stack-protector -c open-cli.c -o "$obj"
"$lld" -flavor gnu -static -e _start -o "$arch/open-cli" "$obj"
clang --target="$arch-linux-gnu" -Os -ffreestanding -fno-stack-protector -c app-command.c -o "$obj"
"$lld" -flavor gnu -static -e _start -o "$arch/app-command" "$obj"
