"""Native C and interactive shell regression tests in a disposable YarixOS guest."""
import argparse
from pathlib import Path
import subprocess
import tempfile
import time

from linux_qt import guest_session, root, wait_for


def run(arch):
    cc = root / "target/sdk" / arch / "bin/yarix-cc"
    with tempfile.TemporaryDirectory() as tmp:
        share = Path(tmp)
        programs = ["descriptors", "stdio", "paths", "processes", "posix", "fork_exec", "async_signal", "tty_vm", "vm_link", "fs_tty", "phase15_vm", "phase15", "phase16", "phase14", "posixcheck"]
        for name in programs:
            src = "ports/native10" if name == "posixcheck" else "sdk/c/tests"
            subprocess.run([cc, "-Os", "-s", root / src / (name + ".c"), "-o", share / name], check=True)
        with guest_session(arch, shared=share, memory=768) as (guest, _, _):
            def send(line):
                guest.stdin.write((line + "\n").encode())
                guest.stdin.flush()

            def check(line, marker=b"", status=0):
                send(line + "; echo rc-$?-end-$((30+7))")
                output = wait_for(guest, b"end-37")
                if line == "/data/tty_vm":
                    for row in output.splitlines():
                        if row.startswith((b"anon KiB", b"image KiB")):
                            print(arch, row.decode(), flush=True)
                if f"rc-{status}-end-37".encode() not in output or marker not in output:
                    raise RuntimeError(output[-1200:])
                print("PASS", arch, line, flush=True)

            check("cd /data")
            for name in programs:
                check(f"cp /shared/{name} . && chmod 755 {name}")
                args = " /data" if name == "paths" else ""
                marker = (name + " PASS").encode() if name in {"posixcheck", "tty_vm", "vm_link", "fs_tty", "phase15_vm", "phase15", "phase16", "phase14"} else b""
                check("/data/" + name + args, marker)
            send("sleep 20")
            time.sleep(0.35)
            guest.stdin.write(b"\x1a")
            guest.stdin.flush()
            wait_for(guest, b"Stopped", b"$ ")
            check("jobs", b"Stopped")
            check("bg && jobs", b"Running")
            check("kill -STOP $! && jobs", b"Stopped")
            check("kill -CONT $! && jobs", b"Running")
            check("kill $!")
            check("sleep 1 & fg $!")
            send("sleep 20 | cat")
            time.sleep(0.35)
            guest.stdin.write(b"\x1a")
            guest.stdin.flush()
            wait_for(guest, b"Stopped", b"$ ")
            check("jobs", b"Stopped")
            check("bg && kill $!")
            check("mkdir -p $HOME/bin && cp /bin/true $HOME/bin/mycmd && chmod 755 $HOME/bin/mycmd")
            check("""echo 'export PATH="$HOME/bin:$PATH"' > "$HOME/.profile" """)
            check("""echo 'export ORDER="$PATH:ready"' > "$HOME/.shrc" """)
            check('chmod 600 "$HOME/.profile" "$HOME/.shrc"')
            check("""sh -c 'test -z "$ORDER"'""")
            send("sh")
            wait_for(guest, b"YarixOS shell.", b"$ ")
            check("command -v mycmd", b"/bin/mycmd")
            check("""sh -c 'echo "$ORDER"; mycmd'""", b"/bin:/bin:ready")
            check("""LINUX_PATH=/linux/bin:/data/tools linuxrun /linux/bin/sh -c 'echo "$PATH"'""",
                  b"\n/linux/bin:/data/tools")
            check("sh -c 'exit 7' & a=$!; sh -c 'exit 8' & b=$!; wait $a $b", status=8)
            check("wait $a", status=127)
            check("sh -c 'exit 17' & last=$!; sleep 1; jobs")
            check("wait $last", status=17)
            check("sh -c 'exit 7' & wait")
            check("unset ORDER; chmod 666 $HOME/.shrc")
            send("sh")
            wait_for(guest, b"unsafe startup file owner or permissions", b"YarixOS shell.", b"$ ")
            check('test -z "$ORDER"')
            print("PASS", arch, "native and shell regression suite")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("aarch64", "x86_64"))
    run(parser.parse_args().arch)
