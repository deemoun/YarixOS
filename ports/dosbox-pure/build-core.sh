#!/bin/sh
# Compile all upstream translation units as native guest objects.
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
root="$port/../.."
arch=$1
headers=${YARIX_LIBCXX_HEADERS:?set YARIX_LIBCXX_HEADERS to libc++ include/c++/v1}
flags=
case $arch in x86_64) flags="-mcmodel=large -mno-red-zone";; aarch64) ;; *) exit 2;; esac
out="$root/target/dosbox-pure/$arch"
mkdir -p "$out"
tmp=$(mktemp -d "$out/build.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
"$port/prepare-stl.sh" "$tmp/stl" "$headers" "$arch"
unzip -q "$port/upstream.zip" -d "$tmp"
cd "$tmp/dosbox-pure"
patch -s -p1 < "$port/paging.patch"
patch -s -p1 < "$port/guest-config.patch"
cp "$port/core-port/guest_threads.h" include/dbp_threads.h
for unit in *.cpp src/*.cpp src/*/*.cpp src/*/*/*.cpp; do
    obj=$(echo "$unit" | tr / _)
    "${CXX_GUEST:-clang++}" --target="$arch-none-elf" $flags -std=gnu++17 -Os \
        -ffreestanding -funwind-tables -fexceptions -fno-stack-protector -ffunction-sections \
        -fdata-sections -DNDEBUG -D_GNU_SOURCE -D__unix__ -D__LIBRETRO__ -DDISABLE_DYNAREC=1 -DC_DBP_SUPPORT_MIDI_ADLIB=1 \
        -include "$tmp/stl/site.h" -isystem "$headers" -Iinclude -idirafter "$port/core-port" \
        -idirafter "$tmp/stl" -idirafter "$port/musl-headers/include" -idirafter "$port/unwind-port" \
        -idirafter "$port/include" -idirafter "$root/sdk/c/include" -c "$unit" -o "$tmp/$obj.o"
done
musl="$port/musl-headers"
mkdir "$tmp/libc"
for unit in "$musl"/src/string/*.c "$musl"/src/ctype/*.c "$musl"/src/stdlib/*.c "$musl"/src/prng/*.c; do
    "${CLANG:-clang}" --target="$arch-none-elf" $flags -Os -ffreestanding -fno-stack-protector \
        -ffunction-sections -fdata-sections -D_GNU_SOURCE -I"$musl/src/include" -I"$musl/src/internal" \
        -I"$musl/arch/$arch" -I"$tmp/stl" -I"$musl/include" -c "$unit" -o "$tmp/libc/$(basename "$unit").o"
done
cd "$root"
host=$(rustc -vV | sed -n 's/^host: //p')
"$(env -u RUSTUP_TOOLCHAIN rustc --print sysroot)/lib/rustlib/$host/bin/llvm-ar" rcs "$tmp/core.a" "$tmp"/*.o "$tmp/libc"/*.o
mv "$tmp/core.a" "$out/libdosbox-pure.a"
