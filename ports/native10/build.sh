#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
arch=$1
case $arch in aarch64|x86_64);;*)exit 2;;esac
d=target/native10
out=$d/$arch
mkdir -p "$out"
src=$d/lua-5.4.7/src
db=${SQLITE_SRC:-target/qt-sources/qtbase-everywhere-src-6.8.3/src/3rdparty/sqlite}
archive=${LUA_ARCHIVE:-$d/lua10.tar.gz}
test -f "$archive" || curl -fsSL https://www.lua.org/ftp/lua-5.4.7.tar.gz -o "$archive"
echo "9fbf5e28ef86c69858f6d3d34eccc32e911c1a28b4120ff3e84aaa70cfbf1e30  $archive" | shasum -a256 -c -
tar xf "$archive" -C "$d"
sed -n '500,519p' "$src/lua.h" > "$out/LUA-LICENSE"
cp ports/eawk/src/math/LICENSE-MIT "$out/LIBM-LICENSE"
cp ports/eawk/src/math/LICENSE-APACHE "$out/LIBM-APACHE"
p=ports/native10
cc=target/sdk/$arch/bin/yarix-cc
flags="-Os -s -I$p/include"
if [ "${2:-}" != lua ];then
 printf '%s  %s\n' ff80c36ef1bb44eb357c7ff1d15be77540d41c28fb671088215a6cd12785c5d3 "$db/sqlite3.c" \
  88da6f1963bc192dfa18a3a48b423cf1fbbb04f903202efe9a78e3a597473e18 "$db/sqlite3.h" | shasum -a256 -c -
 "$cc" $flags -I"$db" -DSQLITE_OS_OTHER=1 -DSQLITE_THREADSAFE=0 -DSQLITE_OMIT_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_OMIT_LOCALTIME -DSQLITE_OMIT_WAL -DSQLITE_OMIT_DEPRECATED -DSQLITE_DEFAULT_MEMSTATUS=0 "$db/sqlite3.c" "$p/sql.c" -o "$out/sqlite3"
fi
set --
for mod in api code ctype debug do dump func gc lex mem object opcodes parser state string table tm undump vm zio auxlib baselib corolib mathlib tablib strlib utf8lib;do set -- "$@" "$src/l$mod.c";done
"$cc" -c "$p/jump.S" -o "$out/jump.o"
"$cc" $flags -I"$src" '-DLUA_USER_H="number.h"' "$@" "$out/jump.o" "$p/lua.c" -o "$out/lua"
"$cc" -Os -s "$p/posixcheck.c" -o "$out/posixcheck"
cp LICENSE "$out/YARIX-LICENSE"
cp "$p/README.md" "$out/"
COPYFILE_DISABLE=1 tar -czf "$d/yarix-native-$arch.tar.gz" -C "$out" \
    lua sqlite3 posixcheck README.md YARIX-LICENSE LUA-LICENSE LIBM-LICENSE LIBM-APACHE
