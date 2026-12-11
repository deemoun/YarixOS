"""Select Classic in Settings, verify the rendered desktop and check the saved preference."""
import argparse
import shutil
import tempfile
from pathlib import Path
import time
from guest_serial import wait_for
from linux_qt import guest_session, screenshot


def run(arch):
    blue = bytes.fromhex("3a6ea5")
    with tempfile.TemporaryDirectory() as storage:
        disk = Path(storage) / "saved.img"
        check_selection(arch, blue, disk)
        with guest_session(arch, seed=lambda path: shutil.copyfile(disk, path)) as (_, monitor, work):
            restored = screenshot(monitor, work / "restored.ppm")
            if restored.count(blue) < len(restored) // 6:
                raise RuntimeError("Classic desktop was not restored at boot")
        print(f"{arch}: verified Classic selection, rendering, persistence and restore at boot")


def check_selection(arch, blue, disk):
    with guest_session(arch, mouse=True) as (guest, monitor, work):
        guest.stdin.write(b"settings --page Appearance &\r")
        guest.stdin.flush()
        path = work / "appearance.ppm"
        for _ in range(30):
            path.unlink(missing_ok=True)
            frame = screenshot(monitor, path)
            pos = frame.find(blue * 16)
            if pos != -1:
                break
            time.sleep(.2)
        else:
            raise RuntimeError("Classic preview did not appear")
        width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())

        def move(dx, dy):
            while dx or dy:
                x = max(-80, min(dx, 80))
                y = max(-80, min(dy, 80))
                monitor.sendall(f"mouse_move {x} {y}\n".encode())
                dx -= x
                dy -= y
                time.sleep(.04)

        move(-width, -height)
        move(pos // 3 % width + 10, pos // 3 // width + 6)
        monitor.sendall(b"mouse_button 1\n")
        time.sleep(.12)
        monitor.sendall(b"mouse_button 0\n")
        for _ in range(30):
            path.unlink(missing_ok=True)
            frame = screenshot(monitor, path)
            if frame.count(blue) > width * height // 8 and frame.count(bytes.fromhex("d4d0c8")) > 10000:
                break
            time.sleep(.2)
        else:
            raise RuntimeError("Classic desktop and gray app surfaces did not appear")
        guest.stdin.write(b"sleep 1; cat /data/etc/desktop.conf\r")
        guest.stdin.flush()
        wait_for(guest, b"theme = classic")
        guest.stdin.write(b"sync && echo classic-disk-ready\r")
        guest.stdin.flush()
        wait_for(guest, b"\nclassic-disk-ready")
        shutil.copyfile(work / "data.img", disk)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    run(parser.parse_args().arch)
