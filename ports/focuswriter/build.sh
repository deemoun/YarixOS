#!/bin/sh
# Link FocusWriter against the matching native Qt Base, SVG and Hunspell builds.
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
cd "$root"
arch=${1:?usage: build.sh aarch64|x86_64}
case $arch in aarch64|x86_64) ;; *) exit 2;; esac
q="$root/target/qt-sources"
# The bootstrap may stage CMake and Ninja locally on hosts without either tool.
if ! command -v cmake >/dev/null 2>&1; then PATH="$q/build-tools/cmake/data/bin:$PATH"; fi
if ! command -v ninja >/dev/null 2>&1; then
    for dir in "$q"/build-tools/ninja-*.data/scripts; do
        if [ -x "$dir/ninja" ]; then PATH="$dir:$PATH"; break; fi
    done
fi
export PATH
sdk="$root/target/qt-sdk/$arch"
base="$q/unix-$arch"
svg="$q/svg-$arch"
export YARIX_ARCH="$arch"
: "${YARIX_CXX_HEADERS:=$(xcrun --show-sdk-path)/usr/include/c++/v1}"
export YARIX_CXX_HEADERS
work="$root/target/focuswriter"
mkdir -p "$work"
archive="$work/source.tar.xz"
tmp=$(mktemp -d "$work/stage.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
sha=bed10689b25458f76e0d37d9810dd7422ed35e62338c2ac181f0b39e7e2f5dc4
if [ ! -f "$archive" ]; then
    curl -fsSL --retry 3 https://deb.debian.org/debian/pool/main/f/focuswriter/focuswriter_1.8.11.orig.tar.xz -o "$tmp/source"
    echo "$sha  $tmp/source" | shasum -a 256 -c -
    mv "$tmp/source" "$archive"
fi
echo "$sha  $archive" | shasum -a 256 -c -
src="$work/src-$arch"
patchfile="$root/ports/focuswriter/yarix.patch"
if ! cmp -s "$patchfile" "$src/.applied"; then
    tar -xf "$archive" -C "$tmp" --strip-components=1
    patch -f -p1 -d "$tmp" < "$patchfile"
    cp "$patchfile" "$tmp/.applied"
    rm -rf "$src"
    mv "$tmp" "$src"
    touch "$src/CMakeLists.txt"
fi
cmake -S "$src" -B target/focuswriter/native-$arch -G Ninja --toolchain "$root/ports/qt/toolchain.cmake" \
    -DCMAKE_FIND_ROOT_PATH="$base;$svg" -DCMAKE_PREFIX_PATH="$base;$svg" \
    -DQt6_DIR="$base/lib/cmake/Qt6" -DQT_HOST_PATH="$q/host-tools" \
    -DCMAKE_MODULE_PATH="$q/qtbase-everywhere-src-6.8.3/cmake" \
    -DYARIX_VIEWER="$root/ports/focuswriter" -DYARIX_QT="$q" -DYARIX_SDK="$sdk" -DCMAKE_BUILD_TYPE=Release
cmake --build "target/focuswriter/native-$arch" --target focuswriter -j 7
touch "$root/target/focuswriter/native-$arch/viewer"
