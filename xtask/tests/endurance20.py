"""Exercise the real desktop on an isolated volume and compare with a saved JSON run."""
import argparse
import json
import re
import statistics
import time
from pathlib import Path
from linux_qt import guest_session, wait_for


def run(args):
    with guest_session("aarch64", profile=args.profile, bootargs="wmlog") as (guest, monitor, _):
        def send(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        def cycle():
            start = time.monotonic()
            send("counter")
            wait_for(guest, b'"Counter" frame', b"Normal focused")
            elapsed = (time.monotonic() - start) * 1000
            monitor.sendall(b"sendkey alt-f4 40\n")
            wait_for(guest, b"compositor: windows 0")
            time.sleep(0.065)
            return elapsed

        def memory():
            # Allow the two-second desktop sweep to retire exited handles.
            time.sleep(2.4)
            send("mem; echo metrics-end")
            log = wait_for(guest, b"\nmetrics-end")
            m = re.search(rb"(\d+) processes, (\d+) threads\s+memory: \d+ KiB total, (\d+) KiB free, apps (\d+) KiB, kernel heap (\d+) KiB", log)
            if not m:
                raise RuntimeError(log[-500:])
            return dict(zip(("processes", "threads", "free_kib", "apps_kib", "heap_kib"), map(int, m.groups())))

        for _ in range(3):
            cycle()
        initial = memory()
        start = time.monotonic()
        samples = []
        while len(samples) < args.cycles or time.monotonic() - start < args.hours * 3600:
            samples.append(cycle())
            if len(samples) % 100 == 0:
                print(len(samples), memory(), flush=True)
        final = memory()
        return {"cycles": len(samples), "elapsed_seconds": round(time.monotonic() - start, 2),
                "median_ms": round(statistics.median(samples), 2),
                "p95_ms": round(sorted(samples)[(95 * len(samples) - 1) // 100], 2),
                "before": initial, "after": final}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", default="debug", help="profile or absolute directory of saved guest images")
    parser.add_argument("--cycles", type=int, default=100)
    parser.add_argument("--hours", type=float, default=0)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--baseline", type=Path)
    args = parser.parse_args()
    if args.cycles < 1 or args.hours < 0:
        parser.error("positive cycle count and nonnegative hours required")
    baseline = json.loads(args.baseline.read_text()) if args.baseline else None
    result = run(args)
    text = json.dumps(result, indent=2)
    print(text)
    if args.output:
        args.output.write_text(text + "\n")
    before, after = result["before"], result["after"]
    if (before["free_kib"] - after["free_kib"] > 2048 or
            after["heap_kib"] - before["heap_kib"] > 1024 or
            after["processes"] > before["processes"] or after["threads"] > before["threads"] + 1):
        raise SystemExit("Resource growth exceeded tolerance")
    if baseline and result["median_ms"] > baseline["median_ms"] * 1.2:
        raise SystemExit("Median launch time regressed by more than 20%")
