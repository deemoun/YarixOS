#!/bin/sh
set -eu
arch=${1:?architecture}; source=${2:?extracted dbus-1.16.2 directory}
root=$(CDPATH= cd -- "$(dirname "$0")/../../.." && pwd)
cd "$root"
python3 ports/dbus/native/build-client.py "$arch" "$source"
q="$root/target/qt-sources"
export PATH="$q/build-tools/cmake/data/bin:$q/build-tools/ninja-1.11.1.4.data/scripts:$PATH"
export YARIX_ARCH="$arch" YARIX_CXX_HEADERS="${YARIX_CXX_HEADERS:-$(xcrun --show-sdk-path)/usr/include/c++/v1}"
base="$root/target/dbus-native/$arch/sdk"
cmake -S "$q/qtbase-everywhere-src-6.8.3" -B "$q/unix-$arch" -DDBus1_DIR="$base/lib/cmake/DBus1" -DFEATURE_dbus_linked=ON
cmake --build "$q/unix-$arch" --target DBus -j 6
