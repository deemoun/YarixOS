"""Disposable two-boot service, sandbox and recovery checks for release images."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

from guest_serial import wait_for
from linux_qt import guest_session, root


def run(options, work):
    source = work / "fault.c"
    source.write_text("int main(void) { __builtin_trap(); }\n")
    fixture = work / "fault"
    subprocess.run([root / "sdk/c/cc", source, "-o", fixture],
                   env=dict(os.environ, YARIX_ARCH=options.arch), check=True)

    def seed(disk):
        subprocess.run([root / "target/debug/examples/yarix-fs", "put",
                        disk, fixture, "/fault"], check=True)

    def command(line, expected="", rc=0):
        guest.stdin.write((line + "; echo rc-$?-end-$((5+5))\n").encode())
        guest.stdin.flush()
        reply = wait_for(guest, b"end-10").decode(errors="replace").replace("\r", "")
        if expected not in reply or (rc is not None and f"rc-{rc}-end-10" not in reply):
            raise RuntimeError(reply[-1200:])
        return reply

    saved = work / "session.img"
    with guest_session(options.arch, seed=seed, memory=768) as (guest, _, tmp):
        command("svc list", "health  stopped")
        command("svc permit report write on")
        command("svc start report")
        command("sleep 1")
        command("svc status report", "report  scheduled")
        command("cat /data/.services/report/latest", "free_kib=")
        command("svc stop health", "stop dependent first", 1)
        command("svc permit health net on", "outside manifest", 1)
        command("svc stop report")
        command("svc permit health write on")
        command("svc enable health")
        command("svc start hang-test")
        command("svc start retry-test")
        command("sleep 9")
        command("svc status hang-test", "watchdog timeout")
        command("svc status retry-test", "runs=4")
        command("svc log", "retry-test failed")
        command("cat /data/.services/health/latest", "uptime_ns=")
        status = command("svc status health", "grants=write")
        if not re.search(r"RSS [1-9]", status):
            raise RuntimeError(status)
        command("chmod 755 /data/fault")
        command("/data/fault", rc=None)
        command("svc crash", "#0  0x")
        command("monitor --services & sleep 1", "window shown")
        command("sync")
        guest.kill()
        guest.wait()
        shutil.copyfile(tmp / "data.img", saved)

    with guest_session(options.arch, seed=lambda disk: shutil.copyfile(saved, disk),
                       memory=768) as (guest, _, _):
        command("sleep 1")
        command("svc status health", "boot=true  grants=write")
        command("svc disable health")
        command("svc permit health read off")
        command("sleep 1")
        command("svc status health", "grants=none")
        timings = []
        for _ in range(options.cycles):
            start = time.monotonic()
            command("svc restart health")
            command("sleep 1")
            command("svc status health", "health  running")
            command("svc stop health")
            command("sleep 1")
            command("svc status health", "health  stopped  pid=0")
            command("svc start health")
            timings.append(time.monotonic() - start)
        print(json.dumps(dict(arch=options.arch, cycles=len(timings),
                              max_cycle_seconds=max(timings),
                              mean_cycle_seconds=sum(timings) / len(timings))))
        if options.max_seconds and max(timings) > options.max_seconds:
            raise RuntimeError("cycle exceeded wall-clock budget")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("--cycles", type=int, default=3)
    parser.add_argument("--max-seconds", type=float)
    opts = parser.parse_args()
    if opts.cycles < 1:
        parser.error("cycles must be positive")
    with tempfile.TemporaryDirectory() as folder:
        run(opts, Path(folder))
