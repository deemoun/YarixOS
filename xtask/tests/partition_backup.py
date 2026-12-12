"""Compare full disk, MBR and EFI backups with a disk of known geometry."""
import binascii
import hashlib
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import uuid

from guest_serial import root, wait_for
from linux_qt import guest_session


def fixture(sectors=8192):
    disk = bytearray(bytes(range(256)) * (sectors * 2))
    entries = bytearray(16384)
    entries[:16] = uuid.UUID("c12a7328-f81f-11d2-ba4b-00a0c93ec93b").bytes_le
    entries[16:32] = uuid.UUID(int=2).bytes_le
    struct.pack_into("<QQ", entries, 32, sectors//4, sectors//2-1)
    disk[:512] = bytes(512)
    disk[450] = 0xee
    struct.pack_into("<II", disk, 454, 1, sectors - 1)
    disk[510:512] = b"\x55\xaa"
    for lba, alt, array in [(1, sectors - 1, 2), (sectors - 1, 1, sectors - 33)]:
        hdr = bytearray(512)
        struct.pack_into("<8sIIIIQQQQ16sQIII", hdr, 0, b"EFI PART", 65536, 92, 0, 0,
                         lba, alt, 34, sectors - 34, uuid.UUID(int=1).bytes_le,
                         array, 128, 128, binascii.crc32(entries))
        struct.pack_into("<I", hdr, 16, binascii.crc32(hdr[:92]))
        disk[lba*512:(lba+1)*512] = hdr
        disk[array*512:array*512+len(entries)] = entries
    return bytes(disk)


def run(arch):
    disk = fixture()
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp) / "fixture.img"
        src.write_bytes(disk)
        def seed(volume):
            subprocess.run([root/"target/debug/examples/yarix-fs", "put", volume,
                            src, "/fixture.img"], check=True)
        with guest_session(arch, seed=seed, mouse=True, memory=768) as (guest, _, _):
            def command(s):
                guest.stdin.write((s+"; echo backup-done-$((1+1))\n").encode())
                guest.stdin.flush()
                return wait_for(guest,b"backup-done-2").decode(errors="replace")
            for mode, expected in [("full",disk), ("mbr",disk[:512]), ("efi",disk[2048*512:4096*512])]:
                dest = "/data/"+mode+".bak"
                line = f"partitioner --backup {mode} /data/fixture.img {dest}"
                report = command(line)
                assert f"Saved {len(expected)} bytes" in report, report
                repeat = command(line)
                assert "Saved " not in repeat and "partitioner:" in repeat, repeat
                check = command(f"sha256sum {dest}")
                assert hashlib.sha256(expected).hexdigest() in check, check
            bad = command("partitioner --backup efi /data/mbr.bak /data/invalid.bak")
            assert "partitioner:" in bad and "Saved " not in bad, bad
        print(f"{arch}: full, MBR and ESP backups matched source bytes", flush=True)


def disk_backup(arch):
    data = fixture(512)
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp)/"source.img"
        source.write_bytes(data)
        with guest_session(arch, mouse=True, memory=768, backup_disk=source) as (guest, monitor, _):
            def monitor_cmd(line, delay=.14):
                monitor.sendall((line+"\n").encode())
                time.sleep(delay)

            def key(code):
                monitor_cmd(f"sendkey {code} 60")

            def type_text(text):
                for char in text:
                    key({" ": "spc", "/": "slash", ".": "dot"}.get(char, char))

            def move(dx, dy):
                while dx or dy:
                    x, y = max(-70, min(70, dx)), max(-70, min(70, dy))
                    monitor_cmd(f"mouse_move {x} {y}", .035)
                    dx -= x
                    dy -= y

            def click():
                monitor_cmd("mouse_button 1")
                monitor_cmd("mouse_button 0")

            key("alt-f1")
            time.sleep(.3)
            type_text("disk partitioner")
            key("ret")
            wait_for(guest, b"partitioner: window shown")
            time.sleep(1)
            move(-2000, -1500)
            move(325, 293)
            click()  # Second guest disk in Current storage.
            move(243, -178)
            click()  # Backup tab.
            move(-173, 214)
            click()
            type_text("/data/physical.img")
            move(235, 43)
            click()
            digest = hashlib.sha256(data).hexdigest()
            for _ in range(30):
                time.sleep(1)
                guest.stdin.write(b"sha256sum /data/physical.img; echo disk-checked-$((1+1))\n")
                guest.stdin.flush()
                result = wait_for(guest,b"disk-checked-2").decode(errors="replace")
                if digest in result:
                    break
            else:
                raise AssertionError(result)
            print(f"{arch}: physical disk copied through the desktop backup tab", flush=True)


if __name__ == "__main__":
    for architecture in ("aarch64","x86_64"):
        run(architecture)
        disk_backup(architecture)
