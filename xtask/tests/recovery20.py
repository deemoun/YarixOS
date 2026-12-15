"""Power-cut an isolated desktop and check its session and Editor checkpoint."""
import shutil
import tempfile
import time
from pathlib import Path
from linux_qt import guest_session, wait_for


def key(monitor, name):
    monitor.sendall(f"sendkey {name} 45\n".encode())
    time.sleep(0.18)


def command(guest, line):
    guest.stdin.write((line + "\r").encode())
    guest.stdin.flush()


def test():
    with tempfile.TemporaryDirectory() as tmp:
        disk = Path(tmp) / "checkpoint.img"
        with guest_session("aarch64", profile="debug", bootargs="wmlog") as (guest, monitor, work):
            key(monitor, "ctrl-meta_l-right")
            for k in ["alt-f1", *"editor", "ret"]:
                key(monitor, k)
            wait_for(guest, b"launched /bin/editor", b"Normal focused")
            for k in "draftcheck":
                key(monitor, k)
            time.sleep(6)
            command(guest, "cat /data/AppSettings/drafts-*/*.txt; echo; echo snapshot-end")
            log = wait_for(guest, b"\nsnapshot-end")
            assert b"draftcheck" in log and b"session saved mask=16777473" in log, log
            guest.kill()
            guest.wait()
            shutil.copyfile(work / "data.img", disk)
        boot = bytearray()
        with guest_session("aarch64", profile="debug", bootargs="wmlog",
                           seed=lambda dest: shutil.copyfile(disk, dest), boot_log=boot) as (guest, monitor, _):
            time.sleep(2)
            command(guest, "echo ready-after-cut")
            boot.extend(wait_for(guest, b"\nready-after-cut"))
            assert b"restoring /bin/editor" in boot and b"launched /bin/editor --recover" in boot, boot[-1400:]
            assert b"restored /bin/editor on workspace 2" in boot, boot[-1400:]
            assert "• Untitled".encode() in boot, boot[-1400:]
            key(monitor, "alt-f4")
            time.sleep(0.5)
            key(monitor, "esc")
            command(guest, "cat /data/AppSettings/drafts-*/*.txt; echo; echo survived")
            data = wait_for(guest, b"\nsurvived")
            assert b"draftcheck" in data, data
            print("Session and draft survived abrupt shutdown", flush=True)


if __name__ == "__main__":
    test()
