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

In `./run-x86.sh --standalone`, F6 sends a text report to the host path printed at
launch (`target/x86-live/hardware-*.txt`). Each export appends a snapshot.
For custom QEMU runs add `-debugcon file:hardware.txt`. On physical machines
the inventory is view-only. No files are written by the guest.

## Build and run

Install Clang for the BIOS assembly and the Rust target with `rustup target add x86_64-unknown-uefi`.
Run these commands from the repository root.

| Command | Result |
| --- | --- |
| `./build-x86.sh --standalone` | Build the hybrid ISO |
| `./build-x86.sh --standalone --img` | Build the raw disk |
| `./build-x86.sh --standalone --both` | Build both with one EFI compilation |
| `./run-x86.sh --standalone` | Build and launch the ISO as a CD-ROM in QEMU |
| `./run-x86.sh --standalone --img` | Build and launch the IMG as a USB drive |
| `./run-x86.sh --standalone --iso-usb --no-build` | Boot an existing ISO as USB |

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
yarixos-wm desktop, fonts and graphics engine directly on firmware boot services.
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
`--bios`. The tests enter commands through the serial port. The native image includes the shared userspace desktop, Terminal and Hardware Inspector.
Normal startup hands the firmware display and i8042 input to init. COM1 remains a shell.
For framebuffer recovery press B at the EFI prompt or hold Shift during BIOS boot.
Run `bootlog` to read startup messages and `update list` to inspect active module versions. The native kernel accepts i8042 keyboard and mouse input. On QEMU q35 it
can mount a preformatted whole-disk yarix-fs volume at `/data` through
VirtIO PCI block or SATA AHCI. Closing a writable file and creating, renaming or removing directory entries commit the volume. Files can also remove empty folders. Native file timestamps use the PC clock when available. Use `sync` to commit pending writes to files that are still open.

### Try YarixOS on a PC or Intel Mac

Boot the native x86-64 ISO and press **T** at the YarixOS firmware prompt.
UEFI and BIOS both offer a four-second selection window. Enter or timeout
starts the usual session. Try mode provides an 8 MiB RAM filesystem at
`/data`, skips persistent data disks and shared-folder mounts, and discards
the session on reboot. Firmware still reads the boot medium.

The classic splash shows the current boot stage. If startup stalls after
framebuffer setup, photograph the last line. On the desktop, open **Try YarixOS.txt**,
edit and reopen it, then use the Terminal command in the file to check keyboard
input and RAM storage. Run `bootlog` for the recorded milestones. The guest
regression test is `python3 xtask/tests/x86_try.py` (repeat with `--bios`).

### Keep your files between boots

`./run-x86.sh` creates a 512 MiB personal disk once and prints its path. On macOS it lives in `~/Library/Application Support/YarixOS/x86-64/data.img`. Linux uses `$XDG_DATA_HOME/YarixOS/x86-64/data.img`, defaulting to `~/.local/share/YarixOS/x86-64/data.img`. Rebuilding the OS or switching firmware reuses the same data. Use `--data PATH` to select another image, or `--live-only` for a diskless session. Back up the personal disk while the VM is stopped.

For Proxmox, decompress the release's `YarixOS-data.img.gz`, import the resulting raw disk into the VM, and attach it as a **VirtIO Block** disk. Keep the ISO mounted as the boot CD. The Files app uses `/data/home` and Disk Utility shows the writable `/data` volume. An empty disk image can also be created with `python3 xtask/tests/x86_data.py ./YarixOS-data.img`.

### Native USB pointer in Proxmox

Use the native ISO with an i440fx VM and a UHCI USB controller. Enable **Use tablet for pointer**, attach the ISO and fully stop and start the VM. In the guest, run `bootlog` and look for `UHCI USB tablet ready`. Move the noVNC pointer to opposite corners, click a window and test scrolling. The driver also supports a USB boot-protocol mouse with relative motion and three buttons. A boot-protocol USB keyboard can occupy the other root port. Both devices must be present at boot. Run `python3 xtask/tests/x86_live.py --native --usb-hid --bios` to exercise the keyboard and tablet together with PS/2 disabled. USB hubs, xHCI and runtime attachment are outside this driver.

### Native USB flash drives and data CDs

Attach USB bulk-only storage directly to UHCI root ports before power-on. Insert the disc before starting the VM. Run `ls /media` in the guest to find the assigned directories, then use `ls /media/usb0` or `cat /media/usb0/probe.txt`. Mounts are read-only. The flash driver reads FAT16/32 with 512-byte sectors, including MBR primary partitions. The optical driver reads single-extent files from the ISO 9660 primary directory tree. Up to four UHCI controllers can provide additional root ports when the keyboard and pointer occupy the first pair.

The native desktop uses the same application catalog, bundles and programs as ARM. Build and run scripts select it by default. The panel reads UTC from the PC real-time clock and applies the desktop timezone. Change desktop resolution in Settings. Standard VGA uses hardware modes within adapter memory and other firmware displays scale the desktop into their existing framebuffer. List /media again to detect an optical medium change in a boot-attached drive. Live kernel messages are available on optical-only boots. An existing writable yarix-fs /data volume enables the bounded persistent system log.

### Native x86 sound

The native image supports 48 kHz, signed 16-bit stereo PCM output on the Intel
ICH AC97 PCI controller (8086:2415). The graphical QEMU runner adds an AC97
device. In Proxmox select **AC97** for the VM's audio device, choose a host
audio backend that can deliver sound to the client, and fully stop and start
the VM. Use the panel speaker menu's **Test Sound** or run `sound-test` in a
shell. The menu volume applies to subsequent clips. Intel HD Audio and USB
audio use different drivers and are currently unsupported by this x86 port.
