"""Measure native editor launches from the serial shell to visible first paint."""

import argparse
import json
import re
import statistics
import struct
import sys
import time
from pathlib import Path

from linux_qt import guest_session, root, screenshot, wait_for

apps = ("FeatherPad", "FocusWriter")


def disk(arch):
    path = "vibeos/release" if arch == "aarch64" else "x86-native/user"
    img = (root / "target" / path / "system.img").read_bytes()
    _, _, count, _, entries, names, _ = struct.unpack_from("<8sIIQQQQ", img)
    sizes = {}
    for i in range(count):
        start, length, _, size, _ = struct.unpack_from("<IIQQQ", img, entries + 32 * i)
        name = img[names + start : names + start + length].decode()
        if name.startswith(
            ("Applications/FeatherPad.app/", "Applications/FocusWriter.app/", "lib/libyarixqt")
        ):
            sizes[name] = size
    return {"system_bytes": len(img), "files": sizes, "total_bytes": sum(sizes.values())}


def sample(arch):
    with guest_session(arch, memory=768) as (guest, monitor, tmp):

        def free():
            guest.stdin.write(b"cat /proc/meminfo; echo done$((6+5))\r")
            guest.stdin.flush()
            data = wait_for(guest, b"done11")
            return int(re.search(rb"MemFree:\s+(\d+)", data)[1])

        def frame():
            path = tmp / "view.ppm"
            path.unlink(missing_ok=True)
            return screenshot(monitor, path)[::307]

        time.sleep(1)
        free()
        result = {"free_kib": [free()], "startup_ms": []}
        for app in apps:
            before = frame()
            cmd = f"/Applications/{app}.app/bin/{app.lower()} &\r".encode()
            start = time.monotonic()
            guest.stdin.write(cmd)
            guest.stdin.flush()
            while True:
                after = frame()
                elapsed = time.monotonic() - start
                if sum(a != b for a, b in zip(before, after)) > len(before) // 8:
                    break
                if elapsed > 30:
                    raise RuntimeError(f"{app} did not paint")
            result["startup_ms"].append(round(elapsed * 1000))
            time.sleep(2)
            result["free_kib"].append(free())
        return result


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("arch", choices=["aarch64", "x86_64"])
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--output", type=Path)
    args = p.parse_args()
    data = disk(args.arch)
    runs = []
    for _ in range(args.runs):
        runs.append(sample(args.arch))
        print(runs[-1], file=sys.stderr, flush=True)
    data.update(arch=args.arch, apps=apps, runs=runs)
    data["startup_ms"] = [statistics.median(col) for col in zip(*(r["startup_ms"] for r in runs))]
    data["free_kib"] = [statistics.median(col) for col in zip(*(r["free_kib"] for r in runs))]
    if args.output:
        args.output.write_text(json.dumps(data, indent=2) + "\n")
    else:
        print(json.dumps(data, indent=2))
