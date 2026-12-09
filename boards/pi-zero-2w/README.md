# Raspberry Pi Zero 2 W early boot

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
uses a fixed mode and draws the cursor in software.

The serial log for the emulated mailbox path includes

```text
pi-zero-2w: mailbox, timer and scheduler OK
pi-zero-2w: HDMI 1024x768, stride 4096, framebuffer 0x1c100000
compositor: ready, first frame on screen
```

After the scheduler checks, the boot CPU releases cores 1–3 using the
firmware spin table when advertised in the device tree. Use `nosmp` to
keep just core 0. The first page of RAM stays reserved for firmware.

USB starts automatically unless `nousb` is set. Connect a boot-protocol
keyboard and mouse before boot. The DWC2 driver supports one directly
attached device or one level of full-speed hub with up to eight ports.
It selects the first boot HID interface per device. Hotplug, high-speed hub
split transactions, extended keys and scroll wheels are unsupported.

Storage is opt-in. Set `pi-sd` in the firmware kernel command line only
when the card slot is routed to the enabled `brcm,bcm2835-sdhci` controller
(IRQ bank 2, line 30). The driver does not switch pin routing or drive
the separate SDHOST controller. The one-bit SD bus uses single-sector
interrupt-driven transfers. I/O errors stop further card access until reboot.
Only GPT partitions of type `6F8C3A52-9D4E-4B17-A3F0-766962656673` are
registered as `sd1`, `sd2`, etc. **Use a disposable test card.** The normal
mount policy automatically formats a selected blank data partition as
vibe-fs. Set `data=sd2` to select partition 2 or `data=none` to skip mounting.

Radio diagnostics are opt-in. Audio and V3D acceleration remain unsupported.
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
  contains report counts and signal levels. Pairing, connections, Bluetooth
  peripherals and audio profiles are unavailable.
- To embed an optional trusted Broadcom HCD patch for your controller
  revision, set `YARIX_BT_HCD` to its absolute path during the kernel build.
  The build validates record framing only. It cannot verify authenticity or
  chip compatibility. Without a patch the driver tries the controller ROM.
- `pi-wifi` powers up the module and probes SDIO, checking the manufacturer
  before selecting the Broadcom backplane window and reading the chip ID.
  `pi-sd` takes precedence because both drivers use the same controller.
  The Wi-Fi probe stops before firmware upload. There is no WLAN interface,
  network scan or association yet. No credentials are needed.
- Neither firmware nor calibration data is included. The physical board
  test must confirm the pin routing, enabled device-tree nodes, chip
  revision and matching firmware before the next stage of bring-up.

Run `python3 xtask/tests/pi_zero_2w.py --release --radios` to check the
staged configuration, HCI commands and simulated advertising report over
QEMU's second UART. The Wi-Fi check covers absence of an SDIO radio and
continued desktop operation. QEMU does not exercise real RF hardware.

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
