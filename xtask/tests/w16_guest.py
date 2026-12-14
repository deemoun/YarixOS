"""Exercise W16Run in a disposable ARM64 debug or native x86-64 desktop."""
import sys
import time
from guest_serial import wait_for
from linux_qt import guest_session, screenshot


def run(arch):
    with guest_session(arch, profile="debug") as (guest, monitor, work):
        # COM1 uses LF while the ARM UART uses CRLF.
        end = b"\n" if arch == "x86_64" else b"\r\n"

        def command(line, expected):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()
            wait_for(guest, expected)

        command("w16run /examples/w16/phase3.exe; echo $?", b"\n49" + end)
        command("w16run /examples/w16/chain.exe; echo $?", b"\n46" + end)
        command("w16run --inspect /examples/w16/hello.exe", b"2 segments, 2 fixups")
        command("w16run /examples/w16/hello.exe && echo dialog-done",
                b"w16run: window shown at")
        monitor.sendall(b"sendkey ret\n")
        wait_for(guest, b"dialog-done" + end)

        def keys(*names):
            time.sleep(.4)
            for key in names:
                monitor.sendall(f"sendkey {key} 60\n".encode())
                time.sleep(.35)

        shown = b"w16run: window shown at"
        command("w16run /examples/w16/timer.exe; echo $?", shown)
        keys("a", "b", "alt-f4")
        wait_for(guest, b"\n61" + end)
        command("w16run /examples/w16/phase4.exe; echo $?", shown)
        keys("ctrl-a", "5", "7", "ret")
        wait_for(guest, b"\n57" + end)
        command("w16run --imports /examples/w16/edit.exe", b"0 missing")
        command("w16run /examples/w16/draw.exe && echo draw-done", shown)
        time.sleep(.6)
        pixels = screenshot(monitor, work / "w16draw.ppm")
        assert pixels.count(bytes.fromhex("40b5d0")) > 12000, "missing GDI fill"
        assert pixels.count(bytes.fromhex("ff5522")) >= 12, "missing DIB pixels"
        keys("alt-f4")
        wait_for(guest, b"draw-done" + end)
        doc = "w16run --document /data/check.txt /examples/w16/document.exe; echo $?"
        command(doc, shown)
        keys("a", "ret", "b", "alt-f4")
        wait_for(guest, b"\n4" + end)
        command("cat /data/check.txt; echo", b"\nb" + end)
        command(doc, shown)
        keys("ctrl-a", "ctrl-c", "alt-f4")
        wait_for(guest, b"\n1" + end)  # create_new must refuse overwriting the source
        command(doc.replace("--document", "--replace"), shown)
        keys("ctrl-a", "a", "b", "alt-f4")
        wait_for(guest, b"\n2" + end)
        command("cat /data/check.txt; echo", b"\nab" + end)
        command("w16run --trace /examples/w16/chain.exe; echo $?", b"LSTRLEN")
        command("echo empty > /data/native.txt; editor /data/native.txt", b"editor: window shown")
        keys("ctrl-a", "ctrl-v", "ctrl-s")
        time.sleep(.7)
        keys("ctrl-a", "ctrl-c", "alt-f4")
        wait_for(guest, b"yarix:/data$ ")
        command("cat /data/native.txt; echo", b"\nb" + end)
        command("w16run /examples/w16/edit.exe; echo $?", shown)
        keys("ctrl-a", "ctrl-v", "z", "z", "alt-f4")
        wait_for(guest, b"\n6" + end)
        print("W16Run desktop smoke passed")


if __name__ == "__main__":
    run(sys.argv[1] if len(sys.argv)>1 else "aarch64")
