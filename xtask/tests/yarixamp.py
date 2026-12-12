"""Play FLAC, save the default MP3 and play it back on a disposable guest disk."""
from array import array
from pathlib import Path
import json
import subprocess
import sys
import tempfile
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def run(arch, tmp):
    source = tmp / "track.flac"
    wav = tmp / "capture.wav"
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                    "sine=frequency=63:duration=7", source], check=True)

    tagged = tmp / "lossless.m4a"
    tags = {"title": "Проверка", "artist": "Test", "album": "Tracks",
            "track": "2/5", "disc": "1/2", "lyrics": "Первая строка"}
    picture = tmp / "cover.jpg"
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                    "color=blue:size=64x64", "-frames:v", "1", picture], check=True)
    subprocess.run(["ffmpeg", "-loglevel", "error", "-i", source, "-i", picture,
                    "-map", "0:a", "-map", "1:v", "-c:v", "copy",
                    "-disposition:v", "attached_pic", "-c:a", "alac",
                    *[arg for k, v in tags.items() for arg in ("-metadata", f"{k}={v}")],
                    tagged], check=True)

    def seed(disk):
        subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk,
                        tagged, "/lossless.m4a"], check=True)
        subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk,
                        source, "/track.flac"], check=True)

    with guest_session(arch, seed=seed, audio=wav, mouse=True) as (guest, monitor, work):
        def command(text):
            guest.stdin.write((text + "\r").encode())
            guest.stdin.flush()

        def move(dx, dy):
            while dx or dy:
                x = max(-80, min(dx, 80))
                y = max(-80, min(dy, 80))
                monitor.sendall(f"mouse_move {x} {y}\n".encode())
                dx -= x
                dy -= y
                time.sleep(.025)

        command("audiocodec /data/lossless.m4a 320 > /data/t.mp3 && sync && echo tagged-ok")
        wait_for(guest, b"\ntagged-ok")
        export = tmp / "export.mp3"
        subprocess.run([root / "target/debug/examples/yarix-fs", "get", work / "data.img",
                        "/t.mp3", export], check=True)
        report = json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-show_entries", "stream=codec_name,bit_rate:format_tags",
            "-of", "json", export]))
        if not tags.items() <= report["format"]["tags"].items():
            raise RuntimeError("Lost ALAC metadata during conversion")
        if not any(s["codec_name"] == "mp3" and s["bit_rate"] == "320000"
                   for s in report["streams"]):
            raise RuntimeError("Expected a 320 kbps MP3 stream")

        def cover(path):
            return subprocess.check_output(["ffmpeg", "-v", "error", "-i", path,
                                            "-map", "0:v:0", "-c", "copy", "-f", "image2pipe", "-"])

        if cover(tagged) != cover(export):
            raise RuntimeError("Embedded cover changed during conversion")
        print(f"{arch}: ALAC tags and cover art preserved", flush=True)
        command("open /data/track.flac")
        wait_for(guest, b"yarixamp: window shown")
        time.sleep(1)
        path = work / "amp.ppm"
        pixels = screenshot(monitor, path)
        width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
        # The first LCD row starts 14 pixels from both edges.
        start = pixels.index(bytes.fromhex("080f12") * 452) // 3
        left, top = start % width - 14, start // width - 14
        move(-width, -height)
        def click():
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.09)
            monitor.sendall(b"mouse_button 0\n")
            time.sleep(.14)

        def peak():
            # Ignore the recording header and any partly buffered device frames.
            data = wav.read_bytes()[-32768:]
            return max(map(abs, array("h", data)), default=0)

        move(left + 265, top + 185)
        flat = peak()
        click()
        move(0, 68)  # Second preset (Rock), boosting 63 Hz by 5 dB.
        click()
        time.sleep(.55)
        rock = peak()
        move(-110, -68)
        click()  # Bypass without resetting the sliders.
        time.sleep(.55)
        bypass = peak()
        if flat < 500 or not 1.5 < rock / flat < 2.2 or not .95 < bypass / flat < 1.05:
            raise RuntimeError(f"Unexpected audio levels: {flat=} {rock=} {bypass=}")
        print(f"{arch}: measured EQ peaks {flat=} {rock=} {bypass=}", flush=True)
        move(241, 315)
        click()
        time.sleep(1)
        monitor.sendall(b"sendkey ret 60\n")
        # 292 MPEG-1 frames of 1152 samples, 960 bytes each at 320 kbps.
        for _ in range(30):
            time.sleep(.5)
            command("ls -l /data/home")
            listing = wait_for(guest, b"$ ")
            if b"280320" in listing and b"track-320.mp3" in listing:
                break
        else:
            raise RuntimeError(f"Missing 320 kbps output: {listing[-500:]!r}")
        monitor.sendall(b"sendkey alt-f4 60\n")
        time.sleep(.6)
        offset = wav.stat().st_size
        command("open /data/home/track-320.mp3")
        wait_for(guest, b"yarixamp: window shown")
        time.sleep(2)
    recording = wav.read_bytes()
    for part in (recording[recording.index(b"data") + 8:offset], recording[offset:]):
        samples = array("h", part)[::2]
        if not any(abs(s) > 500 for s in samples):
            raise RuntimeError("Silent guest playback")
    print(f"{arch}: FLAC playback, default MP3 conversion and MP3 playback passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(sys.argv[1], Path(folder))
