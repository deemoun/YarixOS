"""Read two upstream test volumes inside the ARM64 and x86-64 guests.

Pass d0.img from go-filesystems/btrfs:testdata/raid/single.tar.zst, followed
by ColinFinck/ntfs:testdata/testfs1. Only temporary copies are attached.
"""
import argparse
import binascii
import re
import time
import os
import uuid
import shlex
import hashlib
from pathlib import Path
import shutil
import struct
import tempfile

from linux_qt import guest_session, wait_for


def disk_image(path, sources, gpt=False):
    entries = bytearray(16384)
    mbr = bytearray(512)
    mbr[510:] = b"\x55\xaa"
    with path.open("wb") as out:
        sector = 2048
        # Keep table slot 2 vacant to check numbering on both MBR and GPT.
        for slot, kind, source in zip([0, 2], [0x83, 7], sources):
            n = source.stat().st_size // 512
            struct.pack_into("<B3xII", mbr, 450 + 16 * slot, kind, sector, n)
            offset = slot * 128
            entries[offset:offset+16] = uuid.UUID("0fc63daf-8483-4772-8e79-3d69d8477de4" if kind == 0x83 else "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7").bytes_le
            entries[offset+16:offset+32] = uuid.UUID(int=10+slot).bytes_le
            struct.pack_into("<QQ", entries, offset+32, sector, sector+n-1)
            out.seek(512 * sector)
            with source.open("rb") as volume:
                shutil.copyfileobj(volume, out)
            sector += n
        if gpt:
            total = sector + 34
            mbr[446:510] = bytes(64)
            struct.pack_into("<B3xII", mbr, 450, 0xee, 1, total-1)
            for lba, alt, array in [(1,total-1,2),(total-1,1,total-33)]:
                header = bytearray(512)
                struct.pack_into("<8sIIIIQQQQ16sQIII", header, 0, b"EFI PART", 65536, 92, 0, 0,
                                 lba, alt, 34, total-34, uuid.UUID(int=1).bytes_le, array, 128, 128,
                                 binascii.crc32(entries))
                struct.pack_into("<I", header, 16, binascii.crc32(header[:92]))
                out.seek(lba*512)
                out.write(header)
                out.seek(array*512)
                out.write(entries)
        out.seek(0)
        out.write(mbr)


def check(arch, image, gui=True):
    with guest_session(arch, backup_disk=image, backup_readonly=False, mouse=True, memory=768) as (guest, monitor, _):
        def command(s):
            guest.stdin.write((s + "; echo multi-done-$((2+3))\n").encode())
            guest.stdin.flush()
            return wait_for(guest, b"multi-done-5").decode(errors="replace")
        base = "/media/" + ("vdb" if arch == "aarch64" else "usb0")
        report = command("partitioner --storage")
        for slot, label in [(1, "Btrfs"), (3, "NTFS")]:
            assert any(f"{base}p{slot}" in row and label in row and "Read-only" in row
                       for row in report.splitlines()), report
        print(f"{arch} mount inventory verified", flush=True)
        for slot, name, content in [(1, "hello.txt", b"hello-from-single\n"),
                                    (3, "file-with-12345", b"12345"),
                                    (3, "1000-bytes-file", b"12345" * 200)]:
            path = f"{base}p{slot}/{name}"
            result = command(f"echo changed > {path}; echo write-status-$?; sha256sum {path}")
            assert re.search(r"write-status-[1-9][0-9]*", result), result
            assert hashlib.sha256(content).hexdigest() in result, result
        blob = command(f"cp {base}p1/sub/blob.bin /data/blob.bin && linuxrun /linux/bin/busybox md5sum /data/blob.bin")
        assert "9528d8a76a41a9809f82229ed77d0191" in blob, blob
        sparse = command(f"sha256sum {base}p3/sparse-file")
        assert hashlib.sha256(b"12345"+bytes(499995)+b"11111").hexdigest() in sparse, sparse
        children = command(f"ls {base}p3/many_subdirs/512; echo lookup-status-$?")
        assert "lookup-status-0" in children, children
        print(f"{arch} regular, nested and sparse files verified", flush=True)
        if not gui:
            return
        guest.stdin.write(b"partitioner &\n")
        guest.stdin.flush()
        wait_for(guest, b"window shown")
        if arch == "x86_64":
            # Drive real pointer input on x86, where the serial shell has no desktop automation grant.
            def event(line):
                monitor.sendall((line+"\n").encode())
                time.sleep(.07)
            def move(x,y):
                while x or y:
                    dx,dy=max(-70,min(70,x)),max(-70,min(70,y))
                    event(f"mouse_move {dx} {dy}")
                    x-=dx
                    y-=dy
            def click(x,y):
                move(-1500,-1100)
                move(x,y)
                event("mouse_button 1")
                event("mouse_button 0")
            time.sleep(1)
            for slot,y in [(1,526),(3,556)]:
                click(400,y)
                click(957,395)
                wait_for(guest, b"files: window shown")
                print(f"{arch} opened Files for p{slot}", flush=True)
                time.sleep(1)
                if directory := os.environ.get("YARIX_TEST_SCREENSHOTS"):
                    event(f'screendump "{Path(directory) / f"files-p{slot}.ppm"}"')
                processes=command("ps")
                assert re.search(r"(?m)^.*\sfiles\s*$",processes), processes
                event("sendkey alt-f4")
                time.sleep(1)
            return
        for slot in [1,3]:
            steps = [
                'let p = window("Disk Partitioner")',
                'p.click("@mounts")',
                'p.press("End")',
            ]
            if slot == 1:
                steps.append('p.press("Up")')
            steps += [
                'p.click("Open in Files")',
                'let f = window("Files")',
                f'expect f.cwd() == "{base}p{slot}"',
                'f.close()',
            ]
            command("printf '%s\\n' " + " ".join(map(shlex.quote, steps)) + " > /data/open-volume.ys")
            result = command("ys /data/open-volume.ys; echo ui-result-$?")
            assert "ui-result-0" in result, result
        print(f"{arch} Btrfs and NTFS mounted, listed, read and write-protected", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("btrfs", type=Path)
    parser.add_argument("ntfs", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        image = Path(tmp) / "mixed.img"
        for gpt in [False, True]:
            disk_image(image, [args.btrfs, args.ntfs],gpt)
            before = hashlib.sha256(image.read_bytes()).digest()
            for arch in ["aarch64", "x86_64"]:
                check(arch,image,gui=gpt)
                assert hashlib.sha256(image.read_bytes()).digest() == before
                print(f"{arch} {'GPT' if gpt else 'MBR'} passed", flush=True)
