"""Drag a private text copy from Files to the original 3.11 Notepad."""
import sys
import time

from linux_qt import guest_session, wait_for, screenshot, root


def run(arch):
    with guest_session(arch, profile="debug", mouse=True, shared=root / "Shared") as (guest, monitor, tmp):
        def command(line, marker):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()
            return wait_for(guest, marker)

        def key(name):
            monitor.sendall(f"sendkey {name} 70\n".encode())
            time.sleep(.45)

        def move(x, y):
            while x or y:
                dx, dy = max(-75, min(75, x)), max(-75, min(75, y))
                monitor.sendall(f"mouse_move {dx} {dy}\n".encode())
                time.sleep(.045)
                x -= dx
                y -= dy

        command("mkdir /data/drops; echo before > /data/drops/check.txt; "
                "w16run --probe /shared/NOTEPAD.EXE &", b"w16run: awaiting input")
        time.sleep(1)
        key("alt-f10")
        before = screenshot(monitor, tmp / "before.ppm")
        command("files /data/drops &", b"files: listed /data/drops")
        time.sleep(1)
        # Fresh 1280x800 desktop. Drag the first file onto the editor's exposed left edge.
        move(-1400, -900)
        move(440, 195)
        monitor.sendall(b"mouse_button 1\n")
        time.sleep(.2)
        move(-360, 45)
        monitor.sendall(b"mouse_button 0\n")
        time.sleep(1)
        key("alt-f4")
        time.sleep(.6)
        after = screenshot(monitor, tmp / "after.ppm")
        w = int((tmp / "before.ppm").read_bytes().split(b"\n", 2)[1].split()[0])
        def text_ink(frame):
            return sum(frame[i:i+3] == bytes(3) for y in range(64, 82)
                       for i in range((w*y+12)*3, (w*y+65)*3, 3))
        assert text_ink(after) > text_ink(before) + 25, "dropped text did not appear"
        key("ctrl-home")
        key("z")
        key("ctrl-s")
        output = command("cat /data/drops/check.txt; echo end-drop", b"\nend-drop")
        assert b"before" in output.splitlines(), output
        print(arch, "Notepad drop")


if __name__ == "__main__":
    run(sys.argv[1])
