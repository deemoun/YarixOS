"""Verify launcher recovery using a temporary image with a diagnostic shortcut."""
import mmap
import re
import shutil
import tempfile
import time
from pathlib import Path

from linux_qt import guest_session, root, wait_for


def main():
    with tempfile.TemporaryDirectory() as temp:
        image = Path(temp) / "system.img"
        build = root / "target/vibeos/debug"
        shutil.copyfile(build / "system.img", image)
        shutil.copyfile(build / "kernel.bin", Path(temp) / "kernel.bin")
        # Keep image offsets unchanged. Only the disposable copy gets this shortcut.
        with image.open("r+b") as file, mmap.mmap(file.fileno(), 0) as data:
            conf = (root / "assets/etc/apps.conf").read_bytes()
            start = data.find(conf)
            assert start >= 0
            old = next(line for line in conf.splitlines() if line.startswith(b"Bash Terminal,"))
            new = b"ZZCrash, counter, /bin/counter --test-crash"
            assert len(new) <= len(old)
            offset = start + conf.index(old)
            data[offset:offset + len(old)] = new.ljust(len(old))

        with guest_session("aarch64", profile=temp, bootargs="wmlog") as (guest, monitor, _):
            def key(name):
                monitor.sendall(f"sendkey {name} 50\n".encode())
                time.sleep(0.25)

            def crash():
                log = wait_for(guest, b"compositor: launched /bin/counter --test-crash",
                               b"reason=panicked", b'"Application stopped"')
                pid = re.search(rb"launched /bin/counter --test-crash \(pid (\d+)\)", log)[1]
                assert b"pid=" + pid + b" reason=panicked" in log
                return pid, b"restart paused" in log

            key("alt-f1")
            key("z")
            key("z")
            key("ret")
            original, limited = crash()
            assert not limited
            time.sleep(0.5)
            key("tab")
            key("ret")
            reopened, limited = crash()
            assert original != reopened and not limited
            time.sleep(0.5)
            key("tab")
            key("ret")
            third, limited = crash()
            assert third != reopened and limited, "third crash must suppress Reopen"
            key("ret")
            print("Reopen and restart limit verified", original, reopened, third)
            key("meta_l-n")
            wait_for(guest, b'"Notification Center" frame')
            key("ctrl-shift-esc")
            wait_for(guest, b'"System Monitor" frame', b"launched /bin/monitor --processes")
            print("Notifications and process manager shortcuts verified")


if __name__ == "__main__":
    main()
