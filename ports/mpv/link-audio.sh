#!/usr/bin/env bash
# Run after build.sh for the corresponding guest.
set -eu
arch=${1:?expected guest architecture}
out="$PWD/target/player/$arch"
sdk="$PWD/target/qt-sdk/$arch"
extra="$out/player-runtime"
cc=(clang "--target=$arch-none-elf" -ffreestanding -ffunction-sections -fdata-sections -O2 -fsigned-char -fwrapv -isystem "$sdk/musl-headers/include" -I"$out/sysroot/include")
flags=(--gc-sections)
if [[ $arch == x86_64 ]]; then
    cc+=(-mcmodel=large -mno-red-zone)
    flags+=(--image-base=0x400000000)
fi
mkdir -p "$out/audio"
for file in ports/mpv/audio.c ports/mpv/shine/*.c; do
    "${cc[@]}" -c "$file" -o "$out/audio/${file##*/}.o"
done
"$sdk/ld.lld" -flavor gnu "${flags[@]}" -s -e _start --eh-frame-hdr -T ports/qt/eh-frame.ld \
    -static -z max-page-size=4096 -z separate-loadable-segments \
    -o "$out/audiocodec" "$out"/audio/*.o --wrap=main --wrap=exit "$sdk/qt-startup.o" \
    --start-group "$out"/sysroot/lib/lib{avformat,avcodec,swresample,avutil}.a "$extra"/*.o "$out/ffmpeg/libavcodec/aom_film_grain.o" \
    "$sdk"/{libqt_cxx.a,libqt_unwind.a} "$out/ffmpeg/libround.a" "$sdk"/{libm.a,libpthread.a,libqt_c.a} \
    "$out/libyarix_c.a" "$sdk"/{strings.o,open.o} --end-group
gzip -nc "$out/audiocodec" > "ports/mpv/packages/audiocodec-$arch.gz"
