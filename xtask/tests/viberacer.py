"""Check the small3dlib port through actual guest window and keyboard events."""
import sys
import time

from linux_qt import guest_session, screenshot, wait_for


def check(arch):
    with guest_session(arch, memory=768) as (guest, monitor, tmp):
        def frame(name, key=None):
            if key:
                monitor.sendall(f"sendkey {key}\n".encode())
            time.sleep(1)
            path = tmp / f"{name}.ppm"
            pixels = screenshot(monitor, path)
            width = int(path.read_bytes().split(b"\n", 2)[1].split()[0])
            assert pixels.count(bytes.fromhex("ff418c")) > 100, "Missing 3D road"
            return pixels, width

        guest.stdin.write(b"viberacer; echo racer-$((3+4))\r")
        guest.stdin.flush()
        body = bytes.fromhex("ffad23")
        first, width = frame("start")
        assert first.count(body) > 100
        moved, _ = frame("steer", "d 320")
        assert moved.index(body)//3 % width > first.index(body)//3 % width + 20
        paused, _ = frame("pause", "spc")
        still, _ = frame("still")
        rail = bytes.fromhex("ff418c")
        assert paused.count(rail) == still.count(rail)
        assert paused.count(b"\xff\xff\xff") > moved.count(b"\xff\xff\xff") + 500
        full, _ = frame("full", "f11")
        assert full.count(rail) > paused.count(rail) * 1.3
        frame("resume", "spc")
        monitor.sendall(b"sendkey esc\n")
        wait_for(guest, b"racer-7")
        print(f"{arch}: small3dlib render, steering, pause, fullscreen and exit passed")


if __name__ == "__main__":
    check(sys.argv[1])
