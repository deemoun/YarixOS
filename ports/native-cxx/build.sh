#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
arch=${1:-}
case "$arch" in aarch64|x86_64);;*) echo "expected aarch64 or x86_64" >&2;exit 2;;esac
sdk="$PWD/target/sdk/$arch"
if [ ! -x "$sdk/bin/yarix-c++" ]; then sdk/install "$arch" --cxx; fi
out="$PWD/target/native-cxx/$arch"
mkdir -p "$out" "$out/bin" "$PWD/target/native-cxx/lib/$arch"
archive=${HUNSPELL_ARCHIVE:-target/qt-sources/hunspell_1.7.2+really1.7.2.orig.tar.gz}
echo "11ddfa39afe28c28539fe65fc4f1592d410c1e9b6dd7d8a91ca25d85e9ec65b8  $archive" | shasum -a256 -c -
tar xzf "$archive" -C "$out"
# getbuf() closes the stream at EOF even if the entire first buffer is unread.
header="$out/hunspell-1.7.2/src/hunspell/hunzip.hxx"
sed 's/return fin.is_open();/return bufsiz >= 0;/' "$header" > "$header.new"
mv "$header.new" "$header"
# The decoder holds three 64 KiB buffers, plus another 64 KiB in getline.
# Keep its lifetime scoped to main, with storage on the guest heap.
cli="$out/hunspell-1.7.2/src/tools/hunzip.cxx"
sed -e 's|#include <stdio.h>|#include <memory>\
#include <stdio.h>|' -e 's/  Hunzip h(/  auto h = std::make_unique<Hunzip>(/' \
    -e 's/h\.is_open()/h->is_open()/g' -e 's/h\.getline(/h->getline(/g' "$cli" > "$cli.new"
mv "$cli.new" "$cli"
tools=$PWD/target/qt-sources/build-tools
if ! command -v cmake >/dev/null;then PATH="$tools/cmake/data/bin:$PATH";fi
if ! command -v ninja >/dev/null;then
    for dir in "$tools"/ninja-*.data/scripts;do PATH="$dir:$PATH";done
fi
export PATH
cmake -G Ninja -S ports/native-cxx -B "$out/build" --toolchain "$sdk/yarix.cmake" \
    -DCMAKE_BUILD_TYPE=MinSizeRel -DSOURCE="$out/hunspell-1.7.2/src" \
    -DCMAKE_RUNTIME_OUTPUT_DIRECTORY="$out/bin" -DCMAKE_LIBRARY_OUTPUT_DIRECTORY="$PWD/target/native-cxx/lib/$arch"
cmake --build "$out/build" -j4
