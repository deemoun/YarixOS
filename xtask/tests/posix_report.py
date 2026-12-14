"""Summarize a completed open_posix.py both --full --run without merging retries."""
import csv
import json
import re
import subprocess

from open_posix import tag
from collections import Counter
from pathlib import Path

root = Path(__file__).resolve().parents[2]
full = root / "target/posix-upstream/full"


def outcomes(arch):
    rows = {}
    for folder in (full / arch, full / "extra" / arch):
        report = json.loads((folder / "report.json").read_text())
        results = json.loads((folder / "results.json").read_text())
        names = [name for stage, name in report.values() if stage in ("built", "script")]
        if len(set(names)) != len(names) or set(names) != results.keys():
            raise ValueError(f"incomplete or stale results in {folder}")
        for path, (stage, name) in report.items():
            if folder.parent == full:
                path = "conformance/interfaces/" + path
            if path in rows:
                raise ValueError(f"duplicate test {path}")
            if stage in ("built", "script"):
                status, log = results[name]
                if stage == "script":
                    status = "script " + status
                if re.search(r"(chmod|\./[^: ]+): out of memory", log):
                    status = "launch failed"
            elif stage == "build-only":
                status = "build-only pass"
            else:
                status = stage + " error"
            rows[path] = status
    return rows


def main():
    arm = outcomes("aarch64")
    pc = outcomes("x86_64")
    if arm.keys() != pc.keys():
        raise ValueError("different test selections")
    suite = full.parent / f"ltp-{tag}/testcases/open_posix_testsuite"
    discovered = set()
    for mode in ("--buildonly", "--runnable"):
        listing = subprocess.check_output(["sh", "scripts/locate-test", mode], cwd=suite, text=True)
        discovered.update(str(Path(line)) for line in listing.splitlines())
    if missing := discovered.difference(arm):
        raise ValueError(f"unattempted upstream cases: {sorted(missing)}")
    # Direct interface globbing also picks up two test framework sources.
    # Preserve those in the historical interface CSV only.
    for name, rows in (("ARM64", arm), ("x86_64", pc)):
        print(name, len(discovered), Counter(rows[path] for path in discovered))
    prefix = "conformance/interfaces/"
    with (root / "docs/posix-interface-results.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["Interface test", "ARM64", "x86_64"])
        for path in sorted(arm):
            if path.startswith(prefix) and path[len(prefix):].count("/") == 1 and path.endswith(".c"):
                writer.writerow([path[len(prefix):], arm[path], pc[path]])
    with (root / "docs/posix-full-results.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["Upstream case", "ARM64", "x86_64"])
        for path in sorted(discovered):
            writer.writerow([path, arm[path], pc[path]])


if __name__ == "__main__":
    main()
