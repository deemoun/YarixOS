#!/bin/sh
# Build the native ELF startup, C runtime and compositor library for CMake.
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
cd "$root"
arch=${YARIX_ARCH:-aarch64}
case "$arch" in
    aarch64) target=aarch64-unknown-none; flags=;;
    x86_64) target=${YARIX_RUST_TARGET:-x86_64-unknown-none}; flags="-mno-red-zone -mcmodel=large";;
    *) exit 2;;
esac
out=${YARIX_RUNTIME_DIR:-"$root/target/qt-sdk/$arch"}
mkdir -p "$out"
if [ -z "${YARIX_RUNTIME_DIR:-}" ]; then
    cargo build --locked --release --target "$target" --target-dir "$out/cargo" -p yarix-c --features window
    cp "$out/cargo/$target/release/libyarix_c.a" "$out/"
    for src in open stdio strings; do
        clang --target="$arch-none-elf" $flags -DUNIX -ffreestanding -Os -fno-stack-protector \
            -ffunction-sections -fdata-sections -Isdk/c/include -c "sdk/c/src/$src.c" -o "$out/$src.o"
    done
fi
host=$(rustc -vV | sed -n 's/^host: //p')
ln -sf "$(rustc --print sysroot)/lib/rustlib/$host/bin/rust-lld" "$out/ld.lld"

# The pinned toolchain has llvm-tools; the alternate x86 rustc can lack them.
llvmtools="$(env -u RUSTUP_TOOLCHAIN rustc --print sysroot)/lib/rustlib/$host/bin"
ln -sf "$llvmtools/llvm-ar" "$out/llvm-ar"
ln -sf "$llvmtools/llvm-ar" "$out/llvm-ranlib"

if [ -n "${YARIX_CXX_HEADERS:-}" ]; then
    ports/dosbox-pure/prepare-stl.sh "$out/stl" "$YARIX_CXX_HEADERS" "$arch"
    # Qt uses wide strings and futures even in its public headers.
    sed -E 's/(#define _LIBCPP_HAS_(WIDE_CHARACTERS|THREADS|THREAD_API_PTHREAD)) 0/\1 1/' \
        "$out/stl/site.h" > "$out/stl/qt-site.tmp"
    if ! cmp -s "$out/stl/qt-site.tmp" "$out/stl/qt-site.h"; then
        mv "$out/stl/qt-site.tmp" "$out/stl/qt-site.h"
    else
        rm "$out/stl/qt-site.tmp"
    fi
fi

# Qt uses standard integer format macros and other ISO C declarations absent
# from the small guest SDK. Generate target-specific fallback headers only.
musl="$root/target/qt-sources/musl-1.2.5"
if [ -d "$musl" ]; then
    mkdir -p "$out/musl-build"
    (cd "$out/musl-build" &&
        "$musl/configure" --prefix=/ --target="$arch-linux-musl" CC="clang --target=$arch-none-elf" &&
        make install-headers DESTDIR="$out/musl-headers")
fi

if [ -d "$out/musl-headers/include" ]; then
    clang --target="$arch-none-elf" $flags -ffreestanding -Os -fno-stack-protector \
        -I"$out/musl-headers/include" -c ports/qt/pthread.c -o "$out/pthread.o"
    "$out/llvm-ar" rcs "$out/libpthread.a" "$out/pthread.o"
fi
if [ -d "$musl" ]; then
    "$root/ports/qt/build-libc.sh" "$out" "$flags"
fi
