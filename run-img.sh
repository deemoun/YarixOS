#!/bin/sh
# Boot a released YarixOS disk using QEMU alone.
set -eu
usage() { echo "Usage: $0 IMAGE.img[.gz] [--share DIR] [--headless] [--tcg]"; }
die() { echo "$*" >&2; exit 1; }
case ${1:-} in -h|--help) usage; exit 0 ;; '') usage >&2; exit 2 ;; esac
image=$1
shift
case $image in /*) ;; *) image=$PWD/$image ;; esac
[ -f "$image" ] || die "Image not found: $image"
share=
headless=false
tcg=false
while [ "$#" -gt 0 ]; do
    case $1 in
        --share) [ "$#" -ge 2 ] && [ -d "$2" ] || die "--share requires an existing directory"; share=$2; shift 2 ;;
        --headless) headless=true; shift ;;
        --tcg) tcg=true; shift ;;
        *) usage >&2; exit 2 ;;
    esac
done
qemu=$(command -v qemu-system-aarch64) || die "Install qemu-system-aarch64 first."
code=${VIBEOS_EDK2_CODE:-}
if [ -z "$code" ]; then
    for candidate in "$(dirname "$qemu")/../share/qemu/edk2-aarch64-code.fd" /usr/share/AAVMF/AAVMF_CODE.fd /usr/share/edk2/aarch64/QEMU_EFI-pflash.raw; do
        if [ -r "$candidate" ]; then code=$candidate; break; fi
    done
fi
[ -f "$code" ] || die "Set VIBEOS_EDK2_CODE to the ARM64 EDK2 firmware file."
case $image in
    *.img.gz)
        disk=${image%.gz}
        if [ ! -e "$disk" ]; then
            tmp=$(mktemp "$disk.XXXXXX")
            trap 'rm -f "$tmp"' EXIT
            gzip -dc "$image" > "$tmp"
            ln "$tmp" "$disk" || [ -f "$disk" ] || exit 1
            rm -f "$tmp"
            trap - EXIT
        fi
        image=$disk ;;
    *.img) ;;
    *) die "Expected a .img or .img.gz disk image." ;;
esac
[ -f "$image" ] && [ -w "$image" ] || die "Disk must be writable: $image"
if [ -z "$share" ]; then
    share="$(dirname "$0")/Shared"
    mkdir -p "$share"
fi
share=$(cd "$share" && pwd -P)
# QEMU's key=value syntax escapes a literal comma by doubling it.
escape() { printf '%s' "$1" | sed 's/,/,,/g'; }
accel=tcg
cpu=cortex-a72
gic=3
if ! "$tcg"; then
    case "$(uname -s)-$(uname -m)" in
        Darwin-arm64) accel=hvf; cpu=host; gic=2 ;;
        Linux-aarch64) if [ -w /dev/kvm ]; then accel=kvm; cpu=host; gic=host; fi ;;
    esac
fi
pointer=virtio-tablet-device
if [ "${YARIX_GAME_MOUSE:-1}" = 1 ]; then pointer=virtio-mouse-device; fi
set -- -machine "virt,acpi=off,gic-version=$gic" -accel "$accel" -cpu "$cpu" -m 512 -smp 2 \
    -nodefaults -serial stdio -monitor none -bios "$code" -boot menu=on,splash-time=0 \
    -global virtio-mmio.force-legacy=false -drive "if=none,id=os,format=raw,file=$(escape "$image")" \
    -device virtio-blk-device,drive=os,bootindex=0 -device virtio-gpu-device \
    -device virtio-keyboard-device -device "$pointer" -device virtio-rng-device \
    -netdev user,id=net -device virtio-net-device,netdev=net \
    -fsdev "local,id=shared,security_model=none,path=$(escape "$share")" -device virtio-9p-device,fsdev=shared,mount_tag=shared
if "$headless"; then set -- "$@" -display none; else
    case $(uname -s) in Darwin) audio=coreaudio,timer-period=2500 ;; *) audio=pa ;; esac
    audio=${YARIX_AUDIO_DRIVER:-$audio}
    if [ "$audio" != off ]; then set -- "$@" -audiodev "$audio,id=sound" -device virtio-sound-pci,audiodev=sound,streams=1; fi
fi
exec "$qemu" "$@"
