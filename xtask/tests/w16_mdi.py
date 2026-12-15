"""Exercise independent File Manager panes with the original 3.11 executable."""
import argparse
from pathlib import Path
import shutil
import tempfile
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def verify(arch, share):
    (share / "Folder").mkdir()
    (share / "Folder/Entry.txt").write_text("test")
    shutil.copy(root / "Shared/WINFILE.EXE", share)
    shutil.copy(root / "Shared/NOTEPAD.EXE", share / "Folder")
    with guest_session(arch, profile="debug", shared=share) as (guest, mon, tmp):
        guest.stdin.write(b"w16run --probe /shared/WINFILE.EXE && echo mdi-ok\r")
        guest.stdin.flush()
        wait_for(guest, b"w16run: window shown")
        time.sleep(1)

        def key(name):
            mon.sendall(f"sendkey {name} 60\n".encode())
            time.sleep(.7)

        def frame(name):
            path = tmp / (name + ".ppm")
            rgb = screenshot(mon, path)
            w, h = map(int, path.read_bytes().split(b"\n", 2)[1].split())
            return b"".join(rgb[(w*y+w//2-300)*3:(w*y+w//2+300)*3]
                            for y in range(h//2-200,h//2+150))

        initial = frame("root")
        key("ctrl-n")
        cascade = frame("cascade")
        assert initial != cascade, "New Window"
        key("shift-f4")
        tiled = frame("tile")
        assert tiled != cascade, "Tile vertically"
        key("ret")
        folder = frame("folder")
        assert folder != tiled, "open directory in second pane"
        key("ctrl-f6")
        assert frame("switch") != folder, "switch to first pane"
        key("ctrl-f6")
        assert frame("back") == folder, "restore second pane"
        key("ctrl-f4")
        assert frame("close") == initial, "first pane was changed"
        key("down")
        selected = frame("exe")
        key("alt-ret")
        assert frame("properties") != selected, "properties"
        key("ret")
        assert frame("dismiss") == selected, "dismiss properties"
        key("home")
        key("ret")
        key("down")
        key("ret")
        wait_for(guest, b"w16run: awaiting input")
        key("alt-f4")
        key("home")
        key("ret")
        wait_for(guest, b"editor: window shown")
        key("alt-f4")
        key("alt-f4")
        key("ret")
        wait_for(guest, b"\nmdi-ok")
        print(arch, "File Manager pane navigation and properties passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=("aarch64", "x86_64"), default="aarch64")
    with tempfile.TemporaryDirectory() as directory:
        verify(parser.parse_args().arch, Path(directory))
