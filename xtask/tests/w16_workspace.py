"""Opt-in ARM64 check using local 3.11 programs after cargo xtask build."""
from array import array
import math
from pathlib import Path
import shutil
import tempfile
import time
import wave

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot
from yarixamp_mix import amplitude


def verify(tmp):
    share = tmp / "share"
    share.mkdir()
    (share / "Folder").mkdir()
    (share / "Folder/Entry.txt").write_text("test")
    for name in ("WINFILE.EXE", "MPLAYER.EXE"):
        shutil.copy(root / "Shared" / name, share)
    # Long enough that a player limited to a single guest segment cannot pass.
    with wave.open(str(share / "tone.wav"), "wb") as tone:
        tone.setparams((1, 2, 22050, 0, "NONE", ""))
        tone.writeframes(array("h", (round(20000 * math.sin(2 * math.pi * 500 * i / 22050))
                                     for i in range(22050 * 6))).tobytes())
    capture = tmp / "out.wav"
    with guest_session("aarch64", profile="debug", audio=capture, shared=share) as (guest, mon, _):
        def launch(args):
            guest.stdin.write(f"w16run --probe {args} && echo workspace-ok\r".encode())
            guest.stdin.flush()
            wait_for(guest, b"w16run: window shown")
            time.sleep(.8)

        def key(name):
            mon.sendall(f"sendkey {name} 60\n".encode())
            time.sleep(.6)

        def pane(name):
            # Compare just the contents of the centered file list at 100%.
            rgb = screenshot(mon, tmp / f"{name}.ppm")
            assert len(rgb) == 1280 * 800 * 3
            return b"".join(rgb[(y * 1280 + 325) * 3:(y * 1280 + 945) * 3]
                            for y in range(185, 300))

        launch("/shared/WINFILE.EXE")
        initial = pane("root")
        key("ret")
        assert pane("folder") != initial, "Enter did not open Folder"
        key("backspace")
        assert pane("parent") == initial, "Backspace did not restore the root"
        key("alt-f4")
        key("ret")
        wait_for(guest, b"workspace-ok")
        launch("--document /shared/tone.wav /shared/MPLAYER.EXE")
        time.sleep(.6)
        key("spc")
        key("spc")
        time.sleep(1.3)
        key("alt-f4")
        wait_for(guest, b"workspace-ok")

    samples = array("h", capture.read_bytes()[44:])[::2]
    blocks = [amplitude(samples[i:i + 4800], 500) for i in range(0, len(samples) - 4800, 4800)]
    assert sum(v > 1000 for v in blocks) >= 20, "missing or truncated 500 Hz playback"
    print("W16Run directory navigation and WAV mixer output passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        verify(Path(directory))
