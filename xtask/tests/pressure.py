"""Run against a built release image, one vCPU with a disposable data disk."""
import argparse
import json
import os
import re
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path
from guest_serial import wait_for
from linux_qt import guest_session, root

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("arch", choices=["aarch64", "x86_64"])
parser.add_argument("--stress", action="store_true", help="eight compute threads instead of two")
args = parser.parse_args()
arch = args.arch
with tempfile.TemporaryDirectory() as folder:
    prog = Path(folder) / "pressure"
    subprocess.run([root / "sdk/c/cc", Path(__file__).with_name("pressure_stress.c" if args.stress else "pressure.c"), "-o", prog],
                   check=True, env=dict(os.environ, YARIX_ARCH=arch))

    def seed(disk):
        subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk, prog, "/pressure"],
                       check=True, stdout=sys.stderr)

    with guest_session(arch, seed=seed, memory=512) as (guest, monitor, tmp):
        def run(line):
            guest.stdin.write((line + "; echo rc-$?-end-$((5+5))\n").encode())
            guest.stdin.flush()
            data = wait_for(guest, b"end-10").decode(errors="replace")
            if "rc-0-end-10" not in data:
                raise RuntimeError(data)
            return data

        def free():
            return int(re.search(r"MemFree:\s+(\d+)", run("cat /proc/meminfo"))[1])

        run("chmod 755 /data/pressure")
        run("/data/pressure")
        before = free()
        samples = []
        for _ in range(5):
            output = run("/data/pressure")
            samples.append(list(map(int, re.search(r"BENCH (\d+) (-?\d+) (\d+) (\d+)", output).groups())))
        print(json.dumps(dict(arch=arch, workers=8 if args.stress else 2, free_kib=[before, free()], samples=samples,
                              median_us=dict(zip(["alloc", "mean_lag", "peak_lag", "elapsed"],
                                                 map(statistics.median, zip(*samples)))))))
