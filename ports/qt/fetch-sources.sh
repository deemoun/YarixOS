#!/bin/sh
# Populate the Qt port build cache with pinned upstream source archives.
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
dest=${1:-"$root/target/qt-sources"}
mkdir -p "$dest"
cd "$dest"
work=$(mktemp -d .fetch.XXXXXX)
trap 'rm -rf "$work"' EXIT
fetch() {
    url=$1
    archive=${url##*/}
    sum=$2
    if ! printf '%s  %s\n' "$sum" "$archive" | shasum -a 256 -c --status 2>/dev/null; then
        curl -fLsS --retry 3 -o "$work/$archive" "$url"
        (cd "$work" && printf '%s  %s\n' "$sum" "$archive" | shasum -a 256 -c)
        mv "$work/$archive" "$archive"
    fi
    if [ ! -d "$3" ]; then
        tar xf "$archive" -C "$work"
        mv "$work/$3" "$3"
    fi
}
qt=https://download.qt.io/archive/qt/6.8/6.8.3/submodules
fetch "$qt/qtbase-everywhere-src-6.8.3.tar.xz" 56001b905601bb9023d399f3ba780d7fa940f3e4861e496a7c490331f49e0b80 qtbase-everywhere-src-6.8.3
fetch "$qt/qtsvg-everywhere-src-6.8.3.tar.xz" 35eb516460f00f264eb504baa253432384351cf23fb9980a5857190e8deef438 qtsvg-everywhere-src-6.8.3
fetch 'https://deb.debian.org/debian/pool/main/h/hunspell/hunspell_1.7.2+really1.7.2.orig.tar.gz' 11ddfa39afe28c28539fe65fc4f1592d410c1e9b6dd7d8a91ca25d85e9ec65b8 hunspell-1.7.2
fetch 'https://deb.debian.org/debian/pool/main/m/musl/musl_1.2.5.orig.tar.gz' a9a118bbe84d8764da0ea0d28b3ab3fae8477fc7e4085d90102b8596fc7c75e4 musl-1.2.5
# This wheel contains the LLVM libc++, libc++abi and libunwind source trees.
# Extract just the sources. The selected wheel is identical on all build hosts.
wheel=ziglang-0.16.0-py3-none-macosx_12_0_arm64.whl
if [ ! -d ziglang/lib/libcxx ]; then
    if [ ! -f "$wheel" ]; then
        python3 -m pip download --no-deps --only-binary=:all: --platform macosx_12_0_arm64 \
            --dest "$work" ziglang==0.16.0
        mv "$work/$wheel" "$wheel"
    fi
    printf '%s  %s\n' b61e5413c49508d9d62e5dcea543e3af491594154d74a00ff52f84ed508260cc "$wheel" | shasum -a 256 -c
    unzip -q "$wheel" 'ziglang/lib/libcxx/*' 'ziglang/lib/libcxxabi/*' 'ziglang/lib/libunwind/*' -d "$work"
    mv "$work/ziglang" ziglang
fi
