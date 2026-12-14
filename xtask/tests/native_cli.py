"""Compile a client through the staged SDK, then exercise the real ports in QEMU."""

import os
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from linux_qt import guest_session, root, wait_for


def run(arch):
    sdk = root / "target/sdk" / arch
    stage = root / "target/native-cli" / arch / "stage"
    pkg = (
        os.environ.get("YARIX_PKGCONF")
        or shutil.which("pkgconf")
        or root / "target/player-sources/pkgconf-2.3.0/build/bin/pkgconf"
    )
    env = dict(
        os.environ,
        YARIX_PKGCONF=str(pkg),
        YARIX_PKG_CONFIG_PATH=str(stage / "lib/pkgconfig"),
    )
    with tempfile.TemporaryDirectory() as tmp:
        share = Path(tmp)
        flags = subprocess.check_output(
            [sdk / "bin/yarix-pkg-config", "--cflags", "--libs", "zlib"],
            env=env,
            text=True,
        )
        subprocess.run(
            [
                sdk / "bin/yarix-cc",
                "-Os",
                "-s",
                root / "sdk/c/tests/native.c",
                *shlex.split(flags),
                "-o",
                share / "check",
            ],
            check=True,
        )
        for exe in (stage / "bin").iterdir():
            shutil.copy(exe, share / exe.name)
        shutil.copy(stage / "lib/pkgconfig/zlib.pc", share / "zlib.pc")
        for path in share.iterdir():
            if path.suffix == ".pc":
                continue
            b = path.read_bytes()
            assert b[:4] == b"\x7fELF" and b[18] == (183 if arch == "aarch64" else 62)
            print(path.name, len(b), flush=True)
        with guest_session(arch, shared=share, memory=768) as (guest, _, _):

            def check(cmd, expected=b"", status=0):
                guest.stdin.write((cmd + "; echo result-$?-end-$((5+5))\n").encode())
                guest.stdin.flush()
                log = wait_for(guest, b"end-10").replace(b"\r", b"")
                assert f"result-{status}-end".encode() in log and expected in log, log[
                    -1300:
                ]
                print("PASS", arch, cmd, flush=True)

            for name in ("check", "pkgconf", "minigzip", "gzjoin", "gzappend"):
                check(f"cp /shared/{name} /data/{name} && chmod 755 /data/{name}")
            check("/data/check", b"Native SDK PASS")
            check("/data/pkgconf --version", b"2.3.0")
            check("/data/pkgconf --modversion /shared/zlib.pc", b"1.3.1")
            check("/data/pkgconf --libs /shared/zlib.pc", b"-lz")
            check("echo first >/data/one && echo second >/data/two")
            check("/data/minigzip -c /data/one >/data/a.gz")
            check("/data/minigzip -c /data/two >/data/b.gz")
            check("/data/gzjoin /data/a.gz /data/b.gz >/data/both.gz")
            check("/data/minigzip -d -c /data/both.gz", b"first\nsecond")
            check("/data/gzappend /data/a.gz /data/two")
            check("/data/minigzip -d -c /data/a.gz", b"first\nsecond")


if __name__ == "__main__":
    run(sys.argv[1])
