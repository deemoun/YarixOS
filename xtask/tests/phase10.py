"""Phase 10 native workloads in an isolated guest."""

import json
import statistics
import sys
import time

from linux_qt import guest_session, root, wait_for


def run(arch):
    if arch not in ("aarch64", "x86_64"):
        raise ValueError(arch)
    share = root / "target/native10" / arch
    with guest_session(arch, shared=share, memory=768) as (guest, _, _):

        def check(cmd, expected=b"", status=0):
            start = time.monotonic()
            guest.stdin.write((cmd + "; echo result-$?-end-$((5+5))\n").encode())
            guest.stdin.flush()
            log = wait_for(guest, b"end-10").replace(b"\r", b"")
            elapsed = round(1000 * (time.monotonic() - start), 2)
            assert f"result-{status}-end".encode() in log and expected in log, (
                cmd,
                log[-800:],
            )
            print("PASS", arch, cmd, flush=True)
            return elapsed

        for name in ("lua", "sqlite3", "posixcheck"):
            check(f"cp /shared/{name} /data/{name} && chmod 755 /data/{name}")
        check("/data/lua -v", b"5.4.7")
        check("/data/lua -e 'local n=0 for i=1,100 do n=n+i end print(n)'", b"5050")
        check("/data/lua -e 'assert(not pcall(error,42)) print(2^8+1)'", b"257")
        check("/data/lua -e 'print(math.sqrt(81)+math.fmod(7.25,2))'", b"10.25")
        check("/data/sqlite3 -version", b"3.49.1")
        check("/data/sqlite3 :memory: 'select 6*7;'", b"42")
        check("/data/sqlite3 /data/a.db 'create table t(a);insert into t values(79);'")
        check(
            "/data/sqlite3 /data/a.db 'begin;update t set a=20;rollback;select a+2 from t;'",
            b"81",
        )
        check("/data/sqlite3 /data/a.db 'pragma integrity_check;'", b"\nok\n")
        check("/data/posixcheck", b"posixcheck PASS")
        check("/data/lua -e 'error(123)'", b"123", 1)
        check("/data/sqlite3 /data/a.db 'select * from missing;'", b"no such table", 1)
        check("/data/sqlite3 /data/a.db 'select count(*) from t;'", b"\n1\n")
        if "--bench" in sys.argv:
            runs = {}
            for name, cmd, expected in [
                ("lua", "/data/lua -e 'print(72*2)'", b"144"),
                ("sqlite3", "/data/sqlite3 :memory: 'select 72*2;'", b"144"),
                ("posixcheck", "/data/posixcheck", b"posixcheck PASS"),
            ]:
                values = [check(cmd, expected) for _ in range(5)]
                runs[name] = {
                    "bytes": (share / name).stat().st_size,
                    "command": cmd,
                    "elapsed_ms": values,
                    "median_ms": statistics.median(values),
                }
            (share / "measurements.json").write_text(json.dumps(runs, indent=2) + "\n")


if __name__ == "__main__":
    run(sys.argv[1])
