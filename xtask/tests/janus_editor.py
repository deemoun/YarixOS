"""Run the compiled osFree source port through W16Run in a disposable guest."""
import sys
import time
from guest_serial import wait_for, root
from linux_qt import guest_session, screenshot


def run(arch):
    with guest_session(arch, profile="debug") as (guest, monitor, tmp):
        def command(line):
            guest.stdin.write((line+"\r").encode())
            guest.stdin.flush()

        def frame(step):
            print(step, flush=True)
            if step in ("saved", "new", "reopened", "cancel"):
                serial = wait_for(guest, b"w16run: awaiting input")
                assert b"w16run: window shown" not in serial, "editor was recreated"
            else:
                wait_for(guest, b"w16run: window shown")
            time.sleep(.55)
            path = root / f"target/janus-{arch}-{step}.ppm"
            path.unlink(missing_ok=True)
            screenshot(monitor, path)

        def keys(*names):
            for key in names:
                monitor.sendall(f"sendkey {key} 70\n".encode())
                time.sleep(.25)

        command("w16run /examples/w16/notepad.exe && echo janus-done")
        frame("editor")
        keys(*"yarix", "ret", *"test", "ctrl-s")
        frame("save")
        keys("ret")
        frame("saved")
        keys("alt-f", "down", "ret")  # File > New through the native popup
        frame("new")
        keys("ctrl-o")
        frame("open")
        keys("down", "down", "ret")
        frame("reopened")
        keys("ctrl-a", "ctrl-c", "end", "x", "alt-f4")
        frame("prompt")
        keys("esc")
        frame("cancel")
        keys("alt-f4")
        frame("discard")
        keys("n")
        wait_for(guest,b"janus-done")
        command("cat /data/home/NOTE.TXT; echo; echo verified")
        result=wait_for(guest,b"\nverified").replace(b"\r",b"")
        assert b"yarix\ntest\n" in result, result
        print(arch, "Janus save and close passed")


if __name__=="__main__":
    run(sys.argv[1] if len(sys.argv)>1 else "aarch64")
