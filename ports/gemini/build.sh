#!/bin/sh
# Cross-build Gemini Commander with the native Qt Widgets SDK.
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
base="$q/unix-$arch"
export YARIX_ARCH="$arch"
: "${YARIX_CXX_HEADERS:=$(xcrun --show-sdk-path)/usr/include/c++/v1}"
export YARIX_CXX_HEADERS
cmake -S ports/gemini -B "$q/gemini-$arch" -G Ninja --toolchain "$root/ports/qt/toolchain.cmake" \
    -DCMAKE_FIND_ROOT_PATH="$base" -DCMAKE_PREFIX_PATH="$base" \
    -DQt6_DIR="$base/lib/cmake/Qt6" -DQT_HOST_PATH="${QT_HOST_PATH:-$q/host-tools}" \
    -DCMAKE_MODULE_PATH="$q/qtbase-everywhere-src-6.8.3/cmake"
cmake --build "$q/gemini-$arch" --target gemini-commander
mkdir -p "$root/ports/gemini/packages"
gzip -9nc "$q/gemini-$arch/gemini-commander" > "$q/gemini-$arch/gemini.gz"
mv "$q/gemini-$arch/gemini.gz" "$root/ports/gemini/packages/gemini-$arch.gz"
