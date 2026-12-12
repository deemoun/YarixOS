# Raspberry Pi Zero 2 W

## One-cable desktop and shell (experimental)

Build an opt-in USB peripheral image with the boot firmware directory described below.

```sh
cargo xtask pi-zero-2w --release --gadget --image --firmware /path/to/firmware/boot
```

1. Flash `target/pi-zero-2w/release/yarix-sd.img` to a spare microSD card.
   For a manual boot partition copy the normal firmware, kernel and system files,
   plus the generated `config.txt` and `yarix-usb.txt`. Add `--radios` to the
   build if needed. The USB connection works independently of Wi-Fi.
2. Use a data-capable cable in the Zero 2 W port labelled **USB**.
   Use a trusted computer capable of powering the board. A charging-only cable
   or the PWR IN port cannot carry this connection.
3. Open the local [Connect.html](Connect.html) in desktop Chrome or Edge.
   A copy is staged next to the image. Click **Connect Pi** and select
   the USB serial port. The browser requires a device selection gesture.
   No host daemon, network service or package installation is involved.
4. Try `ls /` in Shell. Click **Snapshot** for a single frame or enable
   **Live preview**. Click inside the desktop to steer the pointer and type.
   Tab leaves the canvas. The viewer scales a 320×240 RGB332 preview.
   With no HDMI, the OS allocates a 1024×768 virtual display.
5. For terminal-only use, disconnect the viewer and use a serial terminal
   such as `screen /dev/cu.usbmodemXXXX 115200` on macOS or
   `screen /dev/ttyACM0 115200` on Linux. Replace the device name with
   the actual port. A terminal must assert DTR. The browser shell is a
   line-oriented command box, not a full terminal emulator.

**Trust boundary.** Every attached host can access the privileged console
shell, view the display and inject input without authentication. Disconnecting
does not log out the shell. Use this build only with computers you trust.
The local prototype uses test VID/PID 1209:0001. Obtain a unique allocation
before distribution. No USB drive or other USB peripherals can be used on
the same port in this mode. Boot without `pi-gadget` to return to host mode.
PL011 still carries kernel diagnostics. The console shell uses USB instead.
`nousb` overrides gadget mode.

The CDC ACM data channel carries shell bytes. The host can send FF 01
for a frame, FF 02 plus three boot mouse bytes or FF 03 plus eight boot
keyboard bytes. FF FF is a literal FF. The frame reply is ASCII YRXUSB01
followed by 76800 pixels. Only request one frame at a time.

Run `node xtask/tests/pi_connect.mjs` for the viewer and
`cargo test -p yarix-brcm` for descriptor, frame and codec checks.
QEMU covers the fallback desktop. Physical USB enumeration, throughput
and reconnect behavior still require a Zero 2 W and host.

## Boot path

The experimental kernel initializes memory, reads the firmware device tree,
finds the PL011 serial console and validates the system image. It checks for
`init`, `sh`, `compositor` and `browser` and starts the scheduler on core 0.
The BCM2836 local interrupt controller routes mailbox 0 and the ARM virtual
timer. The diagnostic sends a reschedule interrupt to itself, runs a worker
through three timed sleeps, wakes its parent via a timer callback, then joins
the worker. The boot thread then looks for a usable firmware `simple-framebuffer`.
If none exists, it requests a 1024×768 32-bit framebuffer from VideoCore
on property channel 8. The ARM basic mailbox interrupt wakes the waiting
thread. The driver checks the returned pixel format, pitch and VideoCore
memory bounds before mapping the scanout buffer. The existing compositor
uses a fixed mode and draws the cursor in software. ARM64 NEON blends
mixed-alpha spans in userspace. The kernel never touches vector registers
for drawing. This does not enable VideoCore V3D rendering.

The serial log for the emulated mailbox path includes

```text
pi-zero-2w: mailbox, timer and scheduler OK
pi-zero-2w: HDMI 1024x768, stride 4096, framebuffer 0x1c100000
compositor: ready, first frame on screen
```

After the scheduler checks, the boot CPU releases cores 1–3 using the
firmware spin table when advertised in the device tree. Use `nosmp` to
keep just core 0. The first page of RAM stays reserved for firmware.

USB starts automatically unless `nousb` is set. Connect the hub before boot. The DWC2 driver supports one directly
attached device or one level of full-speed hub with up to eight ports.
It enumerates each supported keyboard or mouse interface on composite
devices and accepts a signed wheel delta when a mouse supplies a fourth
boot-report byte. On a supported hub, keyboards, mice and USB bulk-only SCSI
drives can be attached and removed after boot. A drive with 512-byte sectors
appears as a read-only raw file at `/usbN/disk.img` (N is its USB address).
Open `/usbN/files` to browse the first recognized FAT16 or FAT32
volume (whole device or MBR primary), including long filenames and
fragmented files. The reader bounds directory walks to 512 sectors, depth
to 32 and chains to 16384 clusters. Old handles fail reads on removal.
Direct root hotplug, exFAT, writes, split transactions and arbitrary HID
layouts remain unsupported.

## SD card image

Use a matching Raspberry Pi boot firmware directory containing
`bootcode.bin`, `start.elf`, `fixup.dat`, `bcm2710-rpi-zero-2-w.dtb`
and `overlays/disable-bt.dtbo`. A radio build needs
`overlays/miniuart-bt.dtbo` in place of the default overlay. Supply
the directory with `--firmware` or set `YARIX_PI_FIRMWARE`. Firmware is
neither downloaded nor authenticated by the builder.

```sh
cargo xtask pi-zero-2w --release --image --firmware /path/to/firmware/boot
python3 xtask/tests/pi_zero_2w.py --release --card target/pi-zero-2w/release/yarix-sd.img
```

The builder replaces `yarix-sd.img` in the selected profile with a fresh
256 MiB image. It never flashes a physical device. The tagged MBR reserves
1 MiB before a 64 MiB FAT32 boot partition. The remaining 191 MiB is a
blank data partition. **First boot formats the blank data partition.**
Use a spare card. Save any changes outside the build directory before
rebuilding. The test operates on a copy, mounts the data partition twice
and checks that FAT32 is unchanged. It still uses the synthetic firmware
handoff and cannot verify boot ROM or firmware compatibility.

The packaged command line selects `pi-sdhost data=sd2`. SDHOST routes
GPIO48–53 to the card slot and leaves SDHCI for Wi-Fi. A manually staged
boot can opt into `pi-sd` for cards wired to SDHCI instead. Both use
interrupt-driven single-sector transfers and stop further access after an
I/O error. Only the exact YarixOS MBR layout or GPT data partitions of type
`6F8C3A52-9D4E-4B17-A3F0-766962656673` are exposed. Use `data=none` to
disable automatic mounting.

Radio and GPU paths are experimental. Append `pi-v3d` to the kernel
command line to enable VC4 framebuffer clearing and tile presentation.
After the clear, a GPU copy of a known pixel must pass readback before the
driver presents damaged 64×64 tiles from a contiguous shadow buffer.
It uses packed scanout with at most 370 tiles. Presentation falls back to
CPU copying after a GPU timeout. This needs an enabled VC4 device tree
node and complete 64×64 tiles. Look for "verified tile presentation".
Simplefb bypasses this path. Compositing and application rendering remain on CPU.
The firmware loads the image into RAM before
kernel entry. Without a usable framebuffer, boot ends at the serial diagnostic
and the idle thread sleeps in `wfi`. Set `display=none` in the kernel command
line to skip graphics.

## Build and test

```sh
cargo xtask pi-zero-2w
python3 xtask/tests/pi_zero_2w.py
```

The test requires `dtc` and QEMU with the `raspi3ap` machine. It supplies a
minimal synthetic Zero 2 W device tree and a short firmware entry stub.
The test captures the emulated display through the QEMU monitor and checks
the resolution, Home icon, panel and software cursor. The first two boots require four CPUs, format then remount the same
temporary SD image, and inject keyboard and mouse input through a USB hub.
The test flag `pi-input-test` logs the first batch per device without its contents.
A third boot omits the VideoCore mailbox and disables SMP, USB and SD
to check the minimal headless path.
It cannot verify the proprietary boot firmware, GPIO routing or physical board.

The output directory is `target/pi-zero-2w/debug/boot/`. Add `--release` for
`target/pi-zero-2w/release/boot/`. The default QEMU images and persistent disk
are separate. No Pi firmware is fetched and no SD card is written.

| Command | Files refreshed |
| --- | --- |
| `cargo xtask pi-zero-2w --kernel-only` | `kernel8.img` and `config.txt` |
| `cargo xtask pi-zero-2w --system-only` | `system.img` and the host trust-store report |

## Physical board test (unverified)

Connect a mini-HDMI display before powering on. Use a spare FAT32 boot partition with a matching set of Raspberry Pi firmware
files including `bootcode.bin`, `start.elf`, `fixup.dat`, the Zero 2 W DTB
and `overlays/disable-bt.dtbo`. Copy the three staged files `config.txt`,
`kernel8.img` and `system.img` to its root. Keep `roots.txt` on the build host.
The configuration requests 64-bit mode, kernel placement at 2 MiB and a separate
system image at 128 MiB, leaving space for the kernel's zero-initialized data.
The firmware must enable PL011 on the GPIO header and provide the DTB in x0.
The diagnostic expects a 115200 8N1 serial console. It disables Bluetooth to
route PL011. A missing board identification or UART mapping stops boot silently.

## Experimental radio diagnostics

Run `cargo xtask pi-zero-2w --release --radios`. Copy the staged
`yarix-radio.txt` alongside the three normal boot files. This configuration
requires the matching firmware's `overlays/miniuart-bt.dtbo` instead of
`disable-bt.dtbo`. It keeps PL011 on the console header and requests a
fixed 250 MHz core clock for the auxiliary UART. A default rebuild restores
the original console configuration. Both radio workers are optional and
report results on the serial console.

- `pi-bt` resets the controller over H4 at 115200 baud, queries its version
  and performs a passive BLE scan for five seconds or 64 reports. The log
  contains report counts, signal levels and printable advertised names.
  For an explicit link test, append `pi-bt-peer=AA:BB:CC:DD:EE:FF` with
  your own peripheral's public address to the kernel command line. It
  attempts one connection and disconnects immediately. For Classic devices instead,
  use the desktop Agent command `/key set bluetooth` to store a legacy PIN,
  then reboot with `pi-bt` and either `pi-bt-keyboard=AA:BB:CC:DD:EE:FF`
  or `pi-bt-audio=AA:BB:CC:DD:EE:FF`. Use only a trusted test device.
  The driver requires authentication and encryption, saves a legacy link
  key per address and accepts one peer. Remove the PIN after bonding with
  `/key remove bluetooth` (this leaves the link key). Keyboard input expects
  unfragmented boot reports. Audio needs a peer accepting direct SCO over
  HCI, 8 kHz mono CVSD.
- Add `pi-bt-ssp` to the keyboard option to use authenticated Classic
  Secure Simple Pairing instead of a legacy PIN. Read the six-digit code
  on PL011 and enter it on the keyboard. This mode refuses Just Works
  and keeps authenticated bonds separate. BLE HID is unsupported.
- For stereo use `pi-bt pi-bt-a2dp=AA:BB:CC:DD:EE:FF` instead of the SCO
  option. This experimental source requires a controller accepting
  Broadcom 921600 baud, a paired peer or legacy PIN and an AVDTP sink
  supporting 48 kHz stereo SBC, 4 subbands, 16 blocks, SNR and bitpool
  24. The first free audio sink is tried. Remote suspend or disconnect
  ends playback. No AVRCP, headset service negotiation or auto-reconnect.
  Only one Classic role is active per boot.
- To embed an optional trusted Broadcom HCD patch for your controller
  revision, set `YARIX_BT_HCD` to its absolute path during the kernel build.
  The build validates record framing only. It cannot verify authenticity or
  chip compatibility. Without a patch the driver tries the controller ROM.
- `pi-wifi` powers up the module and probes SDIO, checking the manufacturer
  before selecting the Broadcom backplane window and reading the chip ID.
  `pi-sd` takes precedence because both drivers use the same controller.
  For the optional BCM43430 download path, set `YARIX_WIFI_DIR` to an
  absolute directory containing one `brcmfmac43436s-sdio.bin` (revision 1)
  or `brcmfmac43436-sdio.bin` (revision 2) and its matching board file
  with `.bin` replaced by `.raspberrypi,model-zero-2-w.txt`. Only use trusted
  files for the exact board. The kernel checks the chip revision, uploads
  firmware and NVRAM, verifies the bytes, releases the CM3 and checks SDIO
  function 2. Without these files the probe ends after identification.
  The firmware path requests a passive scan and logs SSIDs on serial.
  With a writable data partition use `/key set wifi` in the desktop Agent,
  enter the SSID and WPA2-Personal passphrase, then reboot with `pi-wifi`.
  The driver asks firmware for AES-CCMP and supplicant offload. Check for
  "WPA2 link up", then verify the DHCP lease with `ifconfig` and ping the
  gateway. Use `/key remove wifi` and reboot to forget the network. Only one
  profile is stored. There is no interactive rescan or automatic reconnect.
  The secret store restricts OS access but leaves data unencrypted on disk.
  Use an isolated test network. Without entropy the stack warns about
  predictable ports and sequence numbers and TLS cannot operate.
- Neither firmware nor calibration data is included. The physical board
  test must confirm the pin routing, enabled device-tree nodes, chip
  revision and matching firmware before the next stage of bring-up.

Run `python3 xtask/tests/pi_zero_2w.py --release --radios` to check the
staged configuration, HCI commands and a simulated BLE connection over
QEMU's second UART. A simulated Classic controller checks PIN exchange,
keyboard input, authenticated SSP, bond reuse on reboot, silent SCO
and A2DP packets. When available, FFmpeg independently decodes a silent
SBC frame. The Wi-Fi check covers absence of an SDIO radio and
continued desktop operation. QEMU does not exercise real RF hardware.

## Adding another board

Keep each board's firmware list, DTB and boot arguments in the host
`Board` profile in `xtask/src/pi.rs`. The current kernel's `Wiring` profile
selects pins only for the explicit Zero 2 W compatible string. Check
interrupt routing, DMA aliases, boot protocol and the correct controller
before enabling another model. The card format lives in `yarixos_abi::card`.
The Broadcom download logic in `libs/brcm` depends only on its bus trait.
Run `cargo test -p yarix-brcm` for simulated RAM and corruption checks.

## App updates

Both targets use the same ARM64 userspace and system image format. Rebuild
only the system payload for app changes that retain the kernel ABI. Keep a
matching kernel and system image together when changing that ABI.

The existing bundle format stores an app ID, version and executable path in
`app.json`. Keep new app resources within their bundle and launch by ID.
System apps in `/Applications` currently take precedence over installed apps
in `/data/Applications`. A future updater can stage versioned bundles on
persistent storage, verify signatures and ABI compatibility, and atomically
switch an active version with rollback. This requires a trusted selection
policy for system apps. Copying a duplicate ID into writable storage does
not replace a built-in app. No update service runs in this build.
