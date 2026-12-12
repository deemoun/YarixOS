"""Keep YarixAmp playing during pointer capture, then click Pause after exit."""
from array import array
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from linux_qt import guest_session, root, screenshot, wait_for
from yarixamp_mix import amplitude


def check(arch, tmp):
    wav = tmp / "output.wav"

    def seed(disk):
        track = tmp / "music.flac"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                        "sine=frequency=1500:sample_rate=48000:duration=30", track], check=True)
        subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk,
                        track, "/music.flac"], check=True)

    with guest_session(arch, seed=seed, mouse=True, audio=wav, memory=768) as (guest, mon, work):
        def send(command):
            mon.sendall((command + "\n").encode())
            time.sleep(.05)

        def move(x, y):
            while x or y:
                dx, dy = (max(-80, min(80, d)) for d in (x, y))
                send(f"mouse_move {dx} {dy}")
                x, y = x - dx, y - dy

        guest.stdin.write(b"open /data/music.flac\r")
        guest.stdin.flush()
        wait_for(guest, b"yarixamp: window shown")
        time.sleep(1)
        path = work / "amp.ppm"
        pixels = screenshot(mon, path)
        width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
        lcd = pixels.index(bytes.fromhex("080f12") * 452) // 3
        move(-width, -height)
        move(lcd % width - 14 + 175, lcd // width - 14 + 139)
        guest.stdin.write(b"vibestrike; echo closed-$((2+5))\r")
        guest.stdin.flush()
        time.sleep(1.3)
        send("sendkey ret 50")
        time.sleep(1.5)
        move(640, 240)
        data = wav.read_bytes()
        mix = array("h", data[-192000:])[::2]
        assert len(mix) == 48000
        for i in range(0, len(mix), 4800):
            assert amplitude(mix[i:i+4800], 1500) > 700, f"Music interrupted at {i}"
        send("sendkey esc 40")
        time.sleep(.3)
        send("sendkey up 40")
        send("sendkey ret 40")
        wait_for(guest, b"closed-7")
        time.sleep(.8)
        assert amplitude(array("h", wav.read_bytes()[-48000:])[::2], 1500) > 700
        send("mouse_button 1")
        send("mouse_button 0")
        time.sleep(.6)
        size = wav.stat().st_size
        time.sleep(.6)
        assert wav.stat().st_size == size, "Pause click missed after capture"
        print(f"{arch}: continuous music during game and Pause click after exit passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        check(sys.argv[1], Path(directory))
