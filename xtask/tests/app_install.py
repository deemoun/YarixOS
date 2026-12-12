"""Install guest applications on a disposable disk and exercise windowed rendering."""
from pathlib import Path
import io
import shutil
import sys
import tarfile
import tempfile
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def archive(name, content):
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w:gz") as tar:
        member = tarfile.TarInfo(name)
        member.size = len(content)
        tar.addfile(member, io.BytesIO(content))
    return data.getvalue()


def package(arch, program, path="./usr/bin/sample", name="sample"):
    control = f"Package: {name}\nVersion: 1.0\nArchitecture: {arch}\n".encode()
    data = bytearray(b"!<arch>\n")
    for name, body in [("debian-binary", b"2.0\n"), ("control.tar.gz", archive("./control", control)),
                       ("data.tar.gz", archive(path, program))]:
        data.extend(f"{name:<16}{0:<12}{0:<6}{0:<6}{100644:<8}{len(body):<10}`\n".encode())
        data.extend(body)
        if len(body) % 2:
            data.extend(b"\n")
    return data


def run(arch):
    cpu = "arm64" if arch == "aarch64" else "amd64"
    cache = root / f"target/linux-qt/deb-{cpu}"
    with tempfile.TemporaryDirectory() as folder:
        shared = Path(folder)
        program = (root / f"assets/examples/linux/hello-{arch}").read_bytes()
        (shared / "sample.deb").write_bytes(package(cpu, program))
        (shared / "bad.deb").write_bytes(package(cpu, program, "../escape"))
        (shared / "wrong.deb").write_bytes(package("i386", program))
        binary = (cache / "usr/bin/dbus-send").read_bytes()
        (shared / "missing").write_bytes(binary.replace(b"libdbus-1.so.3", b"libnope-1.so.3"))
        library = next((cache / "lib").glob("*/libdbus-1.so.3")).read_bytes()
        (shared / "alias.deb").write_bytes(package(cpu, library, "./usr/lib/libnope-1.so.3", "alias"))
        for name in ("libdbus-1-3", "dbus-bin"):
            shutil.copyfile(next(cache.glob(name + "_*.deb")), shared / (name + ".deb"))
        with guest_session(arch, memory=1024, shared=shared) as (guest, monitor, tmp):
            def command(line, expected):
                guest.stdin.write((line + "; echo install-end\r").encode())
                guest.stdin.flush()
                data = wait_for(guest, b"\ninstall-end").replace(b"\r", b"")
                print(data.decode(errors="replace")[-500:], flush=True)
                assert expected.encode() in data, data

            command("open --explain /shared/sample.deb", "Application Installer")
            command("appctl install /shared/wrong.deb", "Wrong architecture")
            command("appctl install /shared/bad.deb; echo status=$?", "status=1")
            command("appctl install /shared/sample.deb", "Installed /data/Applications/deb.sample.app")
            command("appctl install /shared/sample.deb; echo status=$?", "status=1")
            command("linuxrun /linux/bin/env /data/Applications/deb.sample.app/bin/sample", "Linux hello")
            guest.stdin.write(b"appctl run deb.sample\r")
            guest.stdin.flush()
            wait_for(guest, b"terminal: program exited with 0")
            command("cp /shared/missing /data/isolated-tool; appctl inspect /data/isolated-tool", "Missing libnope")
            command("appctl install /shared/alias.deb", "Installed /data/LinuxPackages/deb.alias")
            command("appctl install /shared/missing", "Bundling libnope-1.so.3")
            command("stat /data/Applications/linux.missing.app/lib/libnope-1.so.3; echo found=$?", "found=0")
            command("appctl install /shared/dbus-bin.deb dbus-send", "Installed /data/Applications/deb.dbus-bin.app")
            command("linuxrun /linux/bin/env /data/Applications/deb.dbus-bin.app/bin/dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.ListNames", "method return")
            command("appctl install /shared/libdbus-1-3.deb", "Installed /data/LinuxPackages/")
            command("appctl install /Applications/Counter.app", "Installed /data/Applications/")
            command("appctl list", "deb.sample")
            command(f"cp /examples/linux/hello-{arch} /data/z; echo copied=$?", "copied=0")
            guest.stdin.write(b"terminal /bin/appctl prompt\r")
            guest.stdin.flush()
            time.sleep(2)
            for key in ("slash", "d", "a", "t", "a", "slash", "z", "ret"):
                monitor.sendall(f"sendkey {key} 70\n".encode())
                time.sleep(.25)
            time.sleep(1)
            monitor.sendall(b"sendkey y 70\n")
            wait_for(guest, b"terminal: program exited with 0")
            command("appctl list", "linux.z")
            command("game3d --bench", " FPS")
            guest.stdin.write(b"game3d\r")
            guest.stdin.flush()
            time.sleep(2)
            frames = [screenshot(monitor, tmp / f"cube{i}.ppm") for i in range(2)]
            assert frames[0] != frames[1]
            assert any(frame.count(bytes.fromhex(c)) > 100 for c in
                       ("38d4bd", "ffb244", "618dff", "fc6576", "b084fd", "5ee6ff") for frame in frames)
            monitor.sendall(b"sendkey esc 70\n")
            command("echo resumed", "\nresumed")
            print(f"{arch} install and game tests passed")


if __name__ == "__main__":
    run(sys.argv[1])
