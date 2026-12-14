"""Exercise the shared desktop opener in a disposable, headless guest."""
import argparse
from pathlib import Path
import subprocess
import time

from guest_serial import root, wait_for
from linux_qt import guest_session


def run(arch, dn=None):
    def seed(disk):
        tool = root / "target/debug/examples/yarix-fs"
        if dn:
            subprocess.run([tool, "put", disk, dn, "/dn"], check=True)
        subprocess.run([tool, "mkdir", disk, "/desk"], check=True)
        subprocess.run([tool, "put", disk, root / "libs/apk/tests/fixtures/qa-1.apk",
                        "/package"], check=True)

    with guest_session(arch, seed=seed) as (guest, monitor, _):
        def command(line, expected):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()
            return wait_for(guest, expected.encode())

        command("echo hello > /data/desk/note; open --explain /data/desk/note", "handler: Editor")
        command("open --explain /data/package", "handler: APK Inspector")
        command("open /data/package", "apk: window shown")
        command("linuxrun /linux/bin/busybox sh -c 'open --explain /data/desk/note'", "handler: Editor")
        program = "/examples/linux/hello-" + arch
        command("open --explain " + program, "handler: Linux Shell")
        command("open " + program, "terminal: program exited with 0")
        command("files /data/desk &", "files: listed /data/desk")
        time.sleep(1)
        for key in ("n", "ret"):
            monitor.sendall(f"sendkey {key} 60\n".encode())
            time.sleep(.25)
        wait_for(guest, b"editor: opened /data/desk/note")
        if dn:
            command("open --explain /data/dn", "execute permission required")
        launch = "/bin/linuxrun /linux/bin/env /data/dn" if dn else "/bin/dn"
        command(f"cd /data/desk; terminal {launch} &", "terminal: first output painted")
        time.sleep(2)
        # Dismiss the first-run help and any recovery notice before selecting note.
        for key in ("esc", "esc", "down", "ret"):
            monitor.sendall(f"sendkey {key} 60\n".encode())
            time.sleep(.25)
        output = wait_for(guest, b"editor: opened /data/desk/note")
        output += command("sleep 1; echo probe-$((3+4))", "probe-7")
        if b"panic in pid" in output or b"compositor went away" in output:
            raise RuntimeError(output[-1500:])
        print(f"{arch}: content recognition, Files activation and guest Linux launch passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("aarch64", "x86_64"))
    parser.add_argument("--dn", type=Path, help="unmodified Linux DN executable for this guest")
    args = parser.parse_args()
    run(args.arch, args.dn)
