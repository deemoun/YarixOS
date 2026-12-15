"""Original Notepad -> Write -> fresh Notepad, using a disposable guest disk."""
import argparse
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def check(arch):
    with guest_session(arch, profile="debug", shared=root / "Shared", mouse=True) as (guest, mon, work):
        def command(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        def keys(*names):
            for name in names:
                mon.sendall(f"sendkey {name} 60\n".encode())
                time.sleep(.30)

        def launch(app):
            command(f"w16run --probe /shared/{app}.EXE && echo closed-{app}")
            wait_for(guest, b"w16run: window shown")
            time.sleep(.7)

        def discard(app):
            keys("alt-f4")
            wait_for(guest, b"w16run: window shown")
            keys("n")
            wait_for(guest, f"closed-{app}".encode() + (b"\n" if arch == "x86_64" else b"\r\n"))

        def lines(name):
            time.sleep(.55)
            file = work / (name + ".ppm")
            pixels = screenshot(mon, file)
            w, h = map(int, file.read_bytes().split(b"\n", 2)[1].split())
            # Sample the left margin of the centered Write client, below its menu.
            x, y = w // 2 - 300, h // 2 - 257
            return [b"".join(pixels[3*(w*j+x):3*(w*j+x+26)]
                             for j in range(top, top+10)) for top in (y, y+15)]

        launch("NOTEPAD")
        keys(*"hello", "ctrl-a", "ctrl-c")
        discard("NOTEPAD")
        launch("WRITE")
        empty = lines("empty")
        mon.sendall(b"mouse_button 1\n")
        time.sleep(.18)
        mon.sendall(b"mouse_button 0\n")
        time.sleep(.4)
        keys("q")
        assert lines("clicked")[0] != empty[0], "Write lost keyboard focus on click"
        keys("backspace")
        keys("ctrl-v")
        first = lines("pasted")
        assert first[0] != empty[0], "Write did not paint pasted text"
        keys("ret", *"yariz", "backspace", "x", "left", "right")
        both = lines("typed")
        assert all(a != b for a, b in zip(empty, both)), "missing line"
        keys("alt-e", "esc")
        assert both == lines("uncovered"), "text changed after covering the document"
        if arch == "aarch64":
            # The ARM guest starts at 1280x800 with the pointer at the center.
            pos = [640, 400]

            def click(x, y, twice=False):
                while pos != [x, y]:
                    dx = max(-70, min(70, x-pos[0]))
                    dy = max(-70, min(70, y-pos[1]))
                    mon.sendall(f"mouse_move {dx} {dy}\n".encode())
                    pos[0] += dx
                    pos[1] += dy
                    time.sleep(.07)
                for _ in range(2 if twice else 1):
                    mon.sendall(b"mouse_button 1\n")
                    time.sleep(.08)
                    mon.sendall(b"mouse_button 0\n")
                    time.sleep(.08)

            click(865, 96)
            assert lines("minimized") != both
            click(209, 768)
            assert lines("restored") == both
            click(620, 96, True)
            assert lines("maximized") != both
            click(620, 18, True)
            assert lines("normal") == both
        keys("shift-home", "ctrl-c")
        discard("WRITE")
        launch("NOTEPAD")
        keys("ctrl-v", "ctrl-v", "alt-f", "down", "down", "down", "down", "ret")
        wait_for(guest, b"w16run: window shown")
        keys("ret")
        wait_for(guest, b"w16run: awaiting input")
        keys("alt-f4")
        wait_for(guest, b"closed-NOTEPAD")
        command("cat /data/home/NOTE.TXT; echo; echo verified")
        result = wait_for(guest, b"\nverified").replace(b"\r", b"")
        assert b"\nyarixyarix\n" in result, "second Notepad saved the wrong selection"
        print(arch, "Write two-line editing, repaint and clipboard round trip passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=("aarch64", "x86_64"), default="aarch64")
    check(parser.parse_args().arch)
