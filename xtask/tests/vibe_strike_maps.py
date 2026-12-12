"""Switch between all three Vibe Strike maps and verify the ground and HUD."""
import sys
import time
from linux_qt import guest_session, screenshot, wait_for
from vibe_strike import DOT, CROSS


def check(arch):
    with guest_session(arch, memory=768, mouse=True) as (guest, monitor, tmp):
        guest.stdin.write(b"vibestrike; echo maps-$((5+4))\r")
        guest.stdin.flush()
        time.sleep(1.3)
        monitor.sendall(b"sendkey ret 50\n")
        warmth = []
        for i in range(4):
            if i:
                monitor.sendall(b"sendkey tab 50\n")
            time.sleep(1.2)
            path = tmp / f"map-{i}.ppm"
            pixels = screenshot(monitor, path)
            width = int(path.read_bytes().split(b"\n", 2)[1].split()[0])
            assert pixels.count(DOT) == (384 if i == 2 else 320)
            center = pixels.index(CROSS) // 3 + 8 * width
            # The lower center of the scene is warm sand or neutral asphalt.
            samples = [3*(center + y*width+x) for y in range(180, 231, 3)
                       for x in range(-40, 41, 3)]
            warmth.append(sum(pixels[j]-pixels[j+2] for j in samples)/len(samples))
        assert min(warmth[0], warmth[3]) > warmth[1] + 15, warmth
        def after_key(key):
            monitor.sendall(f"sendkey {key} 50\n".encode())
            time.sleep(0.5)
            return screenshot(monitor, tmp / f"{key}-{time.monotonic_ns()}.ppm")

        def menu(pixels):
            # Exclude the desktop clock and decorations outside the game.
            mid = len(pixels) // (6 * width)
            return b"".join(pixels[3*(y*width+width//2-435):3*(y*width+width//2+435)]
                            for y in range(mid-245, mid+245))

        paused = after_key("p")
        assert paused.count(bytes.fromhex("19201e")) > 300_000
        assert menu(after_key("w")) == menu(paused)
        limited = after_key("f")
        assert menu(limited) != menu(paused) and limited.count(bytes.fromhex("19201e")) > 300_000
        assert menu(after_key("f")) == menu(paused)
        assert after_key("p").count(DOT) == 320
        after_key("esc")
        after_key("up")
        monitor.sendall(b"sendkey ret 50\n")
        wait_for(guest, b"maps-9")
        print(f"{arch}: Red Gorge / Block 17 / Freight Hall / Red Gorge passed")


if __name__ == "__main__":
    check(sys.argv[1])
