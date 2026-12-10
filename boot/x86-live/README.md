# YarixOS x86-64 live desktop

The default build creates **YarixOS-x86_64.iso**. Attach it to a virtual
CD/DVD drive in an x64 BIOS or UEFI VM. It is a hybrid ISO, so you can also write
it to a spare USB drive in raw or DD mode. The optional **YarixOS-x86_64.img**
is a raw GPT disk for USB or virtual disks. Writing either to a USB drive
overwrites the selected drive. Select the drive in the PC boot menu.
UEFI requires x64 firmware that permits unsigned applications. 32-bit EFI
is unsupported. Legacy BIOS requires an x86-64 CPU, extended disk reads,
usable RAM from 14 to 96 MiB, a packed 1024×768 32-bit VBE mode and a
PS/2-compatible keyboard. Allocate 512 MiB for a VM. BIOS shutdown uses
QEMU power ports and may leave physical machines halted.

On Intel Macs with Ventoy, try the ISO in Normal mode. Alternatively,
copy YarixOS-x86_64.efi to the Ventoy data partition and select it directly
from the UEFI menu. GRUB2 mode expects a Linux GRUB configuration.
The standalone EFI file is built alongside either image.

The live session opens the YarixOS desktop with an About window. It runs
entirely in memory and does not mount or install anything on internal disks.

| Key | Action |
| --- | --- |
| Arrow keys | Move the pointer |
| Enter or Space | Left click |
| Escape | Dismiss a menu |
| F1 | Reopen About |
| F2 | Switch light and dark themes |
| F3 | Open Hardware Inspector |
| F4 / F5 | Previous / next device page |
| F6 | Export all pages to the QEMU debug console |
| F10 | Shut down |

Mouse input depends on firmware Simple Pointer support. The tested QEMU
firmware did not deliver USB mouse motion. Keyboard control works without it.

## Hardware Inspector

Open Hardware Inspector from the launcher or press F3. The snapshot is taken
before the desktop starts. PCI addresses are segment (UEFI only), bus, slot
and function. BIOS follows bridges from bus zero. UEFI lists PCI I/O handles
and USB interfaces exposed by firmware. Composite devices can have several
rows. USB numbers are snapshot indices. BIOS shows USB controllers only.
Class codes are hexadecimal. Native means a bound YarixOS driver. This live
build currently uses firmware or legacy input and display paths, so devices
show None even when firmware can use them.

In `./run-x86.sh`, F6 sends a text report to the host path printed at
launch (`target/x86-live/hardware-*.txt`). Each export appends a snapshot.
For custom QEMU runs add `-debugcon file:hardware.txt`. On physical machines
the inventory is view-only. No files are written by the guest.

## Build and run

Install Clang for the BIOS assembly and the Rust target with `rustup target add x86_64-unknown-uefi`.
Run these commands from the repository root.

| Command | Result |
| --- | --- |
| `./build-x86.sh` | Build the hybrid ISO |
| `./build-x86.sh --img` | Build the raw disk |
| `./build-x86.sh --both` | Build both with one EFI compilation |
| `./run-x86.sh` | Build and launch the ISO as a CD-ROM in QEMU |
| `./run-x86.sh --img` | Build and launch the IMG as a USB drive |
| `./run-x86.sh --iso-usb --no-build` | Boot an existing ISO as USB |

The build script calls `cargo xtask x86-live` with the same options.
Images and matching `.sha256` files go into `target/x86-live/`.
Add `--no-build` to any run command to skip compilation.
Add `--bios` to any run command to use SeaBIOS.
Use Python 3 and QEMU x86-64 with OVMF for UEFI or SeaBIOS for BIOS. On macOS
use Homebrew QEMU. On Ubuntu install `qemu-system-x86` and `ovmf`.
Set `OVMF_CODE` and `OVMF_VARS` to matching firmware and variables files
if automatic detection fails.

Offline hosts with the MSVC x64 Rust target already installed can use stable
1.100.1 or 1.100.0 and rust-lld to produce the EFI application without
Windows imports. This fallback was used for the local test images.

## Verification and CI

In GitHub Actions select **Build x86-64 live media**, then **Run workflow**.
Choose `iso`, `img` or `both`. The manual workflow verifies checksums and boots
each selected format before uploading the images and checksums as an artifact.
It does not change the release version or create a release.

After building both formats run these commands, then repeat with `--bios`

```sh
python3 xtask/tests/x86_live.py --no-build --iso
python3 xtask/tests/x86_live.py --no-build --iso-usb
python3 xtask/tests/x86_live.py --no-build --img
```

The tests use read-only media, save PPM screenshots next to the images,
check cursor and theme changes, and shut down.

## Scope

The ISO has a BIOS El Torito entry and a sized 4 MiB FAT16 EFI entry.
The ISO directory exposes EFI/BOOT/BOOTX64.EFI using the same bytes as that FAT16 image. Both formats have one FAT32 EFI System Partition with the standard
`/EFI/BOOT/BOOTX64.EFI` entry. The protective MBR loads the BIOS stage at LBA 128. The optical entry
loads that stage at ISO block 32. Both load the flat desktop from the GPT BIOS
boot partition and enter long mode. BIOS uses VBE, timer and keyboard IRQs.
Under UEFI the Rust application hosts the existing
vibe-wm desktop, fonts and graphics engine directly on firmware boot services.
It uses GOP for drawing and waits on input events and a one-shot timer.
About is an in-process window. Full app launching, filesystem access, the
ARM64 kernel and userspace, networking and Bluetooth are outside this build.

## Native x86-64 userspace

Build with `./build-x86.sh --native --both`. The ISO, raw GPT image and EFI
executable are in `target/x86-native/`. Run `./run-x86.sh --native --no-build`
for UEFI, or add `--bios`. The native shell uses COM1 (115200 8N1). In QEMU
the terminal is connected automatically. Press Ctrl-A then X to quit QEMU.

The native kernel starts the shared YarixOS init and shell from a read-only
system image. Try `ls /bin`, `echo $((6*7))`, or `/bin/false; echo $?`.
Type `svc` to see managed services. Init handles start, stop and restart
requests. For example, run `svc start sshd` and then `svc status sshd`.
The native image currently has no entropy or network driver. SSH startup
reports the missing entropy source and keeps remote login closed.

Run `python3 xtask/tests/x86_live.py --native --no-build` and repeat with
`--bios`. The tests enter commands through the serial port. The graphical
desktop continues to use the default x86-live build. The native kernel accepts i8042 keyboard and mouse input. On QEMU q35 it
can mount a preformatted whole-disk vibe-fs volume at `/data` through
VirtIO PCI block or SATA AHCI. Run `sync` after writing to commit changes.

To exercise persistence, create a new disposable disk with
`cargo run -p vibe-fs --features std --example vibefs -- mkfs data.img --size 8M`.
Attach it to q35 with `-drive file=data.img,format=raw,if=none,id=data` and
either `-device virtio-blk-pci,drive=data` or
`-device ide-hd,drive=data,bus=ide.1`. Boot the native ISO, run
`write /data/example hello` and `sync`, then reboot with the same data
disk and run `cat /data/example`. Native USB HID, networking and graphics
remain pending.
