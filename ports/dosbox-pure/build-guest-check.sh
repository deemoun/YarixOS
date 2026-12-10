#!/bin/sh
# Build an ELF executable for the guest. Never execute the compiled code here.
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
sdk=$port/../../sdk/c
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unzip -q "$port/upstream.zip" 'dosbox-pure/include/*' 'dosbox-pure/src/cpu/flags.cpp' \
    'dosbox-pure/src/cpu/lazyflags.h' -d "$tmp"
src="$tmp/dosbox-pure"
(cd "$src" && patch -s -p1 < "$port/paging.patch")
target=${YARIX_C_TARGET:-aarch64-none-elf}
flags=
case "$target" in x86_64-*) flags="-mcmodel=large -mno-red-zone";; esac
for unit in "$src/src/cpu/flags.cpp" "$port/guest-flags.cpp"; do
    "${CXX_GUEST:-clang++}" --target="$target" $flags -std=gnu++11 -Os \
        -ffreestanding -ffunction-sections -fdata-sections -fno-stack-protector \
        -D__LIBRETRO__ -DDISABLE_DYNAREC=1 -I"$src/include" -I"$src/src/cpu" \
        -I"$port/include" -I"$sdk/include" -c "$unit" -o "$tmp/$(basename "$unit").o"
done
"$port/build-guest-eh.sh" "$tmp"
if [ -n "${YARIX_LIBCXX_HEADERS:-}" ]; then
    "$port/build-guest-stl.sh" "$tmp" "$YARIX_LIBCXX_HEADERS"
fi
"$sdk/cc" "$port/guest-check.cpp" -o "$1" "$tmp"/*.o --eh-frame-hdr \
    '--defsym=__eh_frame_start=ADDR(.eh_frame)' \
    '--defsym=__eh_frame_end=ADDR(.eh_frame)+SIZEOF(.eh_frame)' \
    '--defsym=__eh_frame_hdr_start=ADDR(.eh_frame_hdr)' \
    '--defsym=__eh_frame_hdr_end=ADDR(.eh_frame_hdr)+SIZEOF(.eh_frame_hdr)'
