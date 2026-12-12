#!/bin/sh
# Cross-compile the local MP4 playback subset. Configure never runs guest code.
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
arch=${1:?expected aarch64 or x86_64}
case "$arch" in
    aarch64) flags= ;;
    x86_64) flags="-mno-red-zone -mcmodel=large" ;;
    *) exit 2 ;;
esac
src=${FFMPEG_SOURCE:?set FFMPEG_SOURCE to extracted FFmpeg 7.1.1}
src=$(cd "$src" && pwd)
out="$root/target/player/$arch"
sdk="$root/target/qt-sdk/$arch"
mkdir -p "$out/ffmpeg"
cd "$out/ffmpeg"
# YarixOS stat has a native layout. FFmpeg uses st_size to bound MOV atom reads.
mkdir -p abi/sys
ln -sf "$root/sdk/c/include/sys/stat.h" abi/sys/stat.h
for fn in lrint lrintf llrint llrintf; do
    clang --target="$arch-none-elf" $flags -ffreestanding -isystem "$sdk/musl-headers/include" \
        -c "$root/target/qt-sources/musl-1.2.5/src/math/$arch/$fn.c" -o "$fn.o"
done
musl="$root/target/qt-sources/musl-1.2.5"
for fn in erf exp exp_data __math_uflow __math_oflow __math_xflow; do
    clang --target="$arch-none-elf" $flags -ffreestanding -isystem "$sdk/musl-headers/include" \
    -Dhidden= -I"$musl/src/internal" -I"$musl/arch/$arch" -I"$musl/arch/generic" \
    -c "$musl/src/math/$fn.c" -o "$fn.o"
done
"$sdk/llvm-ar" rcs libround.a erf.o exp.o exp_data.o __math_uflow.o __math_oflow.o __math_xflow.o lrint.o lrintf.o llrint.o llrintf.o
"$src/configure" --enable-cross-compile --target-os=none --arch="$arch" \
    --cc="clang --target=$arch-none-elf" --ar="$sdk/llvm-ar" --ranlib="$sdk/llvm-ranlib" \
    --ld="clang --target=$arch-linux-gnu --ld-path=$sdk/ld.lld" \
    --extra-cflags="-ffreestanding -D_GNU_SOURCE -fno-stack-protector $flags -I$out/ffmpeg/abi -isystem $sdk/musl-headers/include" \
    --extra-ldflags="-nostdlib -static -Wl,--gc-sections,-e,main -L$sdk" \
    --extra-libs="-Wl,--start-group libround.a $sdk/libm.a $sdk/strings.o $sdk/stdio.o $sdk/open.o $sdk/libpthread.a $sdk/libqt_c.a $sdk/libyarix_c.a -Wl,--end-group" \
    --prefix="$out/sysroot" --disable-autodetect --disable-everything --disable-programs \
    --disable-doc --disable-network --disable-asm --enable-pthreads --disable-avdevice \
    --enable-demuxer=mov,mp3,wav,flac,ogg,aac,aiff --enable-parser=h264,aac,mpegaudio,flac,vorbis,opus --enable-decoder=h264,aac,alac,mp3float,mp2float,flac,vorbis,opus,pcm_s16le,pcm_s24le,pcm_s32le,pcm_f32le,pcm_u8,pcm_s16be,pcm_s24be \
    --enable-protocol=file --enable-filter=aresample,format,scale
# Directory iteration uses POSIX ownership and timestamp fields absent from
# the YarixOS stat ABI. Only local regular-file input is enabled for Player.
sed 's/^#define HAVE_LSTAT 1$/#define HAVE_LSTAT 0/' config.h > config.h.tmp
mv config.h.tmp config.h
make -j"${JOBS:-6}" install
