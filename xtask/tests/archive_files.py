"""Exercise the native archive tools and Archive Viewer on both release images."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from guest_serial import wait_for
from linux_qt import guest_session


def test_guest(arch, shared):
    with guest_session(arch, shared=shared, memory=768) as (guest, monitor, _):
        def run(command):
            guest.stdin.write((command + "; printf 'archive-test-%s\\n' finished\n").encode())
            guest.stdin.flush()
            return wait_for(guest, b"archive-test-finished").decode(errors="replace")

        run("mkdir /data/demo")
        run("mkdir /data/demo/empty")
        run("echo hello-archive >/data/demo/note.txt")
        assert "Created /data/demo.zip" in run("zip -r /data/demo.zip /data/demo")
        run("archive --list /data/demo.zip >/data/list")
        listing = run("cat /data/list")
        assert "demo/note.txt" in listing and "demo/empty/" in listing, listing
        assert "Archive Viewer" in run("open --explain /data/demo.zip")
        run("archive --extract /data/demo.zip /data/out")
        assert "hello-archive" in run("cat /data/out/demo/note.txt")
        assert "Archive Viewer" in run("open --explain /shared/sample.iso")
        run("open /shared/sample.iso")
        for _ in range(12):
            monitor.sendall(b"sendkey tab\n")
            time.sleep(0.25)
            monitor.sendall(b"sendkey ret\n")
            time.sleep(0.3)
            output = run('cat "/data/home/sample extracted/NOTES/README.TXT"')
            if "inside-the-iso" in output:
                break
        else:
            raise AssertionError(output)
        print(f"{arch}: ZIP round trip and ISO viewer extraction passed", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "src"
        shared = Path(tmp) / "shared"
        shared.mkdir()
        (source / "NOTES").mkdir(parents=True)
        (source / "NOTES/README.TXT").write_text("inside-the-iso\n")
        image = shared / "sample.iso"
        if shutil.which("hdiutil"):
            command = ["hdiutil", "makehybrid", "-iso", "-o", image, source]
        else:
            command = ["xorriso", "-as", "mkisofs", "-o", image, source]
        subprocess.run(command, check=True)
        for architecture in ("aarch64", "x86_64"):
            test_guest(architecture, shared)
