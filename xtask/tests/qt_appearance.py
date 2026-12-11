"""Exercise live theme changes with FeatherPad and Gemini Commander open."""
import argparse
import time

from guest_serial import wait_for
from linux_qt import guest_session, screenshot


def run(arch):
    with guest_session(arch, mouse=True, memory=768) as (guest, monitor, work):
        path = work / "theme.ppm"

        def command(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        def key(name):
            monitor.sendall(f"sendkey {name} 100\n".encode())
            time.sleep(.45)

        def frame():
            path.unlink(missing_ok=True)
            data = screenshot(monitor, path)
            width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
            return width, height, data

        def move(dx, dy):
            while dx or dy:
                x, y = max(-80, min(dx, 80)), max(-80, min(dy, 80))
                monitor.sendall(f"mouse_move {x} {y}\n".encode())
                dx -= x
                dy -= y
                time.sleep(.035)

        tile = None

        def select(relative_x):
            nonlocal tile
            command("settings --page Appearance &")
            wait_for(guest, b"settings: window shown")
            for _ in range(20):
                width, height, pixels = frame()
                if tile is not None:
                    break
                pos = pixels.find(bytes.fromhex("3a6ea5") * 16)
                if pos >= 0:
                    tile = (pos // 3 % width, pos // 3 // width)
                    break
                time.sleep(.2)
            else:
                raise RuntimeError("Classic preview missing")
            move(-width, -height)
            move(tile[0] + relative_x, tile[1] + 6)
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.1)
            monitor.sendall(b"mouse_button 0\n")
            time.sleep(.8)
            key("alt-f4")

        command("open /Applications/GeminiCommander.app")
        time.sleep(1.5)
        key("alt-f10")
        command("echo appearance-test > /data/appearance.txt")
        command("/Applications/FeatherPad.app/bin/featherpad /data/appearance.txt &")
        wait_for(guest, b"propagateSizeHints")
        key("alt-f10")

        def check(label, color, present=True):
            width, _, data = frame()
            interior = b"".join(data[3*(width*y+width//3):3*(width*y+2*width//3)]
                                for y in range(90, 680))
            count = interior.count(bytes.fromhex(color))
            if (count >= 1000) != present:
                raise RuntimeError(f"{arch} {label}: unexpected count for {color}: {count} pixels")

        select(10)
        check("FeatherPad Classic", "d4d0c8")
        width, height, feather = frame()
        key("alt-tab")
        check("Gemini Classic", "d4d0c8")
        _, _, gemini = frame()
        if feather[width*75*3:width*500*3] == gemini[width*75*3:width*500*3]:
            raise RuntimeError("Window switch did not expose the other app")
        select(-165)
        check("Gemini Dark", "192836")
        key("alt-tab")
        check("FeatherPad Dark", "192836")
        select(-345)
        command("cat /data/etc/desktop.conf")
        wait_for(guest, b"theme = light")
        check("FeatherPad Light", "192836", present=False)
        key("alt-tab")
        check("Gemini Light", "192836", present=False)
        print(f"{arch}: FeatherPad and Gemini repainted in Classic, Dark and Light without restarting")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    run(parser.parse_args().arch)
