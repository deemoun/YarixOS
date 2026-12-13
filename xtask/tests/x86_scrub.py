"""Inject a bad data sector into a disposable volume and let idle scrub find it."""
import argparse
import mmap
import subprocess

from guest_serial import wait_for
from linux_qt import guest_session, root


def seed(disk):
    source = disk.with_name("payload")
    source.write_bytes(b"Z" * 8192)
    subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk, source, "/damage"], check=True)
    with disk.open("r+b") as image, mmap.mmap(image.fileno(), 0) as blocks:
        offset = blocks.find(b"Z" * 4096)
        assert offset > 0 and offset % 4096 == 0
        blocks[offset + 53] ^= 1


def run(bios):
    with guest_session("x86_64", bios=bios, seed=seed, memory=768) as (guest, _, _):
        # Never open /damage in the guest. Only the background scan should find it.
        guest.stdin.write(b"\x03\nsleep 1; bootlog; echo hi > /data/writetest; echo scrub-$((3+4))-done\n")
        guest.stdin.flush()
        log = wait_for(guest, b"scrub-7-done")
        for marker in (b"DataFault", b"/data error: reopening read-only", b"scrub stopped", b"read-only filesystem"):
            assert marker in log, (marker, log[-1400:])
        print("PASS: idle scrub detected data corruption and blocked writes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bios", action="store_true")
    run(parser.parse_args().bios)
