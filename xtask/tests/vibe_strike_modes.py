"""Exercise menu clicks, Deathmatch respawn, exploration and saved choices."""
import sys
import time
from linux_qt import guest_session, screenshot, wait_for
from vibe_strike import DOT, CROSS


def check(arch):
    with guest_session(arch, memory=768, mouse=True) as (guest, monitor, tmp):
        def keys(sequence):
            for key in sequence.split():
                monitor.sendall(f"sendkey {key} 50\n".encode())
                time.sleep(.15)

        def frame():
            time.sleep(.45)
            return screenshot(monitor, tmp / f"{time.monotonic_ns()}.ppm")

        def launch():
            guest.stdin.write(b"vibestrike; echo closed-$((4+5))\r")
            guest.stdin.flush()
            time.sleep(1.3)
            assert frame().count(bytes.fromhex("19201e")) > 300000

        def quit_match():
            keys("esc up ret")
            wait_for(guest, b"closed-9")

        launch()
        # Anchor to the actual highlighted Start row, then click Start with the default mode.
        path = tmp / "setup.ppm"
        pixels = screenshot(monitor, path)
        width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
        pos = pixels.index(bytes.fromhex("56624c") * 300) // 3

        def move(dx, dy):
            while dx or dy:
                x, y = (max(-80, min(80, d)) for d in (dx, dy))
                monitor.sendall(f"mouse_move {x} {y}\n".encode())
                time.sleep(.04)
                dx, dy = dx - x, dy - y

        def click():
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.12)
            monitor.sendall(b"mouse_button 0\n")
            time.sleep(.2)

        move(-width, -height)
        move(pos % width + 75, pos // width + 18)
        click()
        assert frame().count(DOT) == 320
        monitor.sendall(b"mouse_button 1\n")
        time.sleep(.15)
        monitor.sendall(b"mouse_button 0\n")
        assert frame().count(DOT) == 256
        time.sleep(3.6)
        assert frame().count(DOT) == 320
        keys("esc down right down left down left down right down right down down ret")
        pixels = frame()
        assert CROSS in pixels and DOT not in pixels
        assert pixels.count(bytes.fromhex("19201e")) >= 3500
        quit_match()
        launch()
        keys("ret")
        pixels = frame()
        assert CROSS in pixels and pixels.count(DOT) == 384
        assert pixels.count(bytes.fromhex("19201e")) >= 3500
        quit_match()
        print(f"{arch}: Deathmatch respawn, exploration, overlay and persistence passed")


if __name__ == "__main__":
    check(sys.argv[1])
