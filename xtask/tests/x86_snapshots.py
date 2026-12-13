"""Check file restore, read-only recovery, and next-boot rollback on disposable media."""
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from guest_serial import wait_for
from linux_qt import guest_session, root


def command(guest, text, expected):
    guest.stdin.write((text + "; echo done-$((40+2))-test\n").encode())
    guest.stdin.flush()
    log = wait_for(guest, b"done-42-test").replace(b"\r", b"")
    assert expected in log, (expected, log[-1600:])


def recovery(guest, monitor, work):
    for _ in range(35):
        monitor.sendall(b"sendkey r\n")
        time.sleep(.10)


def run(bios):
    with tempfile.TemporaryDirectory() as tmp:
        image = Path(tmp) / "saved.img"
        payload = Path(tmp) / "payload"
        payload.write_bytes(bytes(range(256)) * 300)
        tool = root / "target/debug/examples/yarix-fs"

        def seed(path):
            if image.exists():
                shutil.copyfile(image, path)
            else:
                subprocess.run([tool, "put", path, payload, "/original"], check=True)

        def boot(rescue=False):
            return guest_session("x86_64", bios=bios, memory=768, seed=seed,
                                 before_boot=recovery if rescue else None)

        def save(guest, work):
            guest.kill()
            guest.wait()
            shutil.copyfile(work / "data.img", image)
            subprocess.run([tool, "fsck", image], check=True)

        with boot() as (guest, _, work):
            command(guest, "echo old >/data/note; snapshot create base; snapshot list", b"base  manual")
            command(guest, "echo new >/data/note; snapshot cat base /data/note", b"\nold\n")
            command(guest, "snapshot restore base /data/original /data/copy; cmp /data/original /data/copy && echo files-$((1+1))-ok", b"files-2-ok")
            command(guest, "snapshot restore base /data/note; cat /data/note", b"\nold\n")
            command(guest, "echo new >/data/note; snapshot retain 2; snapshot list", b"Automatic retention: 2")
            command(guest, "snapshot rollback base --confirm", b"snapshot:")
            save(guest, work)
        with boot(True) as (guest, _, work):
            guest.stdin.write(b"\x03\n")
            command(guest, "snapshot rollback base --confirm; snapshot list", b"pending rollback")
            command(guest, "cat /data/note", b"\nnew\n")
            save(guest, work)
        with boot() as (guest, _, work):
            command(guest, "cat /data/note", b"\nold\n")
            command(guest, "snapshot delete base; snapshot list", b"Automatic retention: 2")
            save(guest, work)
        print("PASS: multi-chunk restore and recovery rollback")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bios", action="store_true")
    run(parser.parse_args().bios)
