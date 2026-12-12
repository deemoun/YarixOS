"""Check camera changes against a stationary exploration view."""
import sys
import time
from linux_qt import guest_session, screenshot
from vibe_strike import CROSS


def check(arch):
    with guest_session(arch, memory=768, mouse=True) as (guest, monitor, tmp):
        guest.stdin.write(b"vibestrike\r")
        guest.stdin.flush()
        time.sleep(1.4)
        for key in ("down", "right", "up", "ret"):
            monitor.sendall(f"sendkey {key} 50\n".encode())
            time.sleep(.15)

        def scene(cmd):
            monitor.sendall((cmd + "\n").encode())
            time.sleep(.55)
            path = tmp / f"view-{time.monotonic_ns()}.ppm"
            pixels = screenshot(monitor, path)
            width = int(path.read_bytes().split(b"\n", 2)[1].split()[0])
            center = pixels.index(CROSS) // 3 + 8 * width
            return b"".join(pixels[3*(center+y*width-320):3*(center+y*width+320)]
                            for y in range(-180, 180))

        standing = scene("mouse_button 0")
        zoom = scene("mouse_button 2")
        assert zoom != standing
        assert scene("mouse_button 0") == standing
        crouch = scene("sendkey ctrl 1100")
        assert crouch != standing and crouch != zoom
        time.sleep(.8)
        assert scene("mouse_button 0") == standing
        assert scene("sendkey c 1100") == crouch
        print(f"{arch}: right click zoom, Ctrl/C crouch and camera recovery passed")


if __name__ == "__main__":
    check(sys.argv[1])
