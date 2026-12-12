"""Drag a file from Files to FeatherPad and verify the editor writes to that file."""
import sys
import time

from linux_qt import guest_session, wait_for


def run(arch):
    with guest_session(arch, memory=1024, mouse=True) as (guest, monitor, _):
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
                "/Applications/FeatherPad.app/bin/featherpad &", b"propagateSizeHints")
        time.sleep(1)
        key("alt-f10")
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
        key("ctrl-home")
        key("z")
        key("ctrl-s")
        time.sleep(.7)
        output = command("cat /data/drops/check.txt; echo end-drop", b"\nend-drop")
        assert b"zbefore" in output.splitlines(), output
        print(f"{arch}: opened a Files drop in FeatherPad and saved to the original path")


if __name__ == "__main__":
    run(sys.argv[1])
