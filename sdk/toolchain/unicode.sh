#!/bin/sh
# Add wide-character objects to the optional SDK runtime only. Its multibyte
# conversion code already uses Yarix TLS instead of Linux pthread internals.
set -eu
rt=$1
arch=$2
dest=$3
cpu=
if [ "$arch" = x86_64 ]; then cpu="-mcmodel=large -mno-red-zone"; fi
objects="obj/src/ctype/isblank.o obj/src/string/wcschr.o"
for unit in iswalnum iswalpha iswblank iswcntrl iswctype iswdigit iswgraph iswlower iswprint iswpunct iswspace iswupper iswxdigit towctrans wcswidth wctrans wcwidth; do
    objects="$objects obj/src/ctype/$unit.o"
done
for unit in mbstowcs wcstombs wctomb mblen;do
    objects="$objects obj/src/multibyte/$unit.o"
done
cd "$rt/musl-build"
make -j4 CFLAGS="$cpu -ffunction-sections -fdata-sections -D__errno_location=__yarix_errno" $objects
musl=$(sed -n 's/^srcdir = //p' config.mak)
for unit in btowc wctob;do
    cp "$musl/src/multibyte/$unit.c" "$rt/portable-c/"
    clang --target="$arch-none-elf" $cpu -ffreestanding -Os -fno-stack-protector -Dhidden= \
        -idirafter "$rt/musl-headers/include" -c "$rt/portable-c/$unit.c" -o "$rt/portable-c/$unit.o"
done
"$rt/llvm-ar" rcs "$dest" $objects "$rt/portable-c/btowc.o" "$rt/portable-c/wctob.o" "$rt/llvm-runtime/thread-local.o"
