"""Measure an interactive desktop in a disposable ARM64 QEMU guest."""
import json
import re
import time

from linux_qt import guest_session, wait_for

PERF = re.compile(rb"perf (\d+) frames in (\d+) ms .*?key-to-photon (\d+) x avg (\d+) us max (\d+) us, render p95 (\d+) us, over 16.67ms (\d+)")


def measure(loaded):
    with guest_session("aarch64", profile="debug", bootargs="perf wmlog") as (guest, monitor, _):
        guest.stdin.write(b"counter & counter & counter & counter & echo desktop-ready\r")
        guest.stdin.flush()
        wait_for(guest, b"\ndesktop-ready", b"Counter")
        time.sleep(2)
        monitor.sendall(b"sendkey alt-f1 45\n")
        time.sleep(.35)
        for k in ["e", "d", "i", "t", "o", "r", "ret"]:
            monitor.sendall(f"sendkey {k} 45\n".encode())
            time.sleep(.16)
        wait_for(guest, b"launched /bin/editor")
        time.sleep(.6)
        wait_for(guest, b"staged ")
        # Use a real child job. A compound loop in the interactive shell
        # can finish synchronously before the workload begins.
        job = b"sh -c 'while :; do :; done' & " if loaded else b""
        guest.stdin.write(job + b"echo busy-started\r")
        guest.stdin.flush()
        wait_for(guest, b"\nbusy-started")
        for _ in range(50):
            monitor.sendall(b"sendkey a 40\n")
            time.sleep(.12)
        guest.stdin.write(b"jobs; echo desktop-end\r")
        guest.stdin.flush()
        log = wait_for(guest, b"\ndesktop-end")
        if log.count(b"Running counter") != 4 or (loaded and b"Running sh" not in log):
            raise RuntimeError(f"unexpected background jobs: {log[-1400:]!r}")
        rows = [list(map(int, m)) for m in PERF.findall(log)]
        samples = sum(r[2] for r in rows)
        if samples < 25 or b"panic" in log:
            raise RuntimeError(log[-1600:])
        print(json.dumps(dict(loaded=loaded, intervals=len(rows), frames=sum(r[0] for r in rows),
                              samples=samples, key_avg_us=sum(r[2]*r[3] for r in rows)//samples,
                              key_max_us=max(r[4] for r in rows), worst_render_p95_us=max(r[5] for r in rows),
                              over_budget=sum(r[6] for r in rows))))


if __name__ == "__main__":
    measure(False)
    measure(True)
