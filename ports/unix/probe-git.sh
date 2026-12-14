#!/bin/sh
# Compile representative modern Git translation units without linking host tools.
set -eu
cd "$(dirname "$0")/../.."
case ${1:-} in aarch64|x86_64) arch=$1;; *) exit 2;;esac
sdk=$PWD/target/sdk/$arch
cache=$PWD/target/unix
out=$cache/$arch/git-modern
mkdir -p "$out"
archive=$cache/git-2.48.1.tar.xz
if ! test -f "$archive";then
    curl -fsSL https://www.kernel.org/pub/software/scm/git/git-2.48.1.tar.xz -o "$archive"
fi
printf '%s  %s\n' 1c5d545f5dc1eb51e95d2c50d98fdf88b1a36ba1fa30e9ae5d5385c6024f82ad "$archive" | shasum -a256 -c -
tar -xf "$archive" -C "$out"
src=$out/git-2.48.1
failed=0
for f in object wrapper block-sha1/sha1 sha256/block/sha256 git builtin/init-db builtin/hash-object read-cache lockfile object-file path ${GIT_EXTRA_UNITS:-};do
    "$sdk/bin/yarix-cc" -Os -I"$src/compat/regex" -I"$src" -I"$PWD/target/native-cli/$arch/stage/include" \
        -idirafter "$sdk/cxx/musl-headers/include" -DNO_OPENSSL -DNO_CURL -DNO_GETTEXT -DSHA1_BLK -DSHA256_BLK \
        '-DGIT_HTML_PATH="/share/doc/git"' '-DGIT_INFO_PATH="/share/info"' '-DGIT_MAN_PATH="/share/man"' \
        -c "$src/$f.c" -o "$out/$(basename "$f").o" || failed=1
done
test "$failed" = 0 || exit 1
mkdir -p "$cache/$arch/bin"
"$sdk/bin/yarix-cc" -Os -I"$src/compat/regex" -I"$src" -I"$PWD/target/native-cli/$arch/stage/include" \
    -idirafter "$sdk/cxx/musl-headers/include" -DNO_OPENSSL -DNO_CURL -DNO_GETTEXT -DSHA1_BLK -DSHA256_BLK \
    -c ports/unix/git/hash.c -o "$out/main.o"
"$sdk/bin/yarix-cc" -Wl,-s "$out/main.o" "$out/object.o" "$out/object-file.o" "$out/sha1.o" \
    "$out/sha256.o" "$out/wrapper.o" -o "$cache/$arch/bin/git-hash-object"
