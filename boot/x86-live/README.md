# YarixOS x86-64 live desktop

The default build creates **YarixOS-x86_64.iso**. Attach it to a virtual
CD/DVD drive in an x64 BIOS or UEFI VM. It is a hybrid ISO, so you can also write
it to a spare USB drive in raw or DD mode. The optional **YarixOS-x86_64.img**
is a raw GPT disk for USB or virtual disks. Writing either to a USB drive
overwrites the selected drive. Select the drive in the PC boot menu.
UEFI requires x64 firmware that permits unsigned applications. 32-bit EFI
is unsupported. Legacy BIOS requires an x86-64 CPU, extended disk reads,
usable RAM from 14 to 96 MiB, a packed 1024×768 32-bit VBE mode and a
PS/2-compatible keyboard. Allocate 768 MiB for a VM to allow for UEFI loading the bundled Linux applications. BIOS shutdown uses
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
Native entropy uses RDRAND when available. Pass `--no-rdrand` to test
startup without it. The native QEMU harness disables networking by default. In that
configuration SSH cannot listen, even with entropy and writable storage.

Run `python3 xtask/tests/x86_live.py --native --no-build` and repeat with
`--bios`. The tests enter commands through the serial port. The native image includes the shared userspace desktop, Terminal and Hardware Inspector.
Normal startup hands the firmware display and i8042 input to init. COM1 remains a shell.
For framebuffer recovery press B at the EFI prompt or hold Shift during BIOS boot.
Run `bootlog` to read startup messages and `update list` to inspect active module versions. The native kernel accepts i8042 keyboard and mouse input. On QEMU q35 it
can mount a preformatted whole-disk yarix-fs volume at `/data` through
VirtIO PCI block or SATA AHCI. Closing a writable file and creating, renaming or removing directory entries commit the volume. Files can also remove empty folders. Native file timestamps use the PC clock when available. Use `sync` to commit pending writes to files that are still open.

### Native recovery and hardware reports

Press **R** to mount an existing YarixFS data volume read-only for recovery.
The system still reads the persistent disk. Test with
`python3 xtask/tests/x86_try.py --mode recovery` and again with `--bios`.
Use `python3 xtask/tests/x86_scrub.py` with the same firmware options to
inject a data error and check automatic read-only recovery. Both tests
use disposable images and require `cargo build -p yarix-fs --features std --example yarix-fs`.

At the BIOS or UEFI prompt press **S** for safe mode or **D** for diagnostics.
Both use temporary RAM storage like **T**. Safe mode skips Ethernet, audio,
dynamic ACPI evaluation and xHCI MSI-X. Diagnostics keeps device discovery
enabled and prints PCI details on COM1. Read startup stages with `bootlog`.
Use **Hardware Inspector → Export report** or `hardware --report` to write
a timestamped text file on the Desktop. Check network identifiers before
sharing it. Save a copy elsewhere before rebooting a temporary session.

With persistent /data mounted, check /data/log/last-crash.log after reboot.
Fatal exceptions and panics attempt to replace this snapshot atomically.
Early boot, low memory, storage errors or a busy filesystem can prevent
a write. Check the timestamp to avoid diagnosing a previous crash.

### Native Ethernet and laptop controls

Run `./run-x86.sh --native --no-build --live-only --ethernet e1000e`.
The QEMU options are e1000, e1000e and rtl8139. On hardware the driver
also recognizes classic RTL8169 (10ec:8169, experimental). The native
stack requires RDRAND. Use Settings → Network for DHCP or a static IPv4
address. Persistent sessions save /data/etc/net.conf. Run `ifconfig` to
check the lease. For isolated two-guest ping, HTTP and UDP tests use
`python3 xtask/tests/x86_ethernet.py` and repeat with `--peer e1000e`.

Ctrl+Alt+F1 dims the framebuffer and Ctrl+Alt+F2 brightens it.
This changes pixel intensity only. Supported Synaptics PS/2 pads provide
pointer motion and taps. The panel shows available charge in place of
the date. Hardware Inspector reports ACPI lid state when firmware methods
are supported. Closing the lid does not automatically suspend the system.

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

### PCI storage and hardware inspection

Native x86-64 selects one data disk. It tries VirtIO block first, then SATA
AHCI, then NVMe. An existing yarix-fs volume can occupy the disk or a Yarix
GPT data partition. The driver does not format a disk on mount failure.
**Try YarixOS** uses RAM and skips persistent storage.

Use `./run-x86.sh --native --nvme --data target/x86-native/nvme-test.img`
to test with a separate image. The launcher provisions the file if missing.
Omitting `--data` in interactive mode uses the usual personal disk.
Boot still uses the optical image. The NVMe path currently requires a
firmware-assigned BAR, legacy PCI INTx routing, namespace 1, and 512-byte
logical sectors without metadata. It submits one command at a time with
a 4 KiB DMA buffer. MSI-X, hotplug and 4Kn volumes are unsupported.

After building the ISO, run `python3 xtask/tests/x86_persistence.py --nvme`.
It uses a temporary disk, restarts QEMU after file operations and checks
that presenting the same disk with unsupported 4 KiB sectors leaves it intact.

Hardware Inspector shows PCI addresses, vendor and device IDs, controller
names and driver bindings. Check the binding and bootlog to see which devices started.

### Native xHCI, Intel HD Audio and ACPI batteries

Build with `./build-x86.sh --native --both`. For a session without a data
disk use `./run-x86.sh --native --no-build --live-only --hub --hda`.
This disables PS/2, places the keyboard behind a USB hub and uses a tablet
on a root port. Try `sound-test` and, from the privileged COM1 shell,
`mic-test`. The latter measures peak input over 100 ms and saves no file.

The native driver handles one controller, up to 32 root ports and a single
external USB 1.x/2.0 hub with up to 15 downstream ports. Supported devices
include boot keyboards and mice, the QEMU tablet and bulk-only storage.
The driver uses MSI-X vector 48 with an xAPIC and a BAR0 table, falling
back to PCI INTx when available. Nested and SuperSpeed hubs, UAS and
arbitrary composite devices are unsupported.

For USB sound use `--usb-audio` in place of `--hda`. The speaker can also be connected after startup. The
full-speed UAC1 output must offer alternate setting 1 with a fixed 48 kHz,
16-bit stereo format and a 192-byte OUT packet every millisecond. It is
used if neither HDA nor AC97 is available. No isochronous IN or feedback
endpoint is implemented.

Hardware Inspector lists up to four PNP0C0A batteries. Static readings are
marked **Battery (boot)**. For supported dynamic `_BST` methods, the kernel
re-evaluates the method every second and signals inventory changes. The
bounded AML subset handles local stores, package indexing, integer
arithmetic, shifts, bitwise operations, Timer and reads of local aligned
8/16/32-bit EmbeddedControl fields. It requires static capacity data from
`_BIF` or `_BIX` for percentages. EC reads require ECDT ports 0x66/0x62,
active ACPI mode, an unused GPE0 bit and SCI on IRQ9. Timeouts disable
the transaction path. Other namespace references, general control flow,
firmware query methods and EC writes are unsupported. Missing readings
remain unknown. Check `bootlog` for live values.

Run the following from the repository root. Use `--bios` for SeaBIOS.
The tests reconnect the keyboard, swap two FAT16 images at /media/usb0
and check pointer movement. The test SSDT includes a timer-driven battery
alternating between 50% and 75%. WAV tests check the actual stereo samples.
The separate microphone test uses QEMU's silent input backend.

```sh
python3 xtask/tests/x86_live.py --native --no-build --hub --hda --test-battery
python3 xtask/tests/x86_live.py --native --no-build --bios --hub --usb-audio --test-battery
python3 xtask/tests/x86_live.py --native --no-build --bios --hub --mic --test-battery
python3 xtask/tests/x86_live.py --native --no-build --intx --hda --test-battery
python3 xtask/tests/x86_live.py --native --no-build --bios --hub --hotplug-audio --test-battery
for name in x86_codec x86_aml x86_ec laptop; do
    rustc --edition 2024 --test xtask/tests/$name.rs -o target/$name && target/$name
done
```

### Laptop hardware checks

Phase 21 targets the 2014 MacBook Pro for initial physical testing. Its
hardware remains unverified. Use the native UEFI image and choose **T** for
temporary storage. Have an external USB keyboard and mouse available.

1. Open Hardware Inspector. Record the PCI IDs and active drivers. A family
   match describes potential support. Check the driver field for actual use.
2. Test keyboard and pointer input together, including a USB receiver with
   separate boot keyboard and mouse interfaces. Check unplug and reconnect.
   Two-finger scrolling currently targets Synaptics PS/2 pads. Apple's
   built-in trackpad needs separate testing.
3. Disconnect and reconnect AC power. Check direction, capacity and rate.
   Time estimates use the current rate and may vary with load. Charging
   remains under firmware control.
4. Run `sound-test` at a comfortable volume. If onboard output is unavailable,
   connect a compatible USB speaker after boot and repeat.
5. Choose **Export report** or run `hardware --report`. Copy the report
   from the Desktop before restarting a temporary session.

The display uses CPU rendering and firmware scanout. Native Intel GPU
acceleration, laptop Wi-Fi and Bluetooth, and ACPI suspend/resume remain open.
Lid notifications alone do not put the machine to sleep.

### Native USB pointer in Proxmox

Use the native ISO with an i440fx VM and a UHCI USB controller. Enable **Use tablet for pointer**, attach the ISO and fully stop and start the VM. In the guest, run `bootlog` and look for `UHCI USB tablet ready`. Move the noVNC pointer to opposite corners, click a window and test scrolling. The driver also supports a USB boot-protocol mouse with relative motion and three buttons. A boot-protocol USB keyboard can occupy the other root port. Both devices must be present at boot. Run `python3 xtask/tests/x86_live.py --native --usb-hid --bios` to exercise the keyboard and tablet together with PS/2 disabled. For hotplug use the xHCI driver described above.

### Native USB flash drives and data CDs

Attach USB bulk-only storage directly to UHCI root ports before power-on. Insert the disc before starting the VM. Run `ls /media` in the guest to find the assigned directories, then use `ls /media/usb0` or `cat /media/usb0/probe.txt`. Mounts are read-only. The flash driver reads FAT16/32 with 512-byte sectors, including MBR primary partitions. The optical driver reads single-extent files from the ISO 9660 primary directory tree. Up to four UHCI controllers can provide additional root ports when the keyboard and pointer occupy the first pair.

The native desktop uses the same application catalog, bundles and programs as ARM. Build and run scripts select it by default. The panel reads UTC from the PC real-time clock and applies the desktop timezone. Change desktop resolution in Settings. Standard VGA uses hardware modes within adapter memory and other firmware displays scale the desktop into their existing framebuffer. List /media again to detect an optical medium change in a boot-attached drive. Live kernel messages are available on optical-only boots. An existing writable yarix-fs /data volume enables the bounded persistent system log.

### Native x86 sound

The native image supports 48 kHz, signed 16-bit stereo PCM output on the Intel
ICH AC97 PCI controller (8086:2415). The graphical QEMU runner adds an AC97
device. In Proxmox select **AC97** for the VM's audio device, choose a host
audio backend that can deliver sound to the client, and fully stop and start
the VM. Use the panel speaker menu's **Test Sound** or run `sound-test` in a
shell. The menu volume applies to subsequent clips. Use `--hda` for Intel HD Audio
with QEMU hda-duplex. The analogue route search follows selectors and
mixers and configures amps along the selected path. The first usable
output wins. Automatic jack switching and vendor-specific routing are
unsupported. AUDIO_CAPTURE requires a MANAGE resource and returns 4800
interleaved stereo frames per call.
