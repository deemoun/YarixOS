"""Optional desktop checks using original NE applications from a read-only share."""
import argparse
from pathlib import Path
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def run(folder, arch, documents=False):
    apps = ("CLOCK", "WINMINE", "NOTEPAD")
    if documents:
        apps += ("CARDFILE", "PACKAGER")
    for app in apps:
        if not (folder / (app + ".EXE")).is_file():
            raise FileNotFoundError(app + ".EXE")
    with guest_session(arch, profile="debug", shared=folder, mouse=True) as (guest, monitor, work):
        def key(name):
            monitor.sendall(f"sendkey {name} 60\n".encode())
            time.sleep(.35)

        def capture(name):
            path = work / (name + ".ppm")
            pixels = screenshot(monitor, path)
            width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
            rows = [pixels[y * width * 3:(y + 1) * width * 3]
                    for y in range(height // 2 - 80, height // 2 + 80)]
            return b"".join(row[(width // 2 - 160) * 3:(width // 2 + 160) * 3] for row in rows)

        for app in apps:
            guest.stdin.write(f"w16run --probe /shared/{app}.EXE && echo shared-ok\r".encode())
            guest.stdin.flush()
            wait_for(guest, b"w16run: window shown")
            time.sleep(.9)
            first = capture(app)
            if app == "CLOCK":
                time.sleep(2.3)
                second = capture("tick")
                assert first.count(b"\0\0\0") > 500 and first != second, "clock did not tick"
            elif app == "WINMINE":
                assert first.count(b"\0\0\0") > 500, "missing board"
                if arch == "aarch64":
                    # The tablet starts at the center of the desktop inside the board.
                    monitor.sendall(b"mouse_button 1\n")
                    time.sleep(.15)
                    monitor.sendall(b"mouse_button 0\n")
                    time.sleep(.7)
                    assert first != capture("move"), "no response to click"
                    # Move away from the revealed square to the face above the grid.
                    monitor.sendall(b"mouse_move 0 -60\n")
                    time.sleep(.15)
                    monitor.sendall(b"mouse_move 0 -57\n")
                    time.sleep(.25)
                    changed = capture("revealed")
                    monitor.sendall(b"mouse_button 1\n")
                    time.sleep(.2)
                    monitor.sendall(b"mouse_button 0\n")
                    time.sleep(.6)
                    reset = capture("reset")
                    assert changed != reset and reset == first, "face did not reset board"
            elif app in ("CARDFILE", "PACKAGER"):
                # The File popup is above the central crop on larger desktops.
                before = screenshot(monitor, work / f"{app}-before.ppm")
                key("alt-f")
                popup = screenshot(monitor, work / f"{app}-file.ppm")
                # Exclude the desktop clock and require more than a cursor change.
                assert sum(a != b for a, b in zip(before[:len(before)*3//4],
                                                 popup[:len(popup)*3//4])) > 1000, (
                    f"{app} did not open the File menu")
                key("esc")
            else:
                key("a")
                key("ctrl-a")
                key("backspace")
            key("alt-f4")
            # The preceding newline may already have arrived with "window shown".
            wait_for(guest, b"shared-ok" + (b"\n" if arch == "x86_64" else b"\r\n"))
            print(arch, app, "passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--folder", type=Path, default=root / "Shared")
    parser.add_argument("--arch", choices=("aarch64", "x86_64"), default="aarch64")
    parser.add_argument("--documents", action="store_true",
                        help="also check Cardfile and Packager File menus")
    args = parser.parse_args()
    run(args.folder.resolve(), args.arch, args.documents)
