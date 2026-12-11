"""Copy from a read-only host share, rename in the other pane, open in Editor."""
import sys
import tempfile
import time
from pathlib import Path
from guest_serial import wait_for
from linux_qt import guest_session, screenshot


def run(arch):
    with tempfile.TemporaryDirectory() as tmp:
        shared = Path(tmp)
        source = shared / "gemini-test.txt"
        source.write_text("Gemini cross-volume copy\n")
        with guest_session(arch, shared=shared) as (guest, monitor, work):
            def command(line):
                guest.stdin.write((line + "\r").encode())
                guest.stdin.flush()

            def key(name):
                monitor.sendall(f"sendkey {name} 50\n".encode())
                time.sleep(.18)

            command("cat /shared/gemini-test.txt")
            wait_for(guest, b"Gemini cross-volume copy")
            command("open /Applications/GeminiCommander.app")
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                path = work / "panels.ppm"
                path.unlink(missing_ok=True)
                if screenshot(monitor, path).count(bytes([255, 255, 255])) > 30000:
                    break
                time.sleep(.2)
            else:
                raise RuntimeError("Gemini panels did not appear")
            key("down")
            key("f5")
            time.sleep(.6)
            command("cmp /shared/gemini-test.txt /data/home/gemini-test.txt && printf 'gemini-%s\\n' copied")
            wait_for(guest, b"gemini-copied")
            key("tab")
            key("f2")
            time.sleep(.3)
            key("ctrl-a")
            for char in "renamed.txt":
                key("dot" if char == "." else char)
            key("ret")
            time.sleep(.4)
            command("cmp /shared/gemini-test.txt /data/home/renamed.txt && test ! -e /data/home/gemini-test.txt && printf 'gemini-%s\\n' renamed")
            wait_for(guest, b"gemini-renamed")
            key("ret")
            wait_for(guest, b"editor: opened /data/home/renamed.txt")
            print(f"{arch}: copied, renamed, verified bytes, and opened in Editor")


if __name__ == "__main__":
    run(sys.argv[1])
