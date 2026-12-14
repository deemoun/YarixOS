"""Compile the upstream Open POSIX interface tests and run linked guest probes."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
import re
import select
import shutil
import tempfile
import threading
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


def build(arch, suite, process_only=False, interfaces=(), extra=False):
    sdk = root / "target/sdk" / arch
    out = work / arch
    out.mkdir(parents=True, exist_ok=True)
    base = suite / "conformance/interfaces"

    if extra:
        base = suite
        # Use the pinned release's own discovery rules, excluding the direct
        # interface C tests already processed by the standard pass.
        discovered = set()
        for mode in ("--buildonly", "--runnable"):
            lines = subprocess.check_output(["sh", "scripts/locate-test", mode], cwd=suite, text=True)
            discovered.update(suite / line for line in lines.splitlines())
        cases = sorted(discovered.difference((suite / "conformance/interfaces").glob("*/*.c")))
    else:
        cases = sorted(base.glob("*/*.c"))

    def probe(src):
        name = str(src.relative_to(base))
        binary = out / name.replace("/", "_")[:-2]
        if src.suffix == ".sh":
            binary = out / (name.replace("/", "_")[:-3] + "_sh")
            shutil.copyfile(src, binary)
            return name, ["script", binary.name]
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

    if interfaces:
        cases = [src for src in cases if src.parent.name in interfaces]
    if process_only:
        cases = [src for src in cases if src.parent.name in PROCESS_INTERFACES]
    with ThreadPoolExecutor(max_workers=3) as pool:
        report = dict(pool.map(probe, cases))
    (out / "report.json").write_text(json.dumps(report, indent=2))
    print(arch, len(report), {s: sum(v[0] == s for v in report.values())
                              for s in ("compile", "link", "build-only", "built", "script")}, flush=True)


def exercise(arch, interfaces=(), resume=False, guests=1):
    out = work / arch
    report = json.loads((out / "report.json").read_text())
    pending = [v[1] for path, v in report.items() if v[0] in ("built", "script")
               and (not interfaces or path.split("/")[0] in interfaces)]
    scripts = {v[1] for v in report.values() if v[0] == "script"}
    if len(set(pending)) != len(pending):
        raise ValueError("duplicate guest test name")
    if any(not re.fullmatch(r"[a-zA-Z0-9_-]+", n) for n in pending):
        raise ValueError("invalid guest test name")
    output = out / ("selected-results.json" if interfaces else "results.json")
    results = {}
    if resume and output.exists():
        previous = json.loads(output.read_text())
        results = {n: previous[n] for n in pending if n in previous}
        pending = [n for n in pending if n not in results]
    if not pending and not results:
        raise ValueError("no linked tests match the selection")
    # Bound disk and kernel state accumulated by unrelated probes. Some
    # upstream programs deliberately leave processes and mappings behind.
    lock = threading.Lock()
    def run(batch):
        run_batch(arch, out, batch, scripts, results, output, lock)
    # Keep each guest isolated, with the same case order and batch boundaries.
    batches = []
    batch = []
    for name in pending:
        # This stress case forks 1,000 children. If it reaches the task
        # limit, live descendants must not affect an unrelated probe.
        if name == "shm_open_23-1":
            if batch:
                batches.append(batch)
                batch = []
            batches.append([name])
            continue
        batch.append(name)
        if len(batch) == 150:
            batches.append(batch)
            batch = []
    if batch:
        batches.append(batch)
    with ThreadPoolExecutor(max_workers=guests) as pool:
        list(pool.map(run,batches))
    print(arch, Counter(v[0] for v in results.values()), flush=True)


def run_batch(arch, out, pending, scripts, results, output, lock):
    with tempfile.TemporaryDirectory() as tmp:
        with tarfile.open(Path(tmp) / "tests.tar", "w", format=tarfile.USTAR_FORMAT) as archive:
            for name in pending:
                archive.add(out / name, arcname=name)
        while pending:
            with guest_session(arch, shared=Path(tmp), memory=1024) as (guest, _, _):
                guest.stdin.write(b"cd /data && export TMPDIR=/data && tar -xf /shared/tests.tar && echo unpack-$((3+4))\n")
                guest.stdin.flush()
                wait_for(guest, b"unpack-7")
                while pending:
                    name = pending.pop(0)
                    run = f"sh ./{name}" if name in scripts else f"chmod 755 {name} && ./{name}"
                    guest.stdin.write((f"{run}; echo result-$?-end-$((3+6))\n").encode())
                    guest.stdin.flush()
                    # mmap/10-1 performs 100,000 map/unmap pairs under TCG.
                    budget = {"nanosleep_10000-1": 60, "mmap_10-1": 180, "timer_getoverrun_2-1": 25, "timer_settime_5-3": 60}.get(name, 25)
                    deadline = time.monotonic() + budget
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
                    with lock:
                        results[name] = [status, log.decode(errors="replace")]
                        temporary = output.with_suffix(".tmp")
                        temporary.write_text(json.dumps(results, indent=2))
                        temporary.replace(output)
                    print(arch, name, status, flush=True)
                    if status in ("timeout", "guest exited"):
                        break


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64", "both"])
    parser.add_argument("--guests", type=int, choices=range(1,9), default=1, help="concurrent isolated guest batches per architecture")
    parser.add_argument("--run", action="store_true", help="run every linked probe in disposable guests")
    parser.add_argument("--reuse", action="store_true", help="reuse existing compilation results")
    parser.add_argument("--process", action="store_true", help="only fork, kill and signal interfaces")
    parser.add_argument("--interface", action="append", default=[], help="select a named interface for build and run (repeatable)")
    parser.add_argument("--resume", action="store_true", help="continue an interrupted --reuse --run")
    parser.add_argument("--full", action="store_true", help="also run upstream definitions, nested, shell, behavior, functional and stress cases")
    parser.add_argument("--extra", action="store_true", help="only run the additional upstream cases")
    args = parser.parse_args()
    if (args.full or args.extra) and (args.process or args.interface or args.full and args.extra):
        parser.error("choose one suite or selection")
    if args.resume and not (args.reuse and args.run):
        parser.error("--resume requires --reuse --run")
    suite = None if args.reuse else sources()
    if args.process:
        work = work / "process"
    if args.interface:
        # Isolate subsets from the complete build and from one another.
        key = hashlib.sha256(",".join(sorted(set(args.interface))).encode()).hexdigest()[:16]
        work = work / ("selection-" + key)
    standard = work / "full" if args.full else work
    for extra in ([False, True] if args.full else [args.extra]):
        work = standard / "extra" if extra else standard
        for arch in (["aarch64", "x86_64"] if args.arch == "both" else [args.arch]):
            if suite:
                build(arch, suite, args.process, args.interface, extra)
            if args.run:
                exercise(arch, args.interface, args.resume, args.guests)
