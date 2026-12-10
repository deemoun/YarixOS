#!/bin/sh
# Compile the runtime for the single-thread guest exception check.
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
sdk="$port/../../sdk/c"
out=$1
target=${YARIX_C_TARGET:-aarch64-none-elf}
flags=
case "$target" in x86_64-*) flags="-mcmodel=large -mno-red-zone";; esac
compile() {
    file=$1
    shift
    "${CLANG:-clang}" --target="$target" $flags -Os -ffunction-sections -fdata-sections \
        -funwind-tables -ffreestanding -DNDEBUG -I"$port/unwind-port" -I"$port/include" \
        -I"$sdk/include" -I"$port/unwind/include" "$@" -c "$file" -o "$out/$(basename "$file").o"
}
for f in libunwind.cpp UnwindLevel1.c UnwindLevel1-gcc-ext.c UnwindRegistersSave.S UnwindRegistersRestore.S; do
    compile "$port/unwind/src/$f" -D_LIBUNWIND_IS_BAREMETAL -D_LIBUNWIND_HAS_NO_THREADS \
        -D_LIBUNWIND_IS_NATIVE_ONLY -fno-exceptions -fno-rtti
done
for f in exception typeinfo dynamic_cast stdexcept memory auxhelper; do
    compile "$port/cxxrt/src/$f.cc" -std=c++17 -fexceptions -funwind-tables -fno-threadsafe-statics \
        -DLIBCXXRT_NO_DEFAULT_TERMINATE_DIAGNOSTICS -DLIBCXXRT_NO_EMERGENCY_MALLOC
done
