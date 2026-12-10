#!/bin/sh
# Build against a Debian bookworm sysroot with qtbase5-private-dev.
set -eu
triplet=$1
root=$(cd "$2" && pwd)
out=$3
src=$(cd "$(dirname "$0")" && pwd)
inc=$root/usr/include
qt=$inc/$triplet/qt5
lld="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/rust-lld"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
ln -s "$lld" "$tmp/ld.lld"
clang++ --target="$triplet" --sysroot="$root" -std=c++17 -O2 -fPIC -shared -nostdlib \
    -fno-exceptions -fno-rtti --ld-path="$tmp/ld.lld" -I"$inc/c++/12" -I"$inc/$triplet/c++/12" \
    -I"$qt" -I"$qt/QtCore" -I"$qt/QtGui" -I"$qt/QtGui/5.15.8/QtGui" \
    -I"$qt/QtEventDispatcherSupport/5.15.8/QtEventDispatcherSupport" \
    "$src/window.cpp" "$src/moc_plugin.cpp" -L"$root/usr/lib/$triplet" \
    -lQt5EventDispatcherSupport -lQt5Gui -lQt5Core -l:libstdc++.so.6 -o "$out"
