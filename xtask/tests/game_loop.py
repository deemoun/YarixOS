"""Exercise both shared game rendering paths and benchmark presentation."""
import re
import sys
import time

from linux_qt import guest_session, screenshot, wait_for


def check(arch):
    with guest_session(arch, memory=768) as (guest, monitor, work):
        def command(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        for mode in ("--2d", ""):
            command(f"game3d {mode} --bench")
            result = wait_for(guest, b" FPS")
            print(arch, mode or "3D", result.split(b"game3d: ")[-1].splitlines()[0].decode())
        command("game3d --2d; echo exit-$((1+2))")

        def frame(name):
            time.sleep(.55)
            return screenshot(monitor, work / f"{name}.ppm")

        # Ignore the live panel clock and compositor decorations.
        def sprite_positions(pixels):
            return [m.start() for m in re.finditer(bytes.fromhex("38d4bd"), pixels)]

        first = frame("first")
        assert first.count(bytes.fromhex("38d4bd")) > 500
        assert sprite_positions(first) != sprite_positions(frame("moving"))
        monitor.sendall(b"sendkey spc\n")
        paused = frame("paused")
        assert sprite_positions(paused) == sprite_positions(frame("still"))
        monitor.sendall(b"sendkey f11\n")
        assert frame("fullscreen").count(bytes.fromhex("101925")) > paused.count(bytes.fromhex("101925"))
        monitor.sendall(b"sendkey esc\n")
        wait_for(guest, b"exit-3")


if __name__ == "__main__":
    check(sys.argv[1])
