"""Exercise an offline yarix-fs shrink, grow and refusal in each guest."""
from pathlib import Path
import hashlib
import subprocess
import tempfile

from linux_qt import guest_session, wait_for, root


def check(arch):
    with tempfile.TemporaryDirectory() as fixture:
        shared = Path(fixture)
        payload = bytes(range(256)) * 64
        (shared / "payload").write_bytes(payload)
        tool = root / "target/debug/examples/yarix-fs"
        subprocess.run([tool, "mkfs", shared / "volume.img", "--size", "8M"], check=True)
        subprocess.run([tool, "put", shared / "volume.img", shared / "payload", "/payload"], check=True)
        offset = (shared / "volume.img").read_bytes().index(payload)
        subprocess.run([tool, "mkfs", shared / "occupied.img", "--size", "8M"], check=True)
        (shared / "large-file").write_bytes(payload * 320)
        subprocess.run([tool, "put", shared / "occupied.img", shared / "large-file", "/large"], check=True)
        check_guest(arch, shared, offset, payload)


def check_guest(arch, shared, offset, payload):
    with guest_session(arch, shared=shared, memory=768) as (guest, _, _):
        def run(command, status=0):
            guest.stdin.write((command + "; echo resize-result-$?-done\n").encode())
            guest.stdin.flush()
            return wait_for(guest, f"resize-result-{status}-done".encode())

        run("partitioner --create /data/before.img yarix-fs:8:/shared/volume.img ext2:2")
        for src, mib, dest in [("before", 4, "small"), ("small", 8, "grown")]:
            report = run(f"partitioner --resize-copy /data/{src}.img 1 {mib} /data/{dest}.img")
            assert f"Verified partition 1 at {mib} MiB".encode() in report, report
            assert f"{mib} MiB".encode() in run(f"partitioner --inspect /data/{dest}.img")
            assert "1 files" in run(f"partitioner --check-image /data/{dest}.img").decode()
            # This resize preserves extents. Verify the bytes at the known allocated extent.
            sector = 2048 + offset // 512
            assert offset % 512 == 0
            command = f"linuxrun /linux/bin/busybox dd if=/data/{dest}.img bs=512 skip={sector} count={len(payload)//512} | sha256sum"
            assert hashlib.sha256(payload).hexdigest().encode() in run(command)
        run("partitioner --resize-copy /data/grown.img 1 9 /data/overlap.img", 1)
        run("partitioner --resize-copy /data/grown.img 2 1 /data/unsupported.img", 1)
        run("partitioner --resize-copy /data/before.img 1 4 /data/small.img", 1)
        run("partitioner --resize /data/before.img 1 4")
        assert b"4 MiB" in run("partitioner --inspect /data/before.img")
        assert b"1 files" in run("partitioner --check-image /data/before.img")
        run("partitioner --create /data/occupied.img yarix-fs:8:/shared/occupied.img")
        rejection = run("partitioner --resize /data/occupied.img 1 4", 1)
        assert b"NoSpace" in rejection, rejection
        assert b"8 MiB" in run("partitioner --inspect /data/occupied.img")
        print(f"{arch}: shrink, grow, overlap, unsupported format and existing destination passed", flush=True)


if __name__ == "__main__":
    for architecture in ("aarch64", "x86_64"):
        check(architecture)
