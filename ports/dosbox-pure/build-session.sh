#!/bin/sh
# Build the guest libretro frontend and link it to the interpreter-only core.
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
root=$port/../..
sdk=$root/sdk/c
target=${YARIX_C_TARGET:-aarch64-none-elf}
arch=${target%%-*}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
flags=
case "$arch" in x86_64) flags="-mcmodel=large -mno-red-zone";; esac
if [ -z "${YARIX_LIBCXX_HEADERS:-}" ]; then
    if command -v xcrun >/dev/null; then
        YARIX_LIBCXX_HEADERS="$(xcrun --show-sdk-path)/usr/include/c++/v1"
    else YARIX_LIBCXX_HEADERS=/usr/include/c++/v1
    fi
fi
export YARIX_LIBCXX_HEADERS
core="$root/target/dosbox-pure/$arch/libdosbox-pure.a"
if [ ! -f "$core" ] || [ -n "$(find "$port/build-core.sh" "$port/prepare-stl.sh" "$port/core-port" "$port/musl-headers" "$port/upstream.zip" "$port/guest-config.patch" "$port/paging.patch" -type f -newer "$core" -print -quit)" ]; then
    "$port/build-core.sh" "$arch"
fi
"$port/build-guest-eh.sh" "$tmp"
"$port/build-guest-stl.sh" "$tmp" "$YARIX_LIBCXX_HEADERS"
"${CLANG:-clang}" --target="$target" $flags -ffreestanding -Os -fdata-sections -ffunction-sections \
    -I"$port/core-port" -I"$tmp/stl" -I"$port/musl-headers/include" -I"$sdk/include" \
    -c "$port/guest-libc.c" -o "$tmp/doslibc.o"
"${CXX_GUEST:-clang++}" --target="$target" $flags -ffreestanding -fno-exceptions -Os \
    -c "$port/guest-runtime.cpp" -o "$tmp/runtime.o"
unzip -p "$port/upstream.zip" dosbox-pure/libretro-common/include/libretro.h > "$tmp/libretro.h"
cp "$port/session.c" "$tmp/session.c"
YARIX_C_FEATURES=dosbox "$sdk/cc" "$tmp/session.c" -o "$1" "$core" "$tmp"/*.o --wrap=main --wrap=exit \
    --eh-frame-hdr '--defsym=__eh_frame_start=ADDR(.eh_frame)' \
    '--defsym=__eh_frame_end=ADDR(.eh_frame)+SIZEOF(.eh_frame)' \
    '--defsym=__eh_frame_hdr_start=ADDR(.eh_frame_hdr)' \
    '--defsym=__eh_frame_hdr_end=ADDR(.eh_frame_hdr)+SIZEOF(.eh_frame_hdr)' --error-limit=0
