"""Apply real memory pressure to a disposable 355 MiB ARM desktop."""
import re
import time
from linux_qt import guest_session, wait_for


def main():
    with guest_session("aarch64", profile="debug", memory=355, bootargs="wmlog") as (guest, monitor, _):
        log = bytearray()

        def send(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        def measure():
            send("mem; echo measured")
            data = wait_for(guest, b"\nmeasured")
            log.extend(data)
            if b"out of memory" in data:
                raise RuntimeError(data[-1200:])
            if b"memory pressure" in data:
                print(re.findall(rb"memory pressure[^\r\n]+", data), flush=True)
            return int(re.search(rb"(\d+) KiB free", data)[1])

        start = free = measure()
        for _ in range(36):
            if free < 11000 or b"memory pressure=2" in log:
                break
            send("editor &")
            time.sleep(0.45)
            free = measure()
        time.sleep(3)
        low = measure()
        assert b"memory pressure=1" in log and b"appguard: window shown" in log, log[-900:]
        # Cross the critical threshold, leaving enough space for the warning.
        if low > 7000:
            send("editor &")
            time.sleep(3)
            measure()
        assert b"memory pressure=2" in log, log[-1200:]
        send("counter &")
        time.sleep(1)
        measure()
        assert b"refusing new client" in log, log[-1200:]
        assert b"desktop connection closed during startup" in log, log[-1200:]
        for _ in range(8):
            monitor.sendall(b"sendkey alt-f4 50\n")
            time.sleep(0.38)
        time.sleep(3)
        recovered = measure()
        assert recovered > low and b"memory pressure=0" in log, log[-900:]
        send("counter &")
        wait_for(guest, b'"Counter" frame', b"Normal focused")
        print("Free KiB at start, warning, recovery:", start, low, recovered)
        print("Transitions", re.findall(rb"memory pressure=(\d) free=(\d+)", log))


if __name__ == "__main__":
    main()
