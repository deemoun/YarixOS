"""Check desktop scanout and headless boot on QEMU's related 512 MiB Pi 3A+ with a synthetic firmware handoff."""
from pathlib import Path
import argparse
import hashlib
import shutil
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


def create_optical(path):
    """ISO 9660 primary volume with the same YARIX.TXT payload as the FAT fixture."""
    image = bytearray(24 * 2048)
    def record(name, extent, size, flags):
        entry = bytearray((34 + len(name)) // 2 * 2)
        entry[0] = len(entry)
        for offset, value in [(2, extent), (10, size)]:
            struct.pack_into("<I", entry, offset, value)
            struct.pack_into(">I", entry, offset + 4, value)
        entry[25] = flags
        entry[28] = entry[31] = 1
        entry[32] = len(name)
        entry[33:33 + len(name)] = name
        return entry
    for sector, kind in [(16, 1), (17, 255)]:
        image[sector*2048:sector*2048+7] = bytes([kind]) + b"CD001\x01"
    base = 16 * 2048
    image[base+128:base+132] = bytes([0, 8, 8, 0])
    root = record(bytes([0]), 20, 2048, 2)
    image[base+156:base+190] = root
    directory = root + record(bytes([1]), 20, 2048, 2) + record(b"YARIX.TXT;1", 21, 519, 0)
    image[20*2048:20*2048+len(directory)] = directory
    image[21*2048+509:21*2048+519] = b"Yarix test"
    path.write_bytes(image)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--radios", action="store_true")
    parser.add_argument("--card", type=Path, help="exercise a private copy of a packaged SD image")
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
                sdhost@7e202000 {{ compatible = "brcm,bcm2835-sdhost"; reg = <0x7e202000 0x100>; interrupts = <2 24>; }};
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
        stick = Path(tmp) / "usb.img"
        with stick.open("wb") as drive:
            drive.truncate(8 << 20)
            # FAT16, root at sector 65, file clusters 2 -> 5.
            sector = bytearray(512)
            struct.pack_into("<HBHBHHBH", sector, 11, 512, 1, 1, 1, 16, 16384, 248, 64)
            sector[510:] = bytes([85, 170])
            drive.write(sector)
            drive.write(struct.pack("<6H", 65528, 65535, 5, 0, 0, 65535))
            drive.seek(65*512)
            drive.write(b"YARIX   TXT" + bytes(15) + struct.pack("<HI", 2, 519))
            drive.seek(66*512+509)
            drive.write(b"Yar")
            drive.seek(69*512)
            drive.write(b"ix test")
        cmd.extend(["-drive", f"if=none,id=stick,file={stick},format=raw"])
        optical = Path(tmp) / "disc.iso"
        create_optical(optical)
        cmd.extend(["-drive", f"if=none,id=disc,file={optical},format=raw,media=cdrom,readonly=on"])
        card = Path(tmp) / "sd.img"
        create_card(card)
        cmd.extend(["-drive", f"file={card},format=raw,if=sd"])
        for index, hdmi in enumerate([True, True, False, False]):
            tree = source if hdmi else source.replace("brcm,bcm2835-mbox", "test,absent")
            if index == 1:
                tree = tree.replace("pi-sd pi-input-test", "pi-sd pi-input-test pi-v3d")
            if not hdmi:
                tree = tree.replace("pi-sd pi-input-test", "nosmp nousb" if index == 2 else "pi-gadget")
            subprocess.run(["dtc", "-q", "-O", "dtb", "-o", dtb], input=tree.encode(), check=True)
            with subprocess.Popen(cmd + ["-device", "usb-kbd", "-device", "usb-mouse"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT) as guest:
                try:
                    if hdmi:
                        wait_for(guest, b"smp: 4 CPUs online",
                                 b"on sd1 (formatted)," if index == 0 else b"on sd1,",
                                 b"first frame on screen", b"USB: Mouse ready")
                        check_display(guest, Path(tmp) / "desktop.ppm")
                    elif index == 3:
                        wait_for(guest, b"USB: virtual display ready", b"first frame on screen")
                    else:
                        wait_for(guest, b"no framebuffer, serial diagnostic complete")
                finally:
                    guest.kill()
        # Keep the existing filesystem and switch the slot to SDHOST.
        # The SDHCI controller can now probe Wi-Fi independently.
        check_radios(cmd, source, dtb)
        # Edit only the private GPT data partition, with QEMU stopped.
        partition = Path(tmp) / "partition.img"
        subprocess.run(["cargo", "run", "-p", "xtask", "--example", "pi_test_disk",
                        "--", partition], check=True, cwd=root)
        with card.open("r+b") as disk:
            disk.seek(2048*512)
            disk.write(partition.read_bytes())
        for mode in ("keyboard", "audio", "ssp", "a2dp"):
            check_radios(cmd, source, dtb, mode)
        print("PASS: Classic PIN pairing, HID input, SSP, saved bond, silent SCO and A2DP exchange")
        if args.card:
            check_packaged_card(cmd, source, dtb, args.card, card)
    print("PASS: Pi radio diagnostics, SMP, storage, USB input, desktop and headless boot")


def check_packaged_card(cmd, source, dtb, image, card):
    shutil.copyfile(image, card)
    def boot_hash():
        with card.open("rb") as disk:
            sector = disk.read(512)
            assert sector[:8] == b"YARIXSD1"
            assert struct.unpack_from("<II", sector, 454) == (2048, 131072)
            assert struct.unpack_from("<II", sector, 470) == (133120, 391168)
            disk.seek(2048 * 512)
            digest = hashlib.sha256()
            for _ in range(64):
                digest.update(disk.read(1 << 20))
            return digest.digest()

    before = boot_hash()
    tree = source.replace("pi-sd pi-input-test", "pi-sdhost data=sd2 nousb")
    subprocess.run(["dtc", "-q", "-O", "dtb", "-o", dtb], input=tree.encode(), check=True)
    for marker in [b"on sd2 (formatted),", b"on sd2,"]:
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT) as guest:
            try:
                wait_for(guest, marker, b"first frame on screen")
            finally:
                guest.kill()
        assert boot_hash() == before
    print("PASS: packaged SDHOST image formatted and remounted, FAT32 unchanged")


def check_classic(peer, receive, guest, mode):
    address = bytes(range(1, 7))
    bond = bytes(range(16))

    def command(op):
        header = receive(4)
        assert header[:3] == struct.pack("<BH", 1, op), header
        return receive(header[3])

    def event(code, payload):
        peer.sendall(bytes([4, code, len(payload)]) + payload)

    def status(op):
        event(15, struct.pack("<BBH", 0, 1, op))

    assert command(0x405)[:6] == address
    status(0x405)
    event(3, bytes([0, 1, 0]) + address + bytes([1, 0]))
    assert command(0x411) == bytes([1, 0])
    status(0x411)
    event(23, address)
    if mode == "ssp":
        assert command(0x40c) == address
        event(49, address)
        assert command(0x42b) == address + bytes([0, 0, 3])
        event(59, address + struct.pack("<I", 378129))
        event(54, bytes(1) + address)
        event(24, address + bond + bytes([5]))
    elif mode == "keyboard":
        assert command(0x40c) == address
        event(22, address)
        assert command(0x40d) == address + bytes([6]) + b"938572" + bytes(10)
        event(24, address + bond + bytes(1))
    else:
        assert command(0x40b) == address + bond
    event(6, bytes([0, 1, 0]))
    assert command(0x413) == bytes([1, 0, 1])
    status(0x413)
    event(8, bytes([0, 1, 0, 1]))
    if mode == "audio":
        assert len(command(0x428)) == 17
        status(0x428)
        event(44, bytes([0, 2, 0]) + address + bytes([0, 6, 0, 30, 0, 30, 0, 2]))
        peer.sendall(bytes([3, 2, 0, 30]) + bytes(30))
        assert receive(34) == bytes([3, 2, 0, 30]) + bytes(30)
        wait_for(guest, b"SCO voice ready")
        return

    def acl(cid, data):
        return struct.pack("<BHHHH", 2, 0x2001, len(data)+4, len(data), cid) + bytes(data)

    for i in range(2):
        tag, local, remote = 1+2*i, 64+i, 80+i
        assert receive(17) == acl(1, [2, tag, 4, 0, 25 if mode == "a2dp" else 17+2*i, 0, local, 0])
        peer.sendall(acl(1, [3, tag, 8, 0, remote, 0, local, 0, 0, 0, 0, 0]))
        assert receive(21) == acl(1, [4, tag+1, 8, 0, remote, 0, 0, 0, 1, 2, 128, 0])
        peer.sendall(acl(1, [4, 9, 4, 0, local, 0, 0, 0]))
        assert receive(19) == acl(1, [5, 9, 6, 0, remote, 0, 0, 0, 0, 0])
        peer.sendall(acl(1, [5, tag+1, 6, 0, local, 0, 0, 0, 0, 0]))
        if mode == "a2dp":
            def signal(request, response):
                assert receive(9+len(request)) == acl(80, request)
                peer.sendall(acl(64, [request[0]+2, request[1]] + response))
            if i == 0:
                signal([16, 1], [8, 8])
                signal([32, 2, 8], [1, 0, 7, 6, 0, 0, 255, 255, 2, 53])
                signal([48, 3, 8, 4, 1, 0, 7, 6, 0, 0, 18, 26, 24, 24], [])
                signal([64, 6, 8], [])
            else:
                signal([80, 7, 8], [])
                data = receive(78)
                assert data[:22] == acl(81, bytes([128, 96]) + bytes(6) + b"YARX" + bytes([1]) + bytes(56))[:22]
                assert data[22:25] == bytes([156, 250, 24])
                assert data[30:] == bytes([109, 182, 219])*16
                if shutil.which("ffmpeg"):
                    decoded = subprocess.run(["ffmpeg", "-v", "error", "-f", "sbc", "-i",
                                              "-", "-f", "s16le", "-"], input=data[22:],
                                             stdout=subprocess.PIPE, check=True)
                    assert decoded.stdout == bytes(256)
                return
    assert receive(10) == acl(80, [112])
    peer.sendall(acl(64, [0]))
    peer.sendall(acl(65, [161, 0, 0, 4, 0, 0, 0, 0, 0]))
    wait_for(guest, b"Bluetooth: key delivered")


def check_radios(cmd, source, dtb, mode="peer"):
    tree = source.replace("pi-sd pi-input-test", "pi-sdhost pi-bt pi-wifi nousb pi-bt-peer=06:05:04:03:02:01")
    if mode != "peer":
        tree = tree.replace("pi-bt-peer=", f"pi-input-test pi-bt-{mode}=")
    if mode == "ssp":
        tree = tree.replace("pi-bt-ssp=", "pi-bt-ssp pi-bt-keyboard=")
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
                if mode != "peer":
                    commands = commands[:-4]
                    if mode == "a2dp":
                        commands.append((0xfc18, bytes([0, 0, 0, 16, 14, 0])))
                    if mode == "ssp":
                        commands.append((0x0c56, bytes([1])))
                for op, expected in commands:
                    header = receive(4)
                    assert header[:3] == struct.pack("<BH", 1, op), header
                    args = receive(header[3])
                    assert expected is None or args == expected
                    extra = bytes([9, 1, 0, 9, 15, 0, 0, 0]) if op == 0x1001 else b""
                    peer.sendall(struct.pack("<BBBBHB", 4, 14, 4 + len(extra), 1, op, 0) + extra)
                    if op == 0x200c and args == b"\x01\x01":
                        peer.sendall(bytes([4, 62, 17, 2, 1, 0, 0, 1, 2, 3, 4, 5, 6, 5, 4, 9, 80, 97, 100, 214]))
                        peer.settimeout(9)
                if mode != "peer":
                    return check_classic(peer, receive, guest, mode)
                assert receive(4) == bytes([1, 13, 32, 25])
                address = bytes(range(1, 7))
                assert receive(25)[6:12] == address
                peer.sendall(bytes([4, 15, 4, 0, 1, 13, 32]))
                peer.sendall(bytes([4, 62, 19, 1, 0, 1, 0, 0, 0]) + address + bytes(7))
                assert receive(7) == bytes([1, 6, 4, 3, 1, 0, 19])
                peer.sendall(bytes([4, 15, 4, 0, 1, 6, 4, 4, 5, 4, 0, 1, 0, 19]))
                wait_for(guest, b"LE link connected and disconnected", b"advertised name Pad",
                         b"Bluetooth: scan complete, 1 reports", b"Wi-Fi: SDIO unavailable", b"on sd1,",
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
    guest.stdin.write(b"mouse_move 0 0 1\n")
    guest.stdin.flush()
    wait_for(guest, b"USB: wheel delivered")
    guest.stdin.write(b"device_add usb-storage,id=drive1,drive=stick,port=1.3\n")
    guest.stdin.flush()
    wait_for(guest, b"16384 sectors at /usb4/disk.img", b"fragmented FAT file read")
    guest.stdin.write(b"device_del drive1\n")
    guest.stdin.flush()
    wait_for(guest, b"stale disk rejected")
    guest.stdin.write(b"device_add usb-storage,id=cd1,drive=disc,port=1.3\n")
    guest.stdin.flush()
    wait_for(guest, b"ISO 9660 file read")
    guest.stdin.write(b"device_del cd1\n")
    guest.stdin.flush()
    wait_for(guest, b"stale disk rejected")
    guest.stdin.write(b"device_add usb-kbd,id=extra,port=1.3\n")
    guest.stdin.flush()
    wait_for(guest, b"USB: Keyboard ready")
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
