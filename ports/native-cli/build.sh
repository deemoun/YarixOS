#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
case ${1:-} in aarch64|x86_64) arch=$1;; *) echo "usage: $0 aarch64|x86_64" >&2; exit 2;; esac
sdk/install "$arch"
sdk=$PWD/target/sdk/$arch
src=$PWD/target/native-cli/sources
out=$PWD/target/native-cli/$arch
mkdir -p "$src" "$out"
extract() {
    test -f "$1" || { echo "Missing source archive $1" >&2; exit 1; }
    printf '%s  %s\n' "$2" "$1" | shasum -a 256 -c -
    tar -xf "$1" -C "$src"
}
extract "${PKGCONF_ARCHIVE:-target/player-sources/pkgconf.tar.xz}" 3a9080ac51d03615e7c1910a0a2a8df08424892b5f13b0628a204d3fcce0ea8b
extract "${ZLIB_ARCHIVE:-target/player-sources/freetype-VER-2-13-3/subprojects/packagecache/zlib-1.3.1.tar.gz}" 9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23
tools=$PWD/target/qt-sources/build-tools
if ! command -v cmake >/dev/null; then PATH="$tools/cmake/data/bin:$PATH";fi
if ! command -v ninja >/dev/null; then
    for dir in "$tools"/ninja-*.data/scripts;do PATH="$dir:$PATH";done
fi
if [ -z "${YARIX_PKGCONF:-}" ] && ! command -v pkgconf >/dev/null;then
    export YARIX_PKGCONF="$PWD/target/player-sources/pkgconf-2.3.0/build/bin/pkgconf"
fi
export PATH
cmake -G Ninja -S ports/native-cli -B "$out" --toolchain "$sdk/yarix.cmake" -DCMAKE_BUILD_TYPE=MinSizeRel -DSOURCES="$src"
cmake --build "$out" -j4
cmake --install "$out" --prefix "$out/stage"
