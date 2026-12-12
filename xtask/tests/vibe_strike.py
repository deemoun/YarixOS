"""Exercise mouse capture, fullscreen and both feedback sounds in a real guest."""
import argparse
from array import array
from pathlib import Path
import tempfile
import time

from linux_qt import guest_session, screenshot, wait_for

DOT = bytes.fromhex("ffa34d")
CROSS = bytes.fromhex("97ffd1")


def check(arch, directory):
    wav = directory / "output.wav"
    with guest_session(arch, bios=True, memory=768, mouse=True, audio=wav) as (guest, monitor, _):
        def event(command):
            monitor.sendall((command + "\n").encode())
            time.sleep(0.05)

        def frame():
            path = directory / "frame.ppm"
            path.unlink(missing_ok=True)
            pixels = screenshot(monitor, path)
            width = int(path.read_bytes().split(b"\n", 2)[1].split()[0])
            return pixels, width

        def fire():
            event("mouse_button 1")
            event("mouse_button 0")
            time.sleep(0.5)

        guest.stdin.write(b"vibestrike; echo closed-$((2+5))\n")
        guest.stdin.flush()
        time.sleep(1.3)
        for key in ("down", "left", "up", "ret"):  # Elimination
            event(f"sendkey {key} 40")
            time.sleep(.08)
        for _ in range(25):
            time.sleep(0.3)
            pixels, width = frame()
            if pixels.count(DOT) == 320:
                break
        else:
            raise AssertionError("Game did not draw five enemy indicators")

        time.sleep(0.45)  # Record the music before any shots.
        fire()
        original, _ = frame()
        assert original.count(DOT) == 256, "First shot should remove one mutant"
        center = original.index(CROSS) // 3
        # Sample the far wall above the enemies and below the skyline.
        offset = 3 * (center - 20 * width - 180)
        wall = original[offset:offset + 1080]
        for _ in range(12):
            event("mouse_move 65 0")
        time.sleep(0.35)
        behind, _ = frame()
        assert behind.index(CROSS) // 3 == center
        assert behind[offset:offset + 1080] != wall, "Half turn did not change the scene"
        for _ in range(12):
            event("mouse_move 65 0")
        event("mouse_move 13 0")
        time.sleep(0.35)
        turned, _ = frame()
        returned = turned[offset:offset + 1080]
        assert sum(abs(a-b) for a,b in zip(returned,wall)) < sum(abs(a-b) for a,b in zip(behind[offset:offset+1080],wall)), "Full turn did not return toward the starting view"
        assert turned.index(CROSS) // 3 == center

        event("mouse_move 0 85")
        time.sleep(0.35)
        fire()
        missed, _ = frame()
        assert missed.count(DOT) == 256
        def sky_pixels(image):
            # Sample blue sky in the center strip, avoiding desktop decorations.
            return sum(image[k+2] > image[k]+24 and image[k+2] > 160
                       for k in range(3*(center-260*width), 3*center, 3*width))
        assert sky_pixels(missed) < sky_pixels(turned), "Moving the mouse down must look toward the floor"
        event("sendkey f11")
        time.sleep(1)
        full, width = frame()
        height = len(full) // (3 * width)
        xhair = full.index(CROSS) // 3
        assert abs(xhair % width - width//2) < 5 and abs(xhair//width - height//2) < 35
        assert full.count(DOT) == 256
        assert full.index(DOT)//3//width == height-15, "HUD must reach the native framebuffer edge"
        event("sendkey f11")
        time.sleep(1)
        assert frame()[0].count(DOT) == 256
        event("sendkey esc 40")
        time.sleep(.3)
        event("sendkey up 40")
        event("sendkey ret 40")
        wait_for(guest, b"closed-7")
        event("quit")

    data = wav.read_bytes()
    mono = array("h", data[data.index(b"data") + 8:])[::2]
    # At 48 kHz, five milliseconds of the 990 Hz hit cue has ~10 zero crossings.
    crossings = []
    for i in range(0, len(mono)-240, 240):
        chunk = mono[i:i+240]
        if max(map(abs, chunk)) > 40:
            crossings.append(sum((a < 0) != (b < 0) for a,b in zip(chunk, chunk[1:])))
    assert sum(n <= 6 for n in crossings) >= 25, "Background melody missing"
    tones = [i for i,n in enumerate(crossings) if 8 <= n <= 12]
    assert len(tones) >= 5
    assert max(crossings[:tones[0]]) > 75 and max(crossings[tones[-1]+1:]) > 75
    print(f"{arch}: hit, full turn, pitch, miss, fullscreen, audio and exit passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    with tempfile.TemporaryDirectory() as tmp:
        check(parser.parse_args().arch, Path(tmp))
