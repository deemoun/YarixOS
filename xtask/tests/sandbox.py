"""Run sandbox checks with a disposable guest disk on either architecture."""
import sys
import time
from guest_serial import wait_for
from linux_qt import guest_session, screenshot


def run(arch, bios=False):
    with guest_session(arch, bios=bios, memory=768) as (guest, monitor, tmp):
        def check(command, *markers):
            guest.stdin.write((command + "; echo result-$?-end\n").encode())
            guest.stdin.flush()
            log = wait_for(guest, b"result-0-end", *markers)
            print(log.decode(errors="replace")[-550:], flush=True)

        check("sandbox test", b"sandbox PASS")
        check("sandbox run desktop /bin/sandbox service-test", b"service restricted=true")
        check("sandbox cpu-test", b"CPU exit=152")
        check("sandbox bench", b"baseline 100000", b"sandbox 100000")
        check("sandbox run strict /bin/sandbox status", b"flags=0xa1002")
        check("echo isolated-ok >/data/sbox-test; sandbox run read /bin/head /data/sbox-test", b"isolated-ok")
        check("sandbox run strict /bin/head /data/sbox-test; test $? -ne 0")
        check("sandbox run 'none off off 0 30' /bin/true; test $? -ne 0")
        check("sandbox run strict /bin/true")
        if bios:
            return

        def key(name):
            monitor.sendall(f"sendkey {name} 35\n".encode())
            time.sleep(.18)

        key("ctrl-alt-s")
        time.sleep(.7)
        frame = screenshot(monitor, tmp/"permissions.ppm")
        assert frame.count(bytes.fromhex("102337")) > len(frame)//12
        for name in ("right", "d", "n", "m", "c", "ret"):
            key(name)
        time.sleep(2)
        check("pgrep counter")
        check("cat /proc/$(pgrep counter)/status",b"0x1e201e")
        print("PASS permissions panel", flush=True)


if __name__ == "__main__":
    run(sys.argv[1], "--bios" in sys.argv)
