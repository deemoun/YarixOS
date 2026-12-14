#!/bin/sh
# Build optional static tools. Keep each target's configured sources separate.
set -eu
cd "$(dirname "$0")/../.."
case ${1:-} in aarch64|x86_64) arch=$1;; *) echo "usage: $0 aarch64|x86_64" >&2;exit 2;;esac
root=$PWD
sdk=$root/target/sdk/$arch
stage=$root/target/native-cli/$arch/stage
test -f "$stage/lib/pkgconfig/zlib.pc" || ports/native-cli/build.sh "$arch"
sdk/install "$arch" --cxx
ports/unix/probe-git.sh "$arch"
cc=$sdk/bin/yarix-cc
headers=$sdk/cxx/musl-headers/include
port=$root/ports/unix/nano
cache=$root/target/unix
out=$cache/$arch
src=$out/src
mkdir -p "$src" "$out/bin" "$out/licenses"
fetch(){
    if ! test -f "$cache/$1";then
        curl -fsSL "$3" -o "$cache/$1.$arch.tmp"
        printf '%s  %s\n' "$2" "$cache/$1.$arch.tmp" | shasum -a256 -c -
        mv "$cache/$1.$arch.tmp" "$cache/$1"
    fi
    printf '%s  %s\n' "$2" "$cache/$1" | shasum -a256 -c -
    tar -xf "$cache/$1" -C "$src"
}
fetch git-0.99.tar.gz 4085b45b6f8a3c92e18829c18f0261d056c19bd3df180c03919a19185a8d3d49 https://codeload.github.com/git/git/tar.gz/refs/tags/v0.99
fetch nano.tar 86f3442768bd2873cec693f83cdf80b4b444ad3cc14760b74361474fc87a4526 https://deb.debian.org/debian/pool/main/n/nano/nano_7.2.orig.tar.xz
# Native link, stat and chmod support lets the original Git sources build unchanged.
cp "$root/target/qt-sources/musl-1.2.5/COPYRIGHT" "$out/licenses/musl"
cp "$src/git-0.99/COPYING" "$out/licenses/Git"
cp "$src/nano-7.2/COPYING" "$out/licenses/nano"
export YARIX_PKG_CONFIG_PATH=$stage/lib/pkgconfig
if test -x "$root/target/player-sources/pkgconf-2.3.0/build/bin/pkgconf";then
    export YARIX_PKGCONF=${YARIX_PKGCONF:-$root/target/player-sources/pkgconf-2.3.0/build/bin/pkgconf}
fi
for dir in "$root"/target/qt-sources/build-tools/ninja-*.data/scripts;do PATH="$dir:$PATH";done
meson_setup(){
    if command -v meson >/dev/null;then meson setup "$@"
    else python3 target/player-sources/meson-1.7.2/meson.py setup "$@";fi
}
meson_setup --reconfigure "$out/commands" ports/unix --cross-file "$sdk/yarix.ini" -Dc_args="-idirafter $headers"
ninja -C "$out/commands"
cp "$out/commands/git" "$out/commands/unixcheck" "$out/bin/"
"$cc" -Os -Wl,-s -idirafter "$headers" ports/unix/compatcheck.c -lc -lqt_c -lpthread -o "$out/bin/compatcheck"
nano=$src/nano-7.2
mkdir -p "$out/editor"
cd "$out/editor"
"$cc" -Os -idirafter "$headers" -c "$port/ansi.c" -o ansi.o
"$cc" --ar rcs libyarixansi.a ansi.o
CURSES_LIB_NAME=yarixansi CURSES_LIB_WIDE=yes YARIX_LIBS="-lc -lqt_c -lpthread" CURSES_LIB=-lyarixansi YARIX_LDFLAGS="-L$PWD" \
 YARIX_CFLAGS="-Os -I$port -idirafter $headers" "$sdk/bin/yarix-configure" "$nano/configure" \
 --enable-utf8 --disable-nls --disable-libmagic
grep -q '^#define ENABLE_UTF8 1' config.h
# Compile musl glob against guest DIR and stat layouts. fnmatch only used
# the Linux-private locale header for MB_CUR_MAX, supplied by our stdlib.
regex=$root/target/qt-sources/musl-1.2.5/src/regex
sed '/#include "locale_impl.h"/d' "$regex/fnmatch.c" > fnmatch.c
echo 'char *__strchrnul(const char *, int);' > private.h
for unit in fnmatch.c "$regex/glob.c";do
    "$cc" -Os -include private.h -DPATH_MAX=4096 -idirafter "$headers" -c "$unit" -o "$(basename "$unit").o"
done
# Only the required gnulib replacements, with the same regex ABI as the editor.
set --
for f in regex getopt getopt1 malloc/dynarray_resize;do
    obj=$(basename "$f").o
    "$cc" -Os -include stddef.h -D__getopt_argv_const=const -I. -I"$nano/lib" \
        -idirafter "$headers" -c "$nano/lib/$f.c" -o "$obj"
    set -- "$@" "$obj"
done
for f in "$nano"/src/*.c;do
    obj=$(basename "$f").o
    "$cc" -Os -include "$port/compat.h" -DHAVE_CONFIG_H -I. -I"$nano/lib" -I"$port" \
        -idirafter "$headers" -c "$f" -o "$obj"
    set -- "$@" "$obj"
done
"$cc" -Os -idirafter "$headers" -c "$port/locale.c" -o locale.o
"$cc" -Wl,-s "$@" locale.o fnmatch.c.o glob.c.o libyarixansi.a -lc -lqt_c -lpthread -o "$out/bin/nano"
