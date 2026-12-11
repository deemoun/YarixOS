#!/usr/bin/env bash
set -eu
arch=${1:?expected guest architecture}
out="$PWD/target/player/$arch"
sdk="$PWD/target/qt-sdk/$arch"
musl="$PWD/target/qt-sources/musl-1.2.5"
cc=(clang "--target=$arch-none-elf" -ffreestanding -ffunction-sections -fdata-sections)
link_flags=(--gc-sections)
if [[ $arch == x86_64 ]]; then
    cc+=(-mcmodel=large -mno-red-zone)
    link_flags+=(--image-base=0x400000000)
fi
extra="$out/player-runtime"
mkdir -p "$extra"
"${cc[@]}" -O2 -D__YARIXOS__ -Isdk/c/include -I"$PWD/target/player-sources/mpv-0.39.0" \
    -idirafter "$sdk/musl-headers/include" -c ports/mpv/player.c -o "$out/player.o"
for file in math/{__fpclassify,__fpclassifyf,frexp,sinh,cosh,tanh,expm1,__expo2,lround,lroundf,j1,log1p,ldexp,scalbn,log10f,atan2f,atanf} \
            ctype/tolower stdlib/{llabs,labs} string/{strdup,strndup,strnlen,strcasecmp,strncasecmp} \
            prng/rand time/difftime; do
    "${cc[@]}" -O2 '-Dweak_alias(old,new)=' -Dhidden= -isystem "$sdk/musl-headers/include" \
        -I"$musl/src/internal" -I"$musl/arch/$arch" -I"$musl/arch/generic" \
        -c "$musl/src/$file.c" -o "$extra/${file##*/}.o"
done
"${cc[@]}" -Isdk/c/include -c sdk/c/src/stdio.c -o "$extra/stdio.o"
for file in ports/mpv/posix.c ports/qt/pthread.c; do
    "${cc[@]}" -D_GNU_SOURCE -isystem "$sdk/musl-headers/include" -c "$file" -o "$extra/${file##*/}.o"
done
# FFmpeg 7.1.1's H.264-only configuration also references this AV1 film-grain cleanup.
make -C "$out/ffmpeg" libavcodec/aom_film_grain.o
"$sdk/ld.lld" -flavor gnu "${link_flags[@]}" -s -e _start --eh-frame-hdr -T ports/qt/eh-frame.ld \
    -static -z max-page-size=4096 -z separate-loadable-segments \
    -o "$out/player" "$out/player.o" --wrap=main --wrap=exit "$sdk/qt-startup.o" \
    --start-group "$out"/sysroot/lib/*.a "$extra"/*.o "$out/ffmpeg/libavcodec/aom_film_grain.o" \
    "$sdk"/{libqt_cxx.a,libqt_unwind.a} "$out/ffmpeg/libround.a" "$sdk"/{libm.a,libpthread.a,libqt_c.a} \
    "$out/libyarix_c.a" "$sdk"/{strings.o,open.o} --end-group
