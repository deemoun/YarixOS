"""Check desktop scanout and headless boot on QEMU's related 512 MiB Pi 3A+ with a synthetic firmware handoff."""
from pathlib import Path
import argparse
import os
import socket
import struct
import zlib
import uuid
import subprocess
import tempfile

from guest_serial import root, wait_for


def create_card(path):
    entries = bytearray(16384)
    entries[:16] = uuid.UUID("6f8c3a52-9d4e-4b17-a3f0-766962656673").bytes_le
    entries[16:32] = uuid.UUID(int=1).bytes_le
    struct.pack_into("<QQ", entries, 32, 2048, 120000)
    header = bytearray(92)
    struct.pack_into("<8sIIIIQQQQ16sQIII", header, 0, b"EFI PART", 65536, 92,
                     0, 0, 1, 131071, 34, 131038, uuid.UUID(int=2).bytes_le,
                     2, 128, 128, zlib.crc32(entries))
    struct.pack_into("<I", header, 16, zlib.crc32(header))
    with path.open("wb") as disk:
        disk.truncate(64 << 20)
        disk.seek(512)
        disk.write(header)
        disk.seek(1024)
        disk.write(entries)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--radios", action="store_true")
    args = parser.parse_args()
    release = args.release
    flags = ["--release"] if release else []
    if args.radios:
        flags.append("--radios")
    subprocess.run(["cargo", "xtask", "pi-zero-2w", *flags], cwd=root, check=True)
    boot = root / "target/pi-zero-2w" / ("release" if release else "debug") / "boot"
    config = (boot / "config.txt").read_text().splitlines()
    if args.radios:
        assert "dtoverlay=miniuart-bt" in config and "cmdline=yarix-radio.txt" in config
        assert (boot / "yarix-radio.txt").read_text().split() == ["pi-wifi", "pi-bt"]
    else:
        assert "dtoverlay=disable-bt" in config
    kernel = int(next(s.split("=")[1] for s in config if s.startswith("kernel_address=")), 0)
    initrd = int(next(s.split()[2] for s in config if s.startswith("initramfs ")), 0)
    end = initrd + (boot / "system.img").stat().st_size
    with tempfile.TemporaryDirectory() as tmp:
        dtb = Path(tmp) / "board.dtb"
        source = f"""/dts-v1/;
        / {{
            compatible = "raspberrypi,model-zero-2-w", "brcm,bcm2837";
            #address-cells = <1>;
            #size-cells = <1>;
            chosen {{
                bootargs = "pi-sd pi-input-test";
                linux,initrd-start = <{initrd}>;
                linux,initrd-end = <{end}>;
            }};
            memory@0 {{ device_type = "memory"; reg = <0 0x1c000000>; }};
            cpus {{
                #address-cells = <1>;
                #size-cells = <0>;
                cpu@0 {{ device_type = "cpu"; reg = <0>; enable-method = "spin-table"; cpu-release-addr = <0 216>; }};
                cpu@1 {{ device_type = "cpu"; reg = <1>; enable-method = "spin-table"; cpu-release-addr = <0 224>; }};
                cpu@2 {{ device_type = "cpu"; reg = <2>; enable-method = "spin-table"; cpu-release-addr = <0 232>; }};
                cpu@3 {{ device_type = "cpu"; reg = <3>; enable-method = "spin-table"; cpu-release-addr = <0 240>; }};
            }};
            timer {{
                compatible = "arm,armv7-timer";
                interrupt-parent = <&local>;
                interrupts = <0 4>, <1 4>, <3 4>, <2 4>;
            }};
            soc {{
                #address-cells = <1>;
                #size-cells = <1>;
                ranges = <0x7e000000 0x3f000000 0x01000000>, <0x40000000 0x40000000 0x1000>;
                local: interrupt-controller@40000000 {{
                    compatible = "brcm,bcm2836-l1-intc";
                    reg = <0x40000000 0x100>;
                    interrupt-controller;
                    #interrupt-cells = <2>;
                }};
                mailbox@7e00b880 {{ compatible = "brcm,bcm2835-mbox"; reg = <0x7e00b880 0x40>; }};
                interrupt-controller@7e00b200 {{ compatible = "brcm,bcm2836-armctrl-ic"; reg = <0x7e00b200 0x200>; }};
                gpio@7e200000 {{ compatible = "brcm,bcm2835-gpio"; reg = <0x7e200000 0x100>; }};
                aux@7e215000 {{ compatible = "brcm,bcm2835-aux"; reg = <0x7e215000 8>; }};
                serial@7e215040 {{ compatible = "brcm,bcm2835-aux-uart"; reg = <0x7e215040 0x40>; interrupts = <1 29>; }};
                usb@7e980000 {{ compatible = "brcm,bcm2835-usb"; reg = <0x7e980000 0x10000>; interrupts = <1 9>; }};
                mmc@7e300000 {{ compatible = "brcm,bcm2835-sdhci"; reg = <0x7e300000 0x100>; interrupts = <2 30>; }};
                serial@7e201000 {{ compatible = "arm,pl011"; reg = <0x7e201000 0x1000>; }};
            }};
        }};"""
        # Stand in for firmware: mov x0, #0x100000 (DTB), then b kernel.
        stub = Path(tmp) / "entry.bin"
        stub.write_bytes(struct.pack("<II", 0xd2a00200, 0x14000000 | ((kernel - 0x80004) >> 2)))
        cmd = ["qemu-system-aarch64", "-machine", "raspi3ap", "-accel", "tcg",
               "-display", "none", "-serial", "mon:stdio", "-no-reboot",
               "-kernel", stub]
        for file, address in [(dtb, 0x100000), (boot / "kernel8.img", kernel),
                              (boot / "system.img", initrd)]:
            cmd.extend(["-device", f"loader,file={file},addr={address},force-raw=on"])
        card = Path(tmp) / "sd.img"
        create_card(card)
        cmd.extend(["-drive", f"file={card},format=raw,if=sd"])
        for index, hdmi in enumerate([True, True, False]):
            tree = source if hdmi else source.replace("brcm,bcm2835-mbox", "test,absent")
            if not hdmi:
                tree = tree.replace("pi-sd pi-input-test", "nosmp nousb")
            subprocess.run(["dtc", "-q", "-O", "dtb", "-o", dtb], input=tree.encode(), check=True)
            with subprocess.Popen(cmd + ["-device", "usb-kbd", "-device", "usb-mouse"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT) as guest:
                try:
                    if hdmi:
                        wait_for(guest, b"smp: 4 CPUs online",
                                 b"on sd1 (formatted)," if index == 0 else b"on sd1,",
                                 b"first frame on screen", b"USB: Mouse ready")
                        check_display(guest, Path(tmp) / "desktop.ppm")
                    else:
                        wait_for(guest, b"no framebuffer, serial diagnostic complete")
                finally:
                    guest.kill()
        check_radios(cmd, source, dtb)
    print("PASS: Pi radio diagnostics, SMP, storage, USB input, desktop and headless boot")


def check_radios(cmd, source, dtb):
    tree = source.replace("pi-sd pi-input-test", "pi-bt pi-wifi nousb")
    subprocess.run(["dtc", "-q", "-I", "dts", "-O", "dtb", "-o", dtb],
                   input=tree.encode(), check=True)
    peer, uart = socket.socketpair()
    with peer, uart:
        peer.settimeout(5)
        options = ["-chardev", f"socket,id=hci,fd={uart.fileno()}", "-serial", "chardev:hci"]
        with subprocess.Popen(cmd + options, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, pass_fds=(uart.fileno(),)) as guest:
            try:
                def receive(size):
                    packet = bytearray()
                    while len(packet) < size:
                        chunk = peer.recv(size - len(packet))
                        assert chunk
                        packet.extend(chunk)
                    return packet

                commands = [(0x0c03, b""), (0x1001, b"")]
                if "YARIX_BT_HCD" in os.environ:
                    patch = Path(os.environ["YARIX_BT_HCD"]).read_bytes()
                    commands.append((0xfc2e, b""))
                    pos = 0
                    while pos < len(patch):
                        op, length = struct.unpack_from("<HB", patch, pos)
                        commands.append((op, patch[pos+3:pos+3+length]))
                        pos += 3 + length
                    commands.append((0x0c03, b""))
                commands.extend([(0x0c01, None), (0x2001, None),
                                 (0x200b, bytes([0, 96, 0, 48, 0, 0, 0])),
                                 (0x200c, bytes([1, 1])), (0x200c, bytes([0, 0]))])
                for op, expected in commands:
                    header = receive(4)
                    assert header[:3] == struct.pack("<BH", 1, op), header
                    args = receive(header[3])
                    assert expected is None or args == expected
                    extra = bytes([9, 1, 0, 9, 15, 0, 0, 0]) if op == 0x1001 else b""
                    peer.sendall(struct.pack("<BBBBHB", 4, 14, 4 + len(extra), 1, op, 0) + extra)
                    if op == 0x200c and args == b"\x01\x01":
                        peer.sendall(bytes([4, 62, 12, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 0, 214]))
                        peer.settimeout(9)
                wait_for(guest, b"Bluetooth: scan complete, 1 reports", b"Wi-Fi: SDIO unavailable",
                         b"first frame on screen")
            finally:
                guest.kill()


def check_display(guest, path):
    # HMP over stdio keeps the test independent of host display and sockets.
    guest.stdin.write(b"\x01c")
    guest.stdin.flush()
    wait_for(guest, b"(qemu)")
    guest.stdin.write(f'screendump "{path}"\n'.encode())
    guest.stdin.flush()
    wait_for(guest, b"(qemu)")
    guest.stdin.write(b"sendkey a\n")
    guest.stdin.flush()
    wait_for(guest, b"Keyboard input delivered")
    guest.stdin.write(b"mouse_move 40 20\n")
    guest.stdin.flush()
    wait_for(guest, b"Mouse input delivered")
    magic, size, depth, pixels = path.read_bytes().split(b"\n", 3)
    assert (magic, size, depth) == (b"P6", b"1024 768", b"255")
    assert len(pixels) == 1024 * 768 * 3

    def region(x, y, width, height):
        for row in range(y, y + height):
            offset = (row * 1024 + x) * 3
            for i in range(offset, offset + width * 3, 3):
                yield pixels[i:i+3]

    # The teal Home icon checks RGB order. The bright cursor checks the
    # software overlay and the bottom panel catches stride mistakes.
    for y in [8, 716]:
        assert any(g > 140 and b > 130 and r < 110 for r, g, b in region(8, y, 64, 52))
    assert any(min(rgb) > 175 for rgb in region(500, 370, 44, 48))


if __name__ == "__main__":
    main()
