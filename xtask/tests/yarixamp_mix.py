"""Exercise overlapping players and check the captured waveform, including pause."""
from array import array
from pathlib import Path
import math
import subprocess
import sys
import tempfile
import time

from guest_serial import root, wait_for
from linux_qt import guest_session


def amplitude(block, hz):
    step = 2 * math.pi * hz / 48000
    real = sum(v * math.cos(step * i) for i, v in enumerate(block))
    imag = sum(v * math.sin(step * i) for i, v in enumerate(block))
    return 2 * math.hypot(real, imag) / len(block)


def verify(arch, tmp):
    def seed(disk):
        for hz in (500, 1500):
            track = tmp / f"{hz}.flac"
            subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                            f"sine=frequency={hz}:sample_rate=48000:duration=15", track], check=True)
            subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk,
                            track, f"/{track.name}"], check=True)

    capture = tmp / "mix.wav"
    with guest_session(arch, seed=seed, audio=capture) as (guest, monitor, work):
        for hz in (500, 1500):
            guest.stdin.write(f"open /data/{hz}.flac\r".encode())
            guest.stdin.flush()
            wait_for(guest, b"yarixamp: window shown")
            time.sleep(2)
        # The most recently opened window owns keyboard focus.
        offset = capture.stat().st_size
        monitor.sendall(b"sendkey spc 60\n")
        time.sleep(1.6)

    data = capture.read_bytes()
    # Use the second before the key and the last half second after pause.
    # WAV flushing can lag device playback, so do not sample the transition.
    overlap = array("h", data[offset - 192000:offset])[::2]
    paused = array("h", data[-96000:])[::2]
    if len(overlap) != 48000 or len(data) - offset < 144000:
        raise RuntimeError("Device stopped advancing during simultaneous playback")
    # Each 100 ms section must contain both tones, not alternating clips.
    for i in range(0, len(overlap), 4800):
        part = overlap[i:i + 4800]
        levels = [round(amplitude(part, f)) for f in (500, 1500)]
        if min(levels) < 700:
            raise RuntimeError(f"Missing mixed audio at frame {i}: {levels}")
    # Both signals start at zero. Even their combined steepest slope is
    # below 500 counts/sample at the default guest and player volumes.
    jump = max(abs(a - b) for a, b in zip(overlap, overlap[1:]))
    if jump > 500:
        raise RuntimeError(f"Discontinuous mixed waveform: {jump}")
    if amplitude(paused, 500) < 700 or amplitude(paused, 1500) > 100:
        raise RuntimeError("Pause did not isolate the remaining player")
    print(f"{arch}: two simultaneous streams, maximum sample step {jump}, independent pause")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(sys.argv[1], Path(tmp))
