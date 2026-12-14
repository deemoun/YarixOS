"""Exercise local Git, GNU nano and IPC on a disposable data volume."""

import argparse
import json
import time

from linux_qt import guest_session, root, wait_for


def run(arch):
    out = root / "target/unix" / arch
    share = out / "bin"
    with guest_session(arch, shared=share, memory=768) as (guest, _, _):

        def send(data):
            guest.stdin.write(data)
            guest.stdin.flush()

        def check(cmd, expected=b""):
            start = time.monotonic()
            send((cmd + "; echo rc-$?-done-$((6+7))\n").encode())
            log = wait_for(guest, b"done-13").replace(b"\r", b"")
            elapsed = round((time.monotonic() - start) * 1000, 2)
            print(arch, cmd, elapsed, log[-240:], flush=True)
            assert b"rc-0-done-13" in log and expected in log
            return elapsed

        for name in ["unixcheck", "compatcheck", "git", "git-hash-object", "nano"]:
            check(f"cp /shared/{name} /data/{name} && chmod 755 /data/{name}")
        check("cd /data")
        check("export PATH=/bin:/data")
        check("/data/unixcheck", b"UNIX PASS")
        check("/data/compatcheck", b"unicode PASS")
        check("/data/git --version", b"git version")
        check("/data/nano --version", b"--enable-utf8")
        check("echo hello > hello")
        check("/data/git init")
        oid = "ce013625030ba8dba906f756967f9e9ca394464a"
        check("/data/git-hash-object hello", oid.encode())
        check(
            "/data/git-hash-object --sha256 hello",
            b"2cf8d83d9ee29543b34a87727421fdecb7e3f3a183d337639025de576db9ebb4",
        )
        check("/data/git hash-object -w hello", oid.encode())
        check(f"/data/git cat-file blob {oid}", b"hello\n")
        check(f"/data/git cat-file -s {oid}", b"\n6\n")
        check("/data/git update-cache --add hello")
        check("/data/git write-tree", b"b4d01e9b0c4a9356736dfddf8830ba9a54f5271c")
        send(b"/data/nano note; echo rc-$?-done-$((6+7))\n")
        print(wait_for(guest, b"GNU nano")[-200:], flush=True)
        send("native Ж界\x7f中e\u0301\x18y\r".encode())
        assert b"rc-0-done-13" in wait_for(guest, b"done-13")
        check("cat note", "native Ж中e\u0301".encode())
        stats = {}
        for name in ["git", "nano"]:
            stats[name] = [check(f"/data/{name} --version") for _ in range(5)]
        stats["git-hash-object"] = [
            check("/data/git-hash-object hello", oid.encode()) for _ in range(5)
        ]
        (out / "measurements.json").write_text(json.dumps(stats, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    run(parser.parse_args().arch)
