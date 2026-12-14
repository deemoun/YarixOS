#!/bin/sh
# Build the portable musl routines used by Qt's C++ headers. Keep musl's
# private string scanning streams separate from public YarixOS FILE handles.
set -eu
out=$1
cpu_flags=$2
set -- locale/c_locale string/wcscmp multibyte/mbrlen multibyte/wcsnrtombs multibyte/mbsnrtowcs time/mktime time/localtime time/localtime_r time/gmtime time/gmtime_r time/__secs_to_tm \
    time/__tm_to_secs time/__year_to_secs time/__month_to_secs math/hypot math/hypotf math/atan2 math/atan math/log10 math/acosf math/sinf math/powf math/expf math/logf math/acos math/log2 math/log math/tan math/cosf math/tanf math/__tandf math/__cosdf math/__sindf math/__rem_pio2f math/__tan math/powf_data math/logf_data math/log2_data math/exp2f_data math/__math_invalidf math/__math_oflowf math/__math_uflowf math/__math_xflowf math/__math_divzerof math/modf math/pow math/pow_data math/exp_data math/log_data \
    math/cos math/sin math/__cos math/__sin math/__rem_pio2 math/__rem_pio2_large math/exp2 math/asin \
    math/__math_invalid math/__math_oflow math/__math_uflow math/__math_xflow math/__math_divzero \
    stdio/sscanf internal/intscan stdlib/atof stdlib/strtod locale/strtod_l internal/floatscan internal/shgetc \
    stdio/__uflow stdio/__toread math/__fpclassifyl math/fmodl math/copysignl math/scalbnl \
    math/scalbn math/fabsl ctype/isspace string/strtok string/strspn \
    string/strcspn string/strchrnul string/strncat string/wcslen string/wmemcmp string/wmemcpy \
    string/wmemmove string/wmemset string/wmemchr stdlib/qsort stdlib/qsort_nr stdlib/bsearch stdlib/abs stdlib/atoi \
    string/strcat string/strncpy string/stpncpy string/strrchr string/memrchr string/strstr string/strchr
objects=""
for unit do objects="$objects obj/src/$unit.o"; done
# The object names above are fixed source paths without whitespace.
(cd "$out/musl-build" && make -j4 CFLAGS="$cpu_flags -ffunction-sections -fdata-sections -D__errno_location=__yarix_errno" $objects &&
    "$out/llvm-ar" rcs "$out/libqt_c.a" $objects)

musl=$(sed -n 's/^srcdir = //p' "$out/musl-build/config.mak")
build="$out/portable-c"
mkdir -p "$build"
# The guest uses UTF-8. Musl's default multibyte code obtains its locale
# through Linux pthread TLS, which has a different layout on YarixOS.
sed 's/#include "locale_impl.h"/#undef MB_CUR_MAX\n#define MB_CUR_MAX 4/' \
    "$musl/src/multibyte/internal.h" > "$build/internal.h"
compile() {
    clang --target="${YARIX_ARCH:-aarch64}-none-elf" $cpu_flags -ffreestanding -Os \
        -fno-stack-protector -ffunction-sections -fdata-sections \
        -D__errno_location=__yarix_errno -idirafter "$out/musl-headers/include" "$@"
}
for jump in setjmp longjmp; do
    clang --target="${YARIX_ARCH:-aarch64}-none-elf" $cpu_flags -c \
        "$musl/src/setjmp/${YARIX_ARCH:-aarch64}/$jump.s" -o "$build/$jump.o"
done
mkdir -p "$build/headers"
cp "$out/musl-headers/include/time.h" "$build/headers/"
compile -I "$build/headers" -I sdk/c/include -c ports/qt/libc-posix.c -o "$build/libc-posix.o"
compile -c ports/qt/libc-errno.c -o "$build/libc-errno.o"
for unit in internal mbtowc mbrtowc wcrtomb mbsrtowcs wcsrtombs mbsinit; do
    cp "$musl/src/multibyte/$unit.c" "$build/$unit.c"
    compile -Dhidden= -c "$build/$unit.c" -o "$build/$unit.o"
done
# Only the string scanner may use these objects. The private FILE belongs
# to vsscanf for the entire call and never escapes to application code.
sed -e 's/^int vfscanf(/int yarix_scan_string_stream(/' \
    -e '/^[[:space:]]*FLOCK(f);/d' -e '/^[[:space:]]*FUNLOCK(f);/d' \
    -e '/weak_alias(vfscanf,/d' "$musl/src/stdio/vfscanf.c" > "$build/string-stream.c"
sed 's/return vfscanf(/extern int yarix_scan_string_stream(FILE *, const char *, va_list); return yarix_scan_string_stream(/' \
    "$musl/src/stdio/vsscanf.c" > "$build/string-input.c"
# Musl's Linux thread pointer layout differs from the native guest ABI.
for unit in locale/langinfo locale/wcscoll time/strftime; do
    name=${unit##*/}
    sed '/#include "locale_impl.h"/a\
#undef CURRENT_LOCALE\
extern locale_t yarix_current_locale(void);\
#define CURRENT_LOCALE yarix_current_locale()\
#undef LCTRANS\
#define LCTRANS(msg, cat, loc) (msg)
' "$musl/src/$unit.c" > "$build/$name.c"
done
for unit in "$build/langinfo" "$build/wcscoll" "$build/strftime" ports/qt/locale; do
    compile -femulated-tls -I"$musl/src/time" -D_GNU_SOURCE -I"$musl/arch/${YARIX_ARCH:-aarch64}" -I"$musl/arch/generic" \
        -I"$musl/src/include" -I"$musl/src/internal" -c "$unit.c" -o "$build/${unit##*/}.o"
done
for unit in putenv setenv unsetenv; do
    compile -D_GNU_SOURCE -D__environ=environ -I"$musl/arch/${YARIX_ARCH:-aarch64}" -I"$musl/arch/generic" \
        -I"$musl/src/include" -I"$musl/src/internal" -c "$musl/src/env/$unit.c" -o "$build/$unit.o"
done
for unit in string-stream string-input; do
    compile -D_GNU_SOURCE -I"$musl/arch/${YARIX_ARCH:-aarch64}" -I"$musl/arch/generic" \
        -I"$musl/src/include" -I"$musl/src/internal" -c "$build/$unit.c" -o "$build/$unit.o"
done
"$out/llvm-ar" rcs "$out/libqt_c.a" "$build"/*.o
compile -femulated-tls -c ports/qt/static-dl.c -o "$out/static-dl.o"
"$out/llvm-ar" rcs "$out/libdl.a" "$out/static-dl.o"
math_objects=""
for unit in $objects; do
    case "$unit" in obj/src/math/*) math_objects="$math_objects $unit";; esac
done
(cd "$out/musl-build" && "$out/llvm-ar" rcs "$out/libm.a" $math_objects)
