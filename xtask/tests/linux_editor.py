"""Check the unmodified Debian Qt editor, including clipboard exchange with FeatherPad."""
import sys
import time

from linux_qt import guest_session, wait_for


def run(arch):
    with guest_session(arch, memory=1024) as (guest, monitor, _):
        def command(line, marker):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()
            return wait_for(guest, marker).replace(b"\r", b"")

        def keys(*names):
            time.sleep(1)
            for name in names:
                monitor.sendall(f"sendkey {name} 70\n".encode())
                time.sleep(1 if name in ("ctrl-s", "ctrl-c") else .5)
            wait_for(guest, b"yarix:/data$ ")

        def check(path, expected):
            output = command(f"cat {path}; echo; echo check-end", b"\ncheck-end")
            assert expected in output.splitlines(), output

        command("cd /data; tar -xf /examples/linux/QtClock.tar.gz && "
                "echo original > note.txt && echo empty > native.txt && echo ready-editor",
                b"\nready-editor")
        launch = "linuxrun --window /data/QtClock/editor /data/note.txt"
        command(launch, b"Qt frame")
        keys("ctrl-a", *"yarix", "ctrl-s", "alt-f4")
        check("note.txt", b"yarix")
        command(launch, b"Qt frame")
        keys("ctrl-a", "ctrl-c", "alt-f4")
        command("/Applications/FeatherPad.app/bin/featherpad /data/native.txt", b"propagateSizeHints")
        keys("ctrl-a", "ctrl-v", "end", "z", "ctrl-s", "ctrl-a", "ctrl-c", "ctrl-q")
        check("native.txt", b"yarixz")
        command(launch, b"Qt frame")
        keys("ctrl-a", "ctrl-v", "ctrl-s", "alt-f4")
        check("note.txt", b"yarixz")
        print(f"{arch}: Linux editor saved, reopened and exchanged text with native FeatherPad")


if __name__ == "__main__":
    run(sys.argv[1])
