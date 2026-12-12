#!/usr/bin/env bash
# Build tools execute here. Media decoding and application tests execute in QEMU.
set -eu
cd "$(dirname "$0")/../.."
arch=${1:?usage: ports/mpv/build.sh aarch64|x86_64}
case "$arch" in aarch64|x86_64) ;; *) exit 2 ;; esac
root=$PWD
port=$root/ports/mpv
src=$root/target/player-sources
out=$root/target/player/$arch
sdk=$root/target/qt-sdk/$arch
test -f "$sdk/libqt_unwind.a" || { echo "Build the $arch native Qt SDK first." >&2; exit 1; }
mkdir -p "$out/sysroot/include/yarix" "$src"
while read -r digest archive url; do
    if ! test -f "$src/$archive"; then
        curl -fLsS --retry 2 "$url" -o "$src/$archive.part"
        mv "$src/$archive.part" "$src/$archive"
    fi
    (cd "$src" && echo "$digest  $archive" | shasum -a 256 -c -)
    top=$(tar -tf "$src/$archive" | sed -n '1{s@/.*@@;p;}')
    if ! test -d "$src/$top"; then tar -xf "$src/$archive" -C "$src"; fi
done < "$port/sources.lock"
for patchfile in "$port"/patches/*.patch; do
    name=$(basename "$patchfile" .patch)
    (cd "$src/$name" && if ! patch -R -p1 --dry-run -f < "$patchfile" >/dev/null; then
        patch -p1 -f < "$patchfile"
    fi)
done
cp "$port/ao_yarix.c" "$src/mpv-0.39.0/audio/out/"
cp "$root/sdk/c/include/yarix/audio.h" "$out/sysroot/include/yarix/"
ln -sfn "${YARIX_CXX_HEADERS:-$(xcrun --show-sdk-path)/usr/include/c++/v1}" "$root/target/player/cxx-headers"
ln -sfn "$src/fast_float-6.1.1/include" "$src/libplacebo-6.338.2/3rdparty/fast_float/include"
ln -sfn "$src/Vulkan-Headers-1.3.275/include" "$src/libplacebo-6.338.2/3rdparty/Vulkan-Headers/include"
if ! test -d "$src/pytools/jinja2"; then
    python3 -m pip install --target "$src/pytools" Jinja2==3.1.6
fi
ln -sfn "$src/pytools" "$src/libplacebo-6.338.2/3rdparty/jinja/src"
if ! test -x "$src/pkgconf-2.3.0/build/bin/pkgconf"; then
    (cd "$src/pkgconf-2.3.0" && ./configure --prefix="$PWD/build" && make -j4 && make install)
fi
export PATH="$root/target/qt-sources/build-tools/ninja-1.11.1.4.data/scripts:$PATH"
export PYTHONPATH="$src/pytools"
python3 "$port/cross.py" "$arch"
meson="$src/meson-1.7.2/meson.py"
dependency() {
    local name=$1
    shift
    python3 "$meson" setup --reconfigure --buildtype=release "$out/$name" "$src/$name" \
        --cross-file "$out/cross.ini" --prefix "$out/sysroot" --libdir lib --default-library static \
        -Dauto_features=disabled "$@"
    python3 "$meson" compile -C "$out/$name" -j "${JOBS:-6}"
    python3 "$meson" install -C "$out/$name"
}
FFMPEG_SOURCE="$src/ffmpeg-7.1.1" "$port/build-codecs.sh" "$arch"
dependency fribidi-1.0.16 -Dtests=false -Ddocs=false -Dbin=false
dependency freetype-VER-2-13-3 -Dzlib=none
dependency harfbuzz-10.0.1 -Dtests=disabled -Dutilities=disabled
dependency libass-0.17.4 -Drequire-system-font-provider=false
dependency libplacebo-6.338.2 -Ddemos=false
dependency mpv-0.39.0 -Dlibmpv=true -Dcplayer=false -Dgl=disabled
t=aarch64-unknown-none
if [ "$arch" = x86_64 ]; then
 t=x86_64-unknown-linux-gnu
 export RUSTUP_TOOLCHAIN=1.100.0 RUSTFLAGS='--cfg yarix_freestanding -Aexplicit_builtin_cfgs_in_flags --cfg target_os="none" -C relocation-model=static -C code-model=large -C no-redzone=yes'
fi
cargo build --locked --release --target "$t" --target-dir "target/qt-sdk/$arch/cargo" -p yarix-c --features window
cp "target/qt-sdk/$arch/cargo/$t/release/libyarix_c.a" "target/player/$arch/"
bash ports/mpv/link-player.sh "$arch"
mkdir -p "$port/packages"
gzip -9nc "$out/player" > "$out/player.gz"
mv "$out/player.gz" "$port/packages/player-$arch.gz"
bash ports/mpv/link-audio.sh "$arch"
