"""Check pointer mapping in maximized Paintbrush on the 1280x800 ARM debug desktop."""
import time
from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def verify():
    with guest_session("aarch64", profile="debug", shared=root / "Shared", mouse=True) as (guest, monitor, work):
        def mouse(command, delay=.08):
            monitor.sendall((command + "\n").encode())
            time.sleep(delay)

        guest.stdin.write(b"w16run --probe /shared/PBRUSH.EXE && echo paint-ok\r")
        guest.stdin.flush()
        wait_for(guest, b"w16run: window shown")
        time.sleep(.8)
        # Double-click the title bar from the initial centered pointer position.
        for _ in range(5):
            mouse("mouse_move 0 -65")
        for _ in range(2):
            mouse("mouse_button 1")
            mouse("mouse_button 0")
        time.sleep(.6)
        for _ in range(5):
            mouse("mouse_move 0 65")
        before = screenshot(monitor, work / "before.ppm")
        assert len(before) == 1280 * 800 * 3

        def pixel(rgb, x, y):
            offset = (1280 * y + x) * 3
            return rgb[offset:offset + 3]

        # A point outside the original 640-wide window is now white paper.
        assert pixel(before, 1040, 400) == bytes([255] * 3)
        mouse("mouse_button 1", .2)
        for _ in range(10):
            mouse("mouse_move 16 0")
        mouse("mouse_button 0", .7)
        after = screenshot(monitor, work / "after.ppm")
        for x in (660, 720, 780):
            assert any(pixel(after, x, y) == bytes(3) and pixel(before, x, y) != bytes(3)
                       for y in range(396, 405)), f"missing brush mark at {x}"
        pos = [800, 400]

        def move(x, y):
            while pos != [x, y]:
                dx = max(-70, min(70, x - pos[0]))
                dy = max(-70, min(70, y - pos[1]))
                mouse(f"mouse_move {dx} {dy}")
                pos[0] += dx
                pos[1] += dy

        def click(x, y, twice=False):
            move(x, y)
            for _ in range(2 if twice else 1):
                mouse("mouse_button 1")
                mouse("mouse_button 0")
            time.sleep(.6 if twice else .2)

        click(640, 18, True)
        click(540, 573)  # red
        click(347, 430)  # ellipse
        move(480, 248)
        mouse("mouse_button 1", .2)
        move(580, 310)
        mouse("mouse_button 0", .3)
        click(347, 261)  # bucket
        click(515, 274)
        move(640, 75)

        def paper(name):
            time.sleep(.5)
            frame = screenshot(monitor, work / (name + ".ppm"))
            return b"".join(frame[(1280*y+426)*3:(1280*y+820)*3] for y in range(203, 433))

        painted = paper("painting")
        assert painted.count(bytes.fromhex("ff0000")) > 1000, "missing red fill"
        for i in range(2):
            click(640, 75, True)
            click(640, 18, True)
            move(640, 75)
            assert paper(f"paint-restored-{i}") == painted, "paint changed during resize"
        mouse("sendkey alt-f4 60", .6)
        mouse("sendkey n 60")
        wait_for(guest, b"paint-ok")
        print("Maximized Paintbrush pointer mapping passed")


if __name__ == "__main__":
    verify()
