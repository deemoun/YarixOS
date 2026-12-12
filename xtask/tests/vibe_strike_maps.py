"""Switch between both Vibe Strike maps and verify the ground and HUD."""
import sys
import time
from linux_qt import guest_session, screenshot, wait_for
from vibe_strike import DOT, CROSS


def check(arch):
    with guest_session(arch, memory=768, mouse=True) as (guest, monitor, tmp):
        guest.stdin.write(b"vibestrike; echo maps-$((5+4))\r")
        guest.stdin.flush()
        warmth = []
        for i in range(3):
            if i:
                monitor.sendall(b"sendkey tab 50\n")
            time.sleep(1.2)
            path = tmp / f"map-{i}.ppm"
            pixels = screenshot(monitor, path)
            width = int(path.read_bytes().split(b"\n", 2)[1].split()[0])
            assert pixels.count(DOT) == 320
            center = pixels.index(CROSS) // 3 + 8 * width
            # The lower center of the scene is warm sand or neutral asphalt.
            samples = [3*(center + y*width+x) for y in range(180, 231, 3)
                       for x in range(-40, 41, 3)]
            warmth.append(sum(pixels[j]-pixels[j+2] for j in samples)/len(samples))
        assert min(warmth[0], warmth[2]) > warmth[1] + 15, warmth
        monitor.sendall(b"sendkey esc\n")
        wait_for(guest, b"maps-9")
        print(f"{arch}: Red Gorge / Block 17 / Red Gorge passed")


if __name__ == "__main__":
    check(sys.argv[1])
