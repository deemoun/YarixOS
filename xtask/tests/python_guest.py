"""Verify guest CPython with both command-line code and a saved script."""
import sys
import time
from linux_qt import guest_session
from guest_serial import wait_for


def run(arch, bios=False):
    with guest_session(arch, bios=bios, memory=768) as (guest, monitor, _):
        def check(line, expected):
            guest.stdin.write((line + "; echo py-status-$?-$((40+2))\n").encode())
            guest.stdin.flush()
            log = wait_for(guest, b"py-status-0-42").replace(b"\r", b"")
            assert expected in log, log[-1500:]
            print(expected, flush=True)

        def keys(*names):
            for name in names:
                monitor.sendall(f"sendkey {name} 45\n".encode())
                time.sleep(.12)

        def screen():
            time.sleep(.4)
            keys("ctrl-shift-f11")
            return wait_for(guest, b"terminal: end of screen").replace(b"\r", b"")

        # The desktop sends CR for Return and expects the program to echo.
        # A serial test with LF alone misses both failures.
        guest.stdin.write(b"terminal /bin/sh &\n")
        guest.stdin.flush()
        wait_for(guest, b"terminal: first output painted")
        keys(*"python3", "ret")
        time.sleep(1)
        data = screen()
        assert b"|>>>" in data, data
        keys("4", "0", "shift-equal", "3", "backspace", "2")
        data = screen()
        assert b"|>>> 40+2\n" in data, data
        keys("ret")
        data = screen()
        assert b"|42\n" in data and data.count(b"|>>>") == 2, data
        keys("ctrl-d")
        data = screen()
        assert data.count(b"|yarix:") >= 2, data
        print("Desktop Python echo, editing, Return and EOF passed", flush=True)

        check("echo 'print(6 * 7)' | python3", b"\n42\n")
        check("python3 --version", b"Python 3.11.")
        guest.stdin.write(b"python3 -i\n")
        guest.stdin.flush()
        wait_for(guest,b">>> ")
        guest.stdin.write(b"print(123 * 11)\n")
        guest.stdin.flush()
        wait_for(guest,b"1353",b">>> ")
        guest.stdin.write(b"exit()\n")
        guest.stdin.flush()
        wait_for(guest,b"$ ")
        print("Interactive prompt passed",flush=True)
        check("""python3 -c 'import json, math; print(json.dumps([math.sqrt(81)]))'""", b"\n[9.0]\n")
        check("""echo 'import sys; print(int(sys.argv[1]) * 7)' > /data/test.py; python3 /data/test.py 6""", b"\n42\n")
        check("""python3 -c 'from pathlib import Path; p=Path("/data/out"); p.write_text("hello"); print(p.read_text().upper())'""", b"\nHELLO\n")
        check("""python3 -c 'raise SystemExit(7)'; test $? -eq 7""", b"py-status-0-42")
        check("""linuxrun /linux/bin/python3 -c 'print(sum(range(101)))'""", b"\n5050\n")


if __name__ == "__main__":
    run(sys.argv[1], "--bios" in sys.argv)
