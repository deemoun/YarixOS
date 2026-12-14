#!/bin/sh
# Package the standalone programs. The test-only DSO client needs a staged image.
set -eu
cd "$(dirname "$0")/../.."
case ${1:-} in aarch64|x86_64) arch=$1;;*)exit 2;;esac
out="$PWD/target/native-cxx/$arch"
llvm="$PWD/target/qt-sources/ziglang/lib"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/licenses" "$stage/source"
cp "$out/bin/hzip" "$out/bin/hunzip" "$out/bin/cxxcheck" "$stage/"
cp ports/native-cxx/README.md "$stage/"
printf 'alpha\nalphabet\nalpine\nbeta\nbetter\nyarix\n' > "$stage/words.txt"
cp LICENSE "$stage/licenses/YarixOS"
cp "$out/hunspell-1.7.2"/COPYING* "$stage/licenses/"
cp target/qt-sources/musl-1.2.5/COPYRIGHT "$stage/licenses/musl"
for part in libcxx libcxxabi libunwind;do
    cp "$llvm/$part/LICENSE.TXT" "$stage/licenses/$part"
done
archive=${HUNSPELL_ARCHIVE:-target/qt-sources/hunspell_1.7.2+really1.7.2.orig.tar.gz}
cp "$archive" "$stage/source/"
cp -R ports/native-cxx "$stage/source/"
cp "$out/build/hzip.cxx" "$out/hunspell-1.7.2/src/tools/hunzip.cxx" \
    "$out/hunspell-1.7.2/src/hunspell/hunzip.hxx" "$stage/source/"
COPYFILE_DISABLE=1 tar -czf "target/native-cxx/yarix-cxx-$arch.tar.gz" -C "$stage" \
    hzip hunzip cxxcheck words.txt README.md licenses source
