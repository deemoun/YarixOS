#!/bin/sh
set -eu
arch=${1:?architecture}
root=$(CDPATH= cd -- "$(dirname "$0")/../../.." && pwd)
cd "$root"
q="$root/target/qt-sources"
export PATH="$q/build-tools/cmake/data/bin:$q/build-tools/ninja-1.11.1.4.data/scripts:$PATH"
export YARIX_ARCH="$arch" YARIX_CXX_HEADERS="${YARIX_CXX_HEADERS:-$(xcrun --show-sdk-path)/usr/include/c++/v1}"
base="$q/unix-$arch"
out="$root/target/dbus-native/$arch"
cmake -S ports/dbus/echo -B "$out/echo" -G Ninja --toolchain "$root/ports/qt/toolchain.cmake" \
    -DQt6_DIR="$base/lib/cmake/Qt6" -DDBus1_DIR="$out/sdk/lib/cmake/DBus1" \
    -DCMAKE_MODULE_PATH="$q/qtbase-everywhere-src-6.8.3/cmake" -DCMAKE_PREFIX_PATH="$base" \
    -DCMAKE_FIND_ROOT_PATH="$base" -DQT_HOST_PATH="$q/host-tools"
cmake --build "$out/echo"
package="$root/ports/dbus/packages/$arch/qt-dbus-echo.gz"
gzip -nc -9 "$out/echo/qt-dbus-echo" > "$out/qt-dbus-echo.gz"
mv "$out/qt-dbus-echo.gz" "$package"
gzip -nc -9 "$out/echo/desktop-services" > "$out/desktop-services.gz"
mv "$out/desktop-services.gz" "$root/ports/dbus/packages/$arch/desktop-services.gz"
