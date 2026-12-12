"""Open a real H.264/AAC clip in Files and unmodified Linux DN, then verify seeking and PCM."""
import argparse
from array import array
from pathlib import Path
import re
import subprocess
import tempfile
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def verify(arch, video, dn):
    def seed(disk):
        tool = root / "target/debug/examples/yarix-fs"
        subprocess.run([tool, "mkdir", disk, "/movies"], check=True)
        for source, dest in ((video, "/movies/flower.mp4"), (dn, "/dn")):
            subprocess.run([tool, "put", disk, source, dest], check=True)

    with tempfile.TemporaryDirectory() as work:
        wav = Path(work) / "output.wav"
        with guest_session(arch, seed=seed, audio=wav) as (guest, monitor, tmp):
            def command(text):
                guest.stdin.write((text + "\r").encode())
                guest.stdin.flush()

            def key(name):
                monitor.sendall(f"sendkey {name} 60\n".encode())
                time.sleep(.18)

            def playback(source):
                wait_for(guest, b"Player: playback at ", b" ms")
                first = screenshot(monitor, tmp / (source + "-first.ppm"))
                key("right")
                restart = wait_for(guest, b"Player: playback at ", b" ms")
                positions = re.findall(rb"playback at (\d+) ms", restart)
                if not positions or int(positions[-1]) < 4900:
                    raise RuntimeError(f"{source}: seek did not advance five seconds: {restart[-500:]!r}")
                time.sleep(.4)
                second = screenshot(monitor, tmp / (source + "-seek.ppm"))
                if sum(a != b for a, b in zip(first, second)) < 2000:
                    raise RuntimeError(f"{source}: displayed frames did not change")
                key("left")
                back = wait_for(guest, b"Player: playback at ", b" ms")
                backward = re.findall(rb"playback at (\d+) ms", back)
                if not backward or int(backward[-1]) >= int(positions[-1]) - 1500:
                    raise RuntimeError(f"{source}: backward seek failed: {back[-500:]!r}")
                key("alt-f4")
                print(f"{arch} {source}: rendered, sought to {positions[-1].decode()} ms and back to {backward[-1].decode()} ms", flush=True)

            command("open --explain /data/movies/flower.mp4")
            wait_for(guest, b"handler: Player (libmpv)")
            command("files /data/movies &")
            wait_for(guest, b"files: listed /data/movies")
            time.sleep(.6)
            key("f")
            key("ret")
            playback("Files")
            command("cd /data/movies; terminal /bin/linuxrun /linux/bin/env /data/dn &")
            wait_for(guest, b"terminal: first output painted")
            time.sleep(1)
            for name in ("esc", "esc", "down", "ret"):
                key(name)
            playback("DN")
        # QEMU's WAV driver can leave the RIFF length unset on forced guest shutdown.
        data = wav.read_bytes()
        offset = data.index(b"data") + 8
        samples = array("h", data[offset:])[::2]
        for start in range(0, len(samples) - 4800, 2400):
            block = samples[start:start + 4800]
            crossings = sum(a < 0 <= b for a, b in zip(block, block[1:]))
            if max(block) - min(block) > 500 and 49 <= crossings <= 56:
                print(f"{arch}: captured 523 Hz test audio on guest output")
                return
        raise RuntimeError("missing 523 Hz audio in guest recording")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("aarch64", "x86_64"))
    parser.add_argument("clip", type=Path, help="18s flower clip with the 523 Hz test track")
    parser.add_argument("dn", type=Path)
    args = parser.parse_args()
    verify(args.arch, args.clip, args.dn)
