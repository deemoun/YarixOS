"""Boot the x86 live ISO twice with a partitioned disposable data disk."""
from pathlib import Path
import subprocess
import tempfile

from guest_serial import wait_for
from physical_resize import fixture, root


def boot(disk, command):
    args = [
        "qemu-system-x86_64", "-cpu", "qemu64,+rdrand", "-machine", "q35",
        "-boot", "d", "-m", "768", "-cdrom", str(root / "target/x86-native/YarixOS-x86_64.iso"),
        "-device", "virtio-blk-pci,drive=data,disable-legacy=on",
        "-drive", f"if=none,id=data,format=raw,file={disk}",
        "-display", "none", "-nic", "none", "-serial", "stdio", "-monitor", "none",
    ]
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT) as guest:
        try:
            wait_for(guest, b"first frame on screen", b"$ ")
            guest.stdin.write((command + "; echo finished-$((3+4))\n").encode())
            guest.stdin.flush()
            return wait_for(guest, b"finished-7")
        finally:
            guest.kill()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        disk, neighbor, _ = fixture(Path(directory), "yarix-fs")
        output = boot(disk, "cat /data/hello | head -1; echo installation-marker > /data/install-test; sync")
        assert b"keep this file during resize" in output, output
        output = boot(disk, "cat /data/install-test")
        assert b"installation-marker" in output, output
        with disk.open("rb") as f:
            f.seek(16 << 20)
            assert f.read(1 << 20) == neighbor
        print("GPT data mounted, persisted across reboot, neighbor preserved")
