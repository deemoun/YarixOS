"""Open the native Player bundle and exercise its sample and file picker in a guest."""
from array import array
import os
import re
import select
import sys
import tempfile
import time
from pathlib import Path

from guest_serial import wait_for
from linux_qt import guest_session, screenshot


def run(arch):
    with tempfile.TemporaryDirectory() as tmp:
        wav = Path(tmp) / "audio.wav"
        with guest_session(arch, audio=wav, mouse=True) as (guest, monitor, work):
            exercise(arch, guest, monitor, work)
        recording = wav.read_bytes()
        samples = array("h", recording[recording.index(b"data") + 8:])[::2]
        if not any(abs(sample) > 500 for sample in samples):
            raise RuntimeError("Sample playback produced silent audio")
        print(f"{arch}: captured non-silent guest audio", flush=True)


def exercise(arch, guest, monitor, work):
    def key(name):
        monitor.sendall(f"sendkey {name} 45\n".encode())
        time.sleep(.12)

    def playback_position():
        data = bytearray()
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            if select.select([guest.stdout], [], [], 1)[0]:
                chunk = os.read(guest.stdout.fileno(), 4096)
                if not chunk:
                    break
                data.extend(chunk)
                match = re.search(rb"Player: playback at (\d+) ms", data)
                if match:
                    return int(match[1])
        raise RuntimeError(f"Missing playback position: {data[-500:]!r}")

    def check_transport():
        path = work / "playing.ppm"
        pixels = screenshot(monitor, path)
        width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
        start = pixels.index(bytes.fromhex("182634") * 640) // 3
        left, top = start % width, start // width
        icon = bytes.fromhex("e5edf2")
        def icon_pixel(frame):
            offset = 3 * ((top + 16) * width + left + 20)
            return frame[offset:offset + 3]
        if icon_pixel(pixels) == icon:
            raise RuntimeError("Expected the pause icon during playback")

        def move(dx, dy):
            while dx or dy:
                x = max(-80, min(dx, 80))
                y = max(-80, min(dy, 80))
                monitor.sendall(f"mouse_move {x} {y}\n".encode())
                dx -= x
                dy -= y
                time.sleep(.025)

        def click():
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.12)
            monitor.sendall(b"mouse_button 0\n")
            time.sleep(.2)

        move(-width, -height)
        move(left + 20, top + 16)
        click()
        move(40, 0)  # Uncover the icon before sampling its pixels.
        for attempt in range(15):
            paused = screenshot(monitor, work / f"paused-{attempt}.ppm")
            if icon_pixel(paused) == icon:
                break
            time.sleep(.1)
        else:
            raise RuntimeError("Expected the play icon after pausing")
        # Sample duration is 18 seconds. Seek to the middle of the visible track.
        color = bytes.fromhex("738190")
        track = paused[3*((top+16)*width+left):3*((top+16)*width+left+640)]
        end = track.rfind(color) // 3
        midpoint = (40 + end) // 2
        move(midpoint - 60, 0)
        click()
        pos = playback_position()
        if not 8000 <= pos <= 10000:
            raise RuntimeError(f"Midpoint click sought to {pos} ms")
        move(0, -80)
        def enter_fullscreen():
            for _ in range(2):
                monitor.sendall(b"mouse_button 1\n")
                time.sleep(.045)
                monitor.sendall(b"mouse_button 0\n")
                time.sleep(.055)
        def inspect(full):
            expected_width = width if full else 640
            for attempt in range(24):
                frame = screenshot(monitor, work / f"size-{full}-{attempt}.ppm")
                stripe = bytes.fromhex("182634") * expected_width
                offset = frame.find(stripe)
                if offset >= 0:
                    x, y = (offset // 3) % width, (offset // 3) // width
                    if (x, y) == ((0, height - 32) if full else (left, top)):
                        break
                time.sleep(.1)
            else:
                raise RuntimeError(f"Missing expected fullscreen={full} geometry")
            # Read the actual 3x5 framebuffer digits at the bar's right edge.
            symbols = {"0":"75557", "1":"26227", "8":"75757", "9":"75717",
                       ":":"02020", "/":"11244", " ":"00000"}
            expected = f"0:{pos // 1000:02d} / 0:18"
            start = x + expected_width - 12 - len(expected)*8
            for i, character in enumerate(expected):
                rows = []
                for line in range(5):
                    mask = 0
                    for col in range(3):
                        off = 3*((y+11+line*2)*width + start+i*8+col*2)
                        mask = mask*2 + (frame[off:off+3] == icon)
                    rows.append(str(mask))
                if "".join(rows) != symbols[character]:
                    raise RuntimeError(f"Clock mismatch for {character} in {expected}: {rows}")
        enter_fullscreen()
        inspect(True)
        key("esc")
        inspect(False)
        print(f"{arch}: verified window restore and visible clock at {pos} ms of 18 s", flush=True)

    for source in ("sample", "file picker"):
        guest.stdin.write(b"open /Applications/Player.app\r" if source == "sample" else b"player\r")
        guest.stdin.flush()
        wait_for(guest, b"window shown")
        time.sleep(.4)
        key("tab")
        if source == "sample":
            key("tab")
        key("ret")
        if source == "file picker":
            # Move from the focused directory listing to the path field.
            for _ in range(3):
                key("shift-tab")
            key("ctrl-a")
            for char in "/examples/media/flower.mp4":
                key({"/": "slash", ".": "dot"}.get(char, char))
            key("ret")
        playback_position()
        key("right")
        pos = playback_position()
        if pos < 4900:
            raise RuntimeError(f"Seek failed from {source}: {pos} ms")
        if source == "sample":
            check_transport()
        key("alt-f4")
        print(f"{arch} {source}: played and sought to {pos} ms", flush=True)


if __name__ == "__main__":
    run(sys.argv[1])
