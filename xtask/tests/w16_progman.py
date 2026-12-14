"""Run local English 3.11 Program Manager and Notepad on a disposable desktop."""
import argparse
from pathlib import Path
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def run(folder, arch):
    for name in ("PROGMAN.EXE", "NOTEPAD.EXE"):
        if not (folder / name).is_file():
            raise FileNotFoundError(folder / name)
    with guest_session(arch, profile="debug", shared=folder, mouse=True) as (guest, monitor, work):
        def key(name):
            monitor.sendall(f"sendkey {name} 60\n".encode())
            time.sleep(.35)

        def capture(name):
            time.sleep(.8)
            return screenshot(monitor, work / (name + ".ppm"))

        def confirm_run(name):
            key("ret")
            wait_for(guest, b"w16run: starting NOTEPAD.EXE", b"w16run: window shown")
            assert capture(name).count(b"\xff\xff\xff") > 190_000, "missing blank document"
            key("alt-f4")
            assert capture(name + "-closed").count(b"\xff\xff\xff") < 185_000

        guest.stdin.write(b"w16run --probe /shared/PROGMAN.EXE && echo progman-done\r")
        guest.stdin.flush()
        wait_for(guest, b"w16run: window shown")
        assert capture("programs").count(b"\xff\xff\xff") > 30_000
        for k in ("alt-f", "down", "ret"):
            key(k)
        wait_for(guest, b"w16run: window shown")
        time.sleep(.5)
        for k in (*"notepad", "dot", *"exe"):
            key(k)
        confirm_run("typed")

        if arch == "aarch64":
            # Tablet starts at screen center. Select the first shortcut at 100%.
            for dx, dy in [(-75, -65)] * 3 + [(-23, 5)]:
                monitor.sendall(f"mouse_move {dx} {dy}\n".encode())
                time.sleep(.12)
            for _ in range(2):
                monitor.sendall(b"mouse_button 1\n")
                time.sleep(.1)
                monitor.sendall(b"mouse_button 0\n")
                time.sleep(.1)
            wait_for(guest, b"w16run: window shown")
            time.sleep(.6)
            confirm_run("shortcut")

        for choice in ("esc", "ret"):
            key("alt-f4")
            wait_for(guest, b"w16run: window shown")
            time.sleep(.5)
            key(choice)
        wait_for(guest, b"progman-done")
        print(arch, "Program Manager passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--folder", type=Path, default=root / "Shared")
    parser.add_argument("--arch", choices=("aarch64", "x86_64"), default="aarch64")
    args = parser.parse_args()
    run(args.folder.resolve(), args.arch)
