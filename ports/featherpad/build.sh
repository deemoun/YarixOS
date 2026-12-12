#!/bin/sh
# Link FeatherPad against the matching native Qt Base, SVG and Hunspell builds.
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
src=${FEATHERPAD_SOURCE:-"$root/Shared/FeatherPad/FeatherPad-1.6.4"}
export YARIX_ARCH="$arch"
: "${YARIX_CXX_HEADERS:=$(xcrun --show-sdk-path)/usr/include/c++/v1}"
export YARIX_CXX_HEADERS
for changes in ports/featherpad/featherpad-1.6.4.patch ports/featherpad/dialog-places.patch; do
    if patch --dry-run -f -p1 -d "$src" < "$changes" >/dev/null; then
        patch -f -p1 -d "$src" < "$changes"
    else
        patch --dry-run -f -R -p1 -d "$src" < "$changes" >/dev/null
    fi
done
cmake -S "$src" -B "$q/editor-$arch" -G Ninja --toolchain "$root/ports/qt/toolchain.cmake" \
    -DCMAKE_FIND_ROOT_PATH="$base;$svg" -DCMAKE_PREFIX_PATH="$base;$svg" \
    -DQt6_DIR="$base/lib/cmake/Qt6" -DQt6Svg_DIR="$svg/lib/cmake/Qt6Svg" \
    -DQT_HOST_PATH="${QT_HOST_PATH:-$q/host-tools}" \
    -DCMAKE_MODULE_PATH="$q/qtbase-everywhere-src-6.8.3/cmake" -DWITHOUT_X11=ON \
    -DPKG_HUNSPELL_VERSION=1.7.2 -DHUNSPELL_LIBRARIES="$sdk/libhunspell-1.7.a" \
    -DHUNSPELL_INCLUDE_DIRS="$q/hunspell-1.7.2/src/hunspell"
cmake --build "$q/editor-$arch" --target featherpad
