#!/bin/sh
# Build the interpreter objects for both guests (host execution requires --host-smoke).
set -eu
port=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
root=$(dirname "$(dirname "$port")")
out="$root/target/dosbox-pure"
mkdir -p "$out"
tmp=$(mktemp -d "$out/check.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
unzip -q "$port/upstream.zip" -d "$tmp"
src="$tmp/dosbox-pure"
cd "$src"
if [ "${1:-}" = --host-smoke ]; then
    case $(uname -s) in
        Darwin) core=dosbox_pure_libretro.dylib ;;
        Linux) core=dosbox_pure_libretro.so ;;
        *) echo 'Host test supports macOS and Linux' >&2; exit 1 ;;
    esac
    make -j "${JOBS:-4}" MAKE_CPUFLAGS=-DDISABLE_DYNAREC=1
    "${CC:-cc}" -Ilibretro-common/include "$port/smoke.c" "./$core" -Wl,-rpath,"$src" -o "$tmp/smoke"
    python3 "$port/fixtures.py" "$tmp/games"
    for game in COLOR.COM COLOR.EXE RUN.BAT; do
        mkdir "$tmp/save-$game"
        "$tmp/smoke" "$tmp/games/$game" "$tmp/save-$game"
        echo "$game rendered the expected VGA frame"
    done
fi

patch -p1 < "$port/paging.patch"
rust_host=$(rustc -vV | sed -n 's/^host: //p')
archiver=${LLVM_AR:-$(rustc --print sysroot)/lib/rustlib/$rust_host/bin/llvm-ar}
if [ ! -x "$archiver" ]; then archiver=llvm-ar; fi
for target in aarch64-none-elf x86_64-none-elf; do
    objects="$tmp/$target"
    mkdir "$objects"
    set --
    if [ "$target" = x86_64-none-elf ]; then set -- -mcmodel=large -mno-red-zone; fi
    for unit in core_normal core_full core_simple core_prefetch flags modrm; do
        "${CXX_GUEST:-clang++}" --target="$target" "$@" -std=gnu++11 -Os \
            -ffreestanding -fexceptions -fno-stack-protector -ffunction-sections \
            -D__LIBRETRO__ -DDISABLE_DYNAREC=1 -I"$port/include" -I"$root/sdk/c/include" \
            -Iinclude -c "src/cpu/$unit.cpp" -o "$objects/$unit.o"
    done
    "$archiver" --format=gnu rcs "$objects/interpreters.a" "$objects"/*.o
    mv "$objects/interpreters.a" "$out/$target-interpreters.a"
done
