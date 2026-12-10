#!/bin/sh
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
arch=${YARIX_ARCH:-aarch64}
sdk="$root/target/qt-sdk/$arch"
source="$root/target/qt-sources/hunspell-1.7.2/src/hunspell"
build="$sdk/hunspell"
mkdir -p "$build"
sed 's/#define _LIBCPP_HAS_FILESYSTEM 0/#define _LIBCPP_HAS_FILESYSTEM 1/' "$sdk/stl/qt-site.h" > "$build/hunspell-site.h"
case $arch in
    aarch64) flags=;;
    x86_64) flags="-mcmodel=large -mno-red-zone";;
    *) exit 2;;
esac
for src in "$source"/*.cxx; do
    name=${src##*/}
    clang++ --target="$arch-none-elf" $flags -std=c++17 -Os -ffreestanding \
        -D__YARIXOS__ -D_POSIX_C_SOURCE=200809L -DBUILDING_LIBHUNSPELL -DHUNSPELL_STATIC -DNDEBUG -fno-stack-protector \
        -ffunction-sections -fdata-sections -include "$build/hunspell-site.h" \
        -isystem "${YARIX_CXX_HEADERS:?set YARIX_CXX_HEADERS to the libc++ headers}" \
        -I "$root/ports/qt/runtime-include" -isystem "$root/sdk/c/include" -idirafter "$sdk/stl" -idirafter "$sdk/musl-headers/include" \
        -c "$src" -o "$build/${name%.cxx}.o"
done
"$sdk/llvm-ar" rcs "$sdk/libhunspell-1.7.a" "$build"/*.o
