"""Compile the upstream Open POSIX interface tests and run linked guest probes."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
import re
import select
import tempfile
import time
from collections import Counter
from pathlib import Path
import subprocess
import tarfile

from linux_qt import guest_session, root, wait_for

work = root / "target/posix-upstream"
tag = "20240930"
digest = "956f9830b2eb700caab3d35f6a04de0a417d74cc7428ce1136ce9b263c83593e"


def sources():
    work.mkdir(parents=True, exist_ok=True)
    archive = work / "ltp.tgz"
    if not archive.exists():
        subprocess.run(["curl", "-fsSL", "--retry", "2",
                        f"https://codeload.github.com/linux-test-project/ltp/tar.gz/refs/tags/{tag}",
                        "-o", archive], check=True)
    if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
        raise ValueError("unexpected LTP release digest")
    prefix = f"ltp-{tag}/testcases/open_posix_testsuite/"
    with tarfile.open(archive) as tar:
        tar.extractall(work, members=(m for m in tar if m.isfile() and m.name.startswith(prefix)),
                       filter="data")
    return work / prefix


PROCESS_INTERFACES = {
    "fork", "kill", "killpg", "sigaction", "signal", "sigprocmask", "sigpending",
    "sigaddset", "sigdelset", "sigemptyset", "sigfillset", "sigismember",
}


def build(arch, suite, process_only=False):
    sdk = root / "target/sdk" / arch
    out = work / arch
    out.mkdir(parents=True, exist_ok=True)
    base = suite / "conformance/interfaces"

    def probe(src):
        name = str(src.relative_to(base))
        binary = out / name.replace("/", "_")[:-2]
        cmd = ["clang", "--target=" + arch + "-none-elf", "-ffreestanding",
               "-DUNIX", "-D__YARIXOS__", "-D__YARIX_STAT_V2",
               "-isystem", sdk / "include", "-I", suite / "include",
               "-fsyntax-only", src]
        if src.name.endswith("-buildonly.c"):
            result = subprocess.run([sdk / "bin/yarix-cc", "-I", suite / "include",
                                     "-c", src, "-o", binary.with_suffix(".o")],
                                    capture_output=True, text=True)
            if result.returncode:
                return name, ["compile", result.stderr[:240]]
            return name, ["build-only", "pass"]
        for stage, args in [
            ("compile", cmd),
            ("link", [sdk / "bin/yarix-cc", "-I", suite / "include", "-Os", "-s", src, "-o", binary]),
        ]:
            result = subprocess.run(args, capture_output=True, text=True)
            if result.returncode:
                lines = result.stderr.splitlines()
                msg = next((s for s in lines if "error:" in s), result.stderr[:240])
                return name, [stage, msg.replace(str(base) + "/", "")]
        return name, ["built", binary.name]

    cases = sorted(base.glob("*/*.c"))
    if process_only:
        cases = [src for src in cases if src.parent.name in PROCESS_INTERFACES]
    with ThreadPoolExecutor(max_workers=3) as pool:
        report = dict(pool.map(probe, cases))
    (out / "report.json").write_text(json.dumps(report, indent=2))
    print(arch, len(report), {s: sum(v[0] == s for v in report.values())
                              for s in ("compile", "link", "build-only", "built")}, flush=True)


def exercise(arch):
    out = work / arch
    report = json.loads((out / "report.json").read_text())
    pending = [v[1] for v in report.values() if v[0] == "built"]
    if any(not re.fullmatch(r"[a-zA-Z0-9_-]+", n) for n in pending):
        raise ValueError("invalid guest test name")
    results = {}
    with tempfile.TemporaryDirectory() as tmp:
        with tarfile.open(Path(tmp) / "tests.tar", "w", format=tarfile.USTAR_FORMAT) as archive:
            for name in pending:
                archive.add(out / name, arcname=name)
        while pending:
            with guest_session(arch, shared=Path(tmp), memory=768) as (guest, _, _):
                guest.stdin.write(b"cd /data && tar -xf /shared/tests.tar && echo unpack-$((3+4))\n")
                guest.stdin.flush()
                wait_for(guest, b"unpack-7")
                while pending:
                    name = pending.pop(0)
                    guest.stdin.write((f"chmod 755 {name} && ./{name}; echo result-$?-end-$((3+6))\n").encode())
                    guest.stdin.flush()
                    deadline = time.monotonic() + (60 if name == "nanosleep_10000-1" else 12)
                    log = bytearray()
                    status = "timeout"
                    while time.monotonic() < deadline:
                        if not select.select([guest.stdout], [], [], .5)[0]:
                            continue
                        chunk = os.read(guest.stdout.fileno(), 8192)
                        if not chunk:
                            status = "guest exited"
                            break
                        log = (log + chunk)[-8192:]
                        match = re.search(rb"result-(\d+)-end-9", log)
                        if match:
                            rc = int(match[1])
                            status = {0: "pass", 1: "fail", 2: "unresolved", 4: "unsupported",
                                      5: "untested"}.get(rc, f"exit {rc}")
                            break
                    results[name] = [status, log.decode(errors="replace")]
                    (out / "results.json").write_text(json.dumps(results, indent=2))
                    print(arch, name, status, flush=True)
                    if status in ("timeout", "guest exited"):
                        break
    print(arch, Counter(v[0] for v in results.values()), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64", "both"])
    parser.add_argument("--run", action="store_true", help="run every linked probe in disposable guests")
    parser.add_argument("--reuse", action="store_true", help="reuse existing compilation results")
    parser.add_argument("--process", action="store_true", help="only fork, kill and signal interfaces")
    args = parser.parse_args()
    suite = None if args.reuse else sources()
    if args.process:
        work = work / "process"
    for arch in (["aarch64", "x86_64"] if args.arch == "both" else [args.arch]):
        if suite:
            build(arch, suite, args.process)
        if args.run:
            exercise(arch)
