"""Open the puzzle from Start and solve, restart and advance it using the guest keyboard."""
import time
from linux_qt import guest_session, screenshot, wait_for


def run(arch):
    with guest_session(arch, mouse=True, memory=768) as (guest, monitor, work):
        def key(name):
            monitor.sendall(f"sendkey {name} 30\n".encode())
            time.sleep(0.1)

        def lights():
            time.sleep(0.2)
            shot = work / "board.ppm"
            shot.unlink(missing_ok=True)
            frame = screenshot(monitor, shot)
            width, height = map(int, shot.read_bytes().split(b"\n", 2)[1].split())
            lit = set()
            for i in range(25):
                # Count bright lettering in the center of each native button.
                x = width // 2 - 181 + (i % 5) * 85
                y = height // 2 - 240 + (i // 5) * 78
                if sum(frame[3 * (row * width + col)] > 120 for row in range(y, y+15)
                       for col in range(x, x+22)) > 30:
                    lit.add(i)
            return lit

        # The software cursor otherwise overlaps the lettering on tile 17.
        for _ in range(4):
            monitor.sendall(b"mouse_move -80 0\n")
            time.sleep(.05)
        key("alt-f1")
        for ch in "lights":
            key(ch)
        key("ret")
        wait_for(guest, b"lightsout: window shown")
        first = {7, 11, 12, 13, 17}
        assert lights() == first
        for _ in range(13):
            key("tab")
        key("spc")
        assert not lights()
        for _ in range(13):
            key("tab")
        key("spc")  # Retry
        assert lights() == first
        key("tab")
        key("spc")  # Next puzzle
        assert lights() == {1, 5, 6, 7, 11, 13, 17, 18, 19, 23}
        print(f"{arch}: solve, retry and next puzzle passed", flush=True)


if __name__ == "__main__":
    for arch in ("aarch64", "x86_64"):
        run(arch)
