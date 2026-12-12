"""Run upstream Bookworm binaries in disposable guests. Pass arch and package directory."""
import shutil
import sys
import tempfile
import time
from pathlib import Path
from linux_qt import guest_session, wait_for
from guest_serial import root


def run(arch, packages):
    cpu = "arm64" if arch == "aarch64" else "amd64"
    with tempfile.TemporaryDirectory() as tmp:
        shared = Path(tmp)
        for name in ("hexyl", "tree", "jq", "libjq1", "libonig5"):
            shutil.copyfile(next(packages.glob(f"{name}_*_{cpu}.deb")), shared / (name + ".deb"))
        dbus = next((root / f"target/linux-qt/deb-{cpu}").glob("dbus-bin_*.deb"))
        shutil.copyfile(dbus, shared / "dbus.deb")
        with guest_session(arch, memory=1024, shared=shared) as (g, monitor, _):
            def command(line, expected):
                g.stdin.write((line + "; echo deb-end\r").encode())
                g.stdin.flush()
                data = wait_for(g, b"\ndeb-end").decode(errors="replace").replace("\r", "")
                print(data[-1000:], flush=True)
                assert expected in data.split("; echo deb-end")[-1], data

            def keys(*names):
                for name in names:
                    monitor.sendall(f"sendkey {name} 60\n".encode())
                    time.sleep(.18)

            command("mkdir /data/incomplete; cp /shared/jq.deb /data/incomplete/jq.deb; appctl install /data/incomplete/jq.deb", "Missing libjq")
            command("stat /data/Applications/deb.jq.app", "no such file or directory")
            g.stdin.write(b"files /shared &\r"); g.stdin.flush()
            wait_for(g, b"window shown")
            time.sleep(.8)
            keys("j", "ret")
            time.sleep(2)
            keys("y")
            wait_for(g, b"terminal: program exited with 0")
            command("appctl list", "deb.jq")
            for pkg, entry in [("tree", "tree"), ("hexyl", "hexyl"), ("dbus", "dbus-send")]:
                command(f"appctl install /shared/{pkg}.deb {entry}", "Installed /data/Applications/")
            manifest = "/data/Applications/deb.jq.app/app.json"
            document = "/data/home/package info.json"
            command(f"cp {manifest} '{document}'; appctl configure deb.jq file .; echo configured=$?", "configured=0")
            command("appctl configure deb.hexyl file -n 16; echo configured=$?", "configured=0")
            def shell(script, expected):
                command("linuxrun /linux/bin/busybox sh -c '" + script + "'", expected)
            app = "/data/Applications/deb."
            shell(f'cat "{document}" | jq -r .id', "\ndeb.jq")
            shell(f'{app}hexyl.app/bin/hexyl --color never -n 4 {app}jq.app/bin/jq', "7f 45 4c 46")
            shell(f'tree /data/home', r"package\ info.json")
            shell(f'{app}dbus-bin.app/bin/dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListNames', 'string "org.freedesktop.DBus"')
            for name in ("jq", "hexyl"):
                keys("alt-f1", *name, "ret")
                time.sleep(1)
                keys("p", "ret")
                wait_for(g, b"terminal: program exited with 0")
                keys("esc")

            # Start with only jq registered for file activation, so the context menu
            # has one Linux viewer irrespective of directory enumeration order.
            command("appctl configure deb.hexyl arguments; echo configured=$?", "configured=0")
            g.stdin.write(b"files /data/home &\r"); g.stdin.flush()
            wait_for(g, b"window shown")
            time.sleep(.8)
            keys("p", "shift-f10")
            time.sleep(.4)
            keys("down", "down", "down", "ret")
            wait_for(g, b"terminal: program exited with 0")

            print(arch, "passed", flush=True)


if __name__ == "__main__":
    run(sys.argv[1], Path(sys.argv[2]))
