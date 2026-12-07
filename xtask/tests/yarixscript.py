"""Exercise open and closed apps, real toolkit input and cross-app waits in QEMU."""
from pathlib import Path
import subprocess
import tempfile

from guest_serial import build, image, wait_for


def check(guest, command, status=0):
    # Split the marker so the serial console's echo cannot satisfy the check.
    separator = " " if command.endswith("&") else "; "
    command += f"{separator}printf '\\nYS-%s-%d\\n' result $?\n"
    guest.stdin.write(command.encode())
    guest.stdin.flush()
    wait_for(guest, f"YS-result-{status}\r\n".encode())


def main():
    build()
    with tempfile.TemporaryDirectory() as tmp:
        disk = Path(tmp) / "data.img"
        with disk.open("wb") as f:
            f.truncate(64 << 20)
        cmd = [
            "qemu-system-aarch64", "-machine", "virt,gic-version=3", "-cpu", "cortex-a72",
            "-accel", "tcg", "-m", "512", "-nodefaults", "-serial", "stdio", "-monitor", "none",
            "-display", "none", "-kernel", image / "kernel.bin", "-initrd", image / "system.img",
            "-global", "virtio-mmio.force-legacy=false", "-device", "virtio-gpu-device",
            "-device", "virtio-keyboard-device", "-device", "virtio-tablet-device",
            "-drive", f"if=none,id=d,format=raw,file={disk}", "-device", "virtio-blk-device,drive=d",
        ]
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT) as guest:
            try:
                wait_for(guest, b"first frame on screen")
                check(guest, "ys /examples/counter.ys")
                check(guest, "ys inspect Counter | grep '@increment'")
                check(guest, "yarixscript /examples/calculator.ys")
                check(guest, "ys call Calculator result | grep 42")
                check(guest, "echo 'let e = launch(\"Editor\")' > /data/editor.ys")
                check(guest, "ys /data/editor.ys")
                check(guest, "echo hello > /data/notes.txt")
                check(guest, "ys /examples/edit-note.ys")
                check(guest, "grep 'Edited by YarixScript' /data/notes.txt")
                check(guest, "ys inspect Editor", 1)  # ambiguous instances
                check(guest, "echo 'launch(\"About\")' > /data/closed.ys")
                check(guest, "ys /data/closed.ys", 1)
                # A copied open executable obeys its new bundle's closed manifest.
                check(guest, "mkdir -p /data/Private.app/bin")
                check(guest, "cp /bin/counter /data/Private.app/bin/counter")
                check(guest, """sed 's/"open"/"closed"/' /Applications/Counter.app/app.json > /data/Private.app/app.json""")
                check(guest, """echo 'launch("/data/Private.app")' > /data/private.ys""")
                check(guest, "ys /data/private.ys", 1)
                check(guest, "YARIX_FUNCTIONS=closed /bin/counter &")
                check(guest, "ys call Counter value | grep 2")
                check(guest, "sh -c 'ys inspect Counter'", 1)  # ordinary children have no grant
                check(guest, "echo 'wait window(app: \"Missing\", timeout: 20ms)' > /data/wait.ys")
                check(guest, "ys /data/wait.ys", 1)
            finally:
                guest.kill()
    print("PASS: YarixScript discovery, input, app functions, permissions and window waits")


if __name__ == "__main__":
    main()
