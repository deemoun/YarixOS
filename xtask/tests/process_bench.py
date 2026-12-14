"""Guest monotonic spawn-to-main latency and free memory in KiB."""
import re
import subprocess
import argparse
import tempfile
from pathlib import Path
from linux_qt import guest_session, root, wait_for

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("arch", choices=["aarch64", "x86_64"])
parser.add_argument("--fork", action="store_true", help="also check private pages before and after writing")
args = parser.parse_args()
arch = args.arch
with tempfile.TemporaryDirectory() as directory:
    share = Path(directory)
    subprocess.run([root / "target/sdk" / arch / "bin/yarix-cc", "-Os", "-s",
                    root / "sdk/c/tests/process_bench.c", "-o", share / "pb"], check=True)
    with guest_session(arch, shared=share, memory=768) as (guest, _, _):
        def run(line):
            guest.stdin.write((line + "; echo done$((6+5))\n").encode())
            guest.stdin.flush()
            return wait_for(guest, b"done11")
        run("cp /shared/pb /data/pb && chmod 755 /data/pb")
        for i in range(3):
            data = run("cat /proc/meminfo; /data/pb; cat /proc/meminfo")
            free = re.findall(rb"MemFree:\s+(\d+)", data)
            latency = re.search(rb"median_us=(\d+)", data)
            if len(free) != 2 or not latency:
                raise RuntimeError(data[-500:])
            print(arch, f"free_kib={int(free[0])}->{int(free[1])}",
                  f"median_us={int(latency[1])}", flush=True)
        if args.fork:
            subprocess.run([root / "target/sdk" / arch / "bin/yarix-cc", "-Os", "-s",
                            root / "sdk/c/tests/fork_bench.c", "-o", share / "fb"], check=True)
            run("cp /shared/fb /data/fb && chmod 755 /data/fb")
            for i in range(3):
                data = run("/data/fb")
                result = re.search(rb"fork_us=\d+ clean_cost_kib=-?\d+ dirty_extra_kib=-?\d+", data)
                if not result:
                    raise RuntimeError(data[-500:])
                print(arch, result[0].decode(), flush=True)
