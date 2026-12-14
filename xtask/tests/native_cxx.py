"""Run native LLVM C++ checks and upstream dictionary utilities on a disposable disk."""

import argparse
import json
import statistics
import time

from linux_qt import guest_session, root, wait_for


def run(arch, staged, bench):
    out = root / "target/native-cxx" / arch
    share = out / "bin"
    words = b"alpha\nalphabet\nalpine\nbeta\nbetter\nyarix\n"
    (share / "words.txt").write_bytes(words)
    with guest_session(arch, shared=share, memory=768) as (guest, _, _):

        def check(cmd, expected=b"", status=0):
            start = time.monotonic()
            guest.stdin.write((cmd + "; echo rc-$?-done-$((6+7))\n").encode())
            guest.stdin.flush()
            log = wait_for(guest, b"done-13").replace(b"\r", b"")
            elapsed = round((time.monotonic() - start) * 1000, 2)
            print(arch, cmd, elapsed, log[-280:], flush=True)
            assert f"rc-{status}-done-13".encode() in log and expected in log
            return elapsed

        for name in ["cxxcheck", "hzip", "hunzip", "dso-check"]:
            check(f"cp /shared/{name} /data/{name} && chmod 755 /data/{name}")
        check("cp /shared/words.txt /data/words")
        check("/data/cxxcheck", b"CXX PASS")
        check("/data/hzip /data/words")
        check("/data/hunzip /data/words.hz", words)
        if staged:
            check("/data/dso-check", b"DSO PASS")
        else:
            check("/data/dso-check", b"missing or incompatible", 126)
        if bench:
            stats = {}
            for name, args, expected in [
                ("cxxcheck", "", b"CXX PASS"),
                ("hzip", " /data/words", b""),
                ("hunzip", " /data/words.hz", words),
            ]:
                cmd = "/data/" + name + args
                samples = [check(cmd, expected) for _ in range(5)]
                stats[name] = {
                    "bytes": (share / name).stat().st_size,
                    "command": cmd,
                    "elapsed_ms": samples,
                    "median_ms": statistics.median(samples),
                }
            (out / "measurements.json").write_text(json.dumps(stats, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("--staged", action="store_true")
    parser.add_argument("--bench", action="store_true")
    args = parser.parse_args()
    run(args.arch, args.staged, args.bench)
