"""Exercise the bundled Linux DN, including its own player, on a disposable disk."""
import argparse
import array
from pathlib import Path
import re
import tempfile
import time
import wave

from guest_audio import open_capture
from linux_qt import guest_session, wait_for


def verify(arch, folder):
    (folder / "config.conf").write_text(
        'config_version = 2\n[plugins]\nenabled = ["mp3_player"]\n'
        '[plugins.mp3_player]\nplay_on_enter = true\n'
    )
    with wave.open(str(folder / "song.wav"), "wb") as song:
        song.setparams((2, 2, 48000, 0, "NONE", ""))
        song.writeframes(array.array("h", ([4096] * 96 + [-4096] * 96) * 4000))

    capture = folder.parent / "capture.wav"
    with guest_session(arch, shared=folder, audio=capture, memory=1024) as (guest, monitor, _):
        def key(name):
            monitor.sendall(f"sendkey {name} 60\n".encode())
            time.sleep(.25)

        def screen():
            time.sleep(.8)
            key("ctrl-shift-f11")
            return wait_for(guest, b"terminal: end of screen")

        def footer():
            data = screen()
            match = re.search(rb"terminal: row (\d+) \|F1 Help.*F10 Quit", data)
            if not match:
                raise RuntimeError(data[-800:])
            return int(match[1])

        guest.stdin.write(
            b"mkdir -p /data/home/.config/dn; cp /shared/config.conf /data/home/.config/dn/config.conf; "
            b"mkdir /data/music; cd /data/music; cp /shared/song.wav .; terminal /bin/dn &\n"
        )
        guest.stdin.flush()
        wait_for(guest, b"terminal: first output painted")
        time.sleep(2)
        key("esc")
        key("esc")
        normal = footer()
        key("alt-f10")
        large = footer()
        key("alt-f10")
        restored = footer()
        if large <= normal or restored != normal:
            raise RuntimeError(f"DN footer rows {normal}, {large}, {restored}")
        key("down")
        key("ret")
        time.sleep(1)
        data = screen()
        if b"Music Player" not in data or b"Playing" not in data or b"Cannot access file" in data:
            raise RuntimeError(data.decode(errors="replace"))
        monitor.sendall(b"quit\n")
        guest.wait(timeout=10)

    with open_capture(capture) as wav:
        samples = array.array("h", wav.readframes(wav.getnframes()))[::2]
        # Count 500 Hz periods in each 20 ms window, ignoring startup silence.
        matches = 0
        for start in range(0, len(samples) - 959, 960):
            part = samples[start:start + 960]
            rises = sum(a <= 0 < b for a, b in zip(part, part[1:]))
            if max(part) - min(part) > 100 and 9 <= rises <= 11:
                matches += 1
        if matches < 12:
            raise RuntimeError(f"Only {matches} matching tone windows")
    print(f"{arch} DN footer {normal} -> {large} -> {restored}, {matches * 20} ms of 500 Hz audio")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    with tempfile.TemporaryDirectory() as tmp:
        shared = Path(tmp) / "shared"
        shared.mkdir()
        verify(parser.parse_args().arch, shared)
