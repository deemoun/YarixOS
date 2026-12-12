"""Create a GPT inside each guest and independently inspect the on-disk sectors."""
import binascii
from pathlib import Path
import struct
import subprocess
import shutil
import time
import tempfile
from guest_serial import root, wait_for
from linux_qt import guest_session


def check_image(path):
    with path.open("rb") as f:
        def at(offset, size):
            f.seek(offset)
            return f.read(size)

        used = path.stat().st_size // 512
        assert at(450, 1) == b"\xee" and at(510, 2) == b"\x55\xaa"
        def table(lba):
            header = bytearray(at(lba * 512, 92))
            assert header[:8] == b"EFI PART"
            crc, = struct.unpack_from("<I", header, 16)
            header[16:20] = bytes(4)
            assert binascii.crc32(header) == crc
            base, count, size, crc = struct.unpack_from("<QIII", header, 72)
            entries = at(base * 512, count * size)
            assert binascii.crc32(entries) == crc
            return entries
        entries = table(1)
        assert entries == table(used - 1)
        for i, name in enumerate(["yarix-fs", "FAT32", "exFAT", "ext2", "ext3", "Btrfs"]):
            entry = entries[i * 128:(i + 1) * 128]
            start, end = struct.unpack_from("<QQ", entry, 32)
            assert start % 2048 == 0 and end > start
            assert entry[56:].decode("utf-16le").rstrip("\0") == name
            base = start * 512
            if name == "FAT32":
                assert at(base + 82, 8) == b"FAT32   "
                assert at(base, 512) == at(base + 6 * 512, 512)
            if name == "exFAT":
                boot = at(base, 12 * 512)
                assert boot == at(base + 12 * 512, len(boot))
                total = 0
                for n, byte in enumerate(boot[:11 * 512]):
                    if n not in (106, 107, 112):
                        total = (((total >> 1) | (total << 31)) + byte) & 0xffffffff
                assert boot[11 * 512:] == struct.pack("<I", total) * 128
                fat, fat_length, heap, clusters, root = struct.unpack_from("<IIIII", boot, 80)
                assert heap >= fat + fat_length and root - 2 < clusters
                cluster_bytes = 1 << (boot[108] + boot[109])
                def allocation(cluster):
                    return struct.unpack("<I", at(base + fat * 512 + cluster * 4, 4))[0]
                def payload(cluster, size):
                    data = bytearray()
                    while len(data) < size:
                        assert 2 <= cluster < clusters + 2
                        data += at(base + heap * 512 + (cluster - 2) * cluster_bytes, cluster_bytes)
                        cluster = allocation(cluster)
                    assert cluster == 0xffffffff
                    return data[:size]
                directory = payload(root, 96)
                assert directory[::32] == bytes.fromhex("838182")
                bitmap = payload(struct.unpack_from("<I", directory, 52)[0],
                                 struct.unpack_from("<Q", directory, 56)[0])
                assert sum(byte.bit_count() for byte in bitmap) == root - 1
                upcase = payload(struct.unpack_from("<I", directory, 84)[0],
                                 struct.unpack_from("<Q", directory, 88)[0])
                assert struct.unpack_from("<H", upcase, 2 * ord("a"))[0] == ord("A")
                crc = 0
                for byte in upcase:
                    crc = (((crc >> 1) | (crc << 31)) + byte) & 0xffffffff
                assert crc == struct.unpack_from("<I", directory, 68)[0]
            if name in ("ext2", "ext3"):
                assert at(base + 1080, 2) == b"\x53\xef"
                assert bool(at(base + 1116, 1)[0] & 4) == (name == "ext3")
                if name == "ext3":
                    assert at(base + 9 * 4096, 8) == bytes.fromhex("c03b399800000004")
            if name in ("ext2", "ext3", "FAT32"):
                validator = {"ext2": "e2fsck", "ext3": "e2fsck", "FAT32": "fsck_msdos"}[name]
                executable = shutil.which(validator)
                if not executable and validator == "e2fsck":
                    tool = Path.home() / "Library/Android/sdk/emulator/bin64/e2fsck"
                    executable = str(tool) if tool.exists() else None
                if executable:
                    volume = path.parent / (name + ".img")
                    volume.write_bytes(at(base, (end - start + 1) * 512))
                    subprocess.run([executable, "-fn" if validator == "e2fsck" else "-n",
                                    str(volume)], check=True)
            if name == "Btrfs":
                assert at(base + 65536, 4096) == bytes(4096)


def run(arch):
    with guest_session(arch, mouse=True, memory=768) as (guest, monitor, work):
        def command(line):
            guest.stdin.write((line + "; echo part-done-$((1+1))\n").encode())
            guest.stdin.flush()
            return wait_for(guest, b"part-done-2").decode(errors="replace")
        inventory = command("partitioner --storage")
        assert "/data" in inventory and "yarix-fs" in inventory and "Disk" in inventory, inventory
        dest = "/data/partition-test.img"
        result = command(f"partitioner --create {dest} yarix-fs:8 FAT32:36 exFAT:8 ext2:8 ext3:8 Btrfs:8")
        assert "LBA 2048" in result and "Unformatted / unknown" in result, result
        assert "LBA 2048" in command(f"partitioner --inspect {dest}")
        assert "partitioner:" in command(f"partitioner --create {dest} ext2:8")
        guest.stdin.write(b"partitioner &\n")
        guest.stdin.flush()
        wait_for(guest,b"partitioner: window shown")
        # The desktop starts at 1280x800 with the native window centered.
        def move(dx, dy):
            while dx or dy:
                x = max(-70, min(70, dx))
                y = max(-70, min(70, dy))
                monitor.sendall(f"mouse_move {x} {y}\n".encode())
                dx -= x
                dy -= y
                time.sleep(0.04)

        def click():
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(0.12)
            monitor.sendall(b"mouse_button 0\n")
            time.sleep(0.3)

        move(-1800, -1000)
        move(436, 114)
        click()  # Disk image planner tab.
        move(308, 297)
        click()  # Add the default yarix-fs partition.
        move(0, 40)
        click()  # Create GPT image.
        for _ in range(10):
            if "LBA 2048" in command("partitioner --inspect /data/home/disk.img"):
                break
            time.sleep(0.2)
        else:
            raise AssertionError("Image created from the GUI was not readable")
        failure = command("partitioner --create /data/bad.img Btrfs:8:/data/home/disk.img")
        assert "matching raw filesystem" in failure, failure
        assert "LBA 2048" in command("partitioner --create /data/bad.img ext2:2")
        command("sync")
        guest.kill()
        guest.wait()
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "created.img"
            subprocess.run([root / "target/debug/examples/yarix-fs", "get", work / "data.img",
                            "/partition-test.img", image], check=True)
            check_image(image)
            # Attach the generated GPT as the actual disk on the next boot.
            with guest_session(arch, memory=768, seed=lambda target: shutil.copyfile(image, target)) as (probe, _, _):
                probe.stdin.write(b"partitioner --storage; echo storage-finished-$((1+1))\n")
                probe.stdin.flush()
                report = wait_for(probe, b"storage-finished-2").decode(errors="replace")
                for name in ("FAT32", "exFAT", "ext2", "ext3", "Btrfs"):
                    assert name + "  GPT" in report, report
        print(f"{arch}: create, inspect, exclusive destination and independent format checks passed", flush=True)


if __name__ == "__main__":
    for arch in ("aarch64", "x86_64"):
        run(arch)
