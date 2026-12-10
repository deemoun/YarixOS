#!/bin/sh
# Optional STL smoke test with the LLVM libc++ headers from the build toolchain.
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
out=$1
headers=$2
target=${YARIX_C_TARGET:-aarch64-none-elf}
arch=${target%%-*}
flags=
case $arch in x86_64) flags="-mcmodel=large -mno-red-zone";; esac
musl="$port/musl-headers"
"$port/prepare-stl.sh" "$out/stl" "$headers" "$arch"
for src in "$port/libcxx/src/string.cpp" "$port/libcxx/src/stdexcept.cpp" "$port/cxx-smoke.cpp"; do
    "${CXX_GUEST:-clang++}" --target="$target" $flags -std=c++17 -Os -ffreestanding \
        -ffunction-sections -fdata-sections -fexceptions -funwind-tables -D_LIBCPP_BUILDING_LIBRARY -D_GNU_SOURCE \
        -include "$out/stl/site.h" -isystem "$headers" -idirafter "$out/stl" \
        -idirafter "$musl/include" -idirafter "$port/unwind-port" -idirafter "$port/include" \
        -idirafter "$port/../../sdk/c/include" -c "$src" -o "$out/$(basename "$src").o"
done
