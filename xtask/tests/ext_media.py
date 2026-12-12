"""Read independent ext2/ext3 images through both guests' normal mount paths."""
from pathlib import Path
import hashlib
import os
import re
import shutil
import struct
import subprocess
import tempfile

from linux_qt import guest_session, wait_for


def verify(arch, image, digest, kind, filename="nested/payload.bin"):
    with guest_session(arch, backup_disk=image) as (guest, _, _):
        mount = "/media/usb0" if arch == "x86_64" else "/media/vdb"
        guest.stdin.write(b"partitioner --storage; echo inventory-end-$((2+2))\n")
        guest.stdin.flush()
        inventory = wait_for(guest, b"inventory-end-4").decode(errors="replace")
        assert any(mount in row and kind in row and "Read-only" in row
                   for row in inventory.splitlines()), inventory
        guest.stdin.write(f"echo overwrite > {mount}/{filename}; echo write-status-$?; sha256sum {mount}/{filename}\r".encode())
        guest.stdin.flush()
        result = wait_for(guest, digest.encode())
        assert re.search(rb"write-status-[1-9][0-9]*", result), result


def main():
    tool = shutil.which("mke2fs")
    if not tool:
        raise SystemExit("mke2fs is required to generate the test volumes")
    env = os.environ.copy()
    config = Path(tool).with_name("mke2fs.conf")
    if config.is_file():
        env.setdefault("MKE2FS_CONFIG", str(config))
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory)
        source = tmp / "tree"
        nested = source / "nested"
        nested.mkdir(parents=True)
        # Cross direct, single and double indirect blocks on a 1 KiB volume.
        payload = bytes(range(251)) * 1300
        (nested / "payload.bin").write_bytes(payload)
        digest = hashlib.sha256(payload).hexdigest()
        for kind in ["ext2", "ext3"]:
            image = tmp / kind
            with image.open("wb") as disk:
                disk.truncate(16 << 20)
            subprocess.run([tool, "-F", "-q", "-t", kind, "-b", "1024", "-d", source, image],
                           env=env, check=True)
            if kind == "ext3":
                partition = tmp / "partitioned"
                mbr = bytearray(512)
                mbr[450] = 0x83
                struct.pack_into("<II", mbr, 454, 2048, image.stat().st_size // 512)
                mbr[510:] = b"\x55\xaa"
                with partition.open("wb") as disk, image.open("rb") as volume:
                    disk.write(mbr)
                    disk.seek(2048 * 512)
                    shutil.copyfileobj(volume, disk)
                image = partition
            for arch in ["aarch64", "x86_64"]:
                verify(arch, image, digest, kind)
                print(f"{arch} {kind}: guest payload checksum matched", flush=True)


if __name__ == "__main__":
    main()
