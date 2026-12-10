"""Boot the native ISO twice and recover ordinary file saves across a hard VM stop."""
from pathlib import Path
import subprocess
import tempfile
import time
from x86_data import ROOT, provision


def boot(disk, work, commands):
    serial = work / "serial"
    args = ["qemu-system-x86_64", "-machine", "q35", "-m", "512",
            "-accel", "tcg", "-nic", "none", "-display", "none", "-monitor", "none",
            "-no-reboot", "-serial", "stdio", "-boot", "d",
            "-cdrom", str(ROOT / "target/x86-native/YarixOS-x86_64.iso"),
            "-drive", f"id=data,if=none,format=raw,file={disk}",
            "-device", "virtio-blk-pci,drive=data,disable-legacy=on"]
    with serial.open("wb") as output, subprocess.Popen(args, stdin=subprocess.PIPE, stdout=output) as vm:
        def prompt(offset):
            deadline = time.monotonic() + 45
            while time.monotonic() < deadline and vm.poll() is None:
                result = serial.read_bytes()[offset:].replace(b"\r", b"")
                if b"yarix:/data$ " in result:
                    return result
                time.sleep(0.1)
            raise RuntimeError(serial.read_text(errors="replace"))
        try:
            prompt(0)
            for command, expected in commands:
                offset = serial.stat().st_size
                vm.stdin.write(command.encode() + b"\r")
                vm.stdin.flush()
                result = prompt(offset)
                if expected not in result:
                    raise RuntimeError(repr(result))
        finally:
            vm.kill()


with tempfile.TemporaryDirectory() as name:
    scratch = Path(name)
    path = scratch / "home.img"
    disk = provision(path)
    boot(disk, scratch, [("mkdir /data/Documents", b"yarix:/data$ "),
                         ("echo persistence-ok > /data/Documents/draft", b"yarix:/data$ "),
                         ("mv /data/Documents/draft /data/Documents/saved", b"yarix:/data$ "),
                         ("echo old > /data/Documents/temporary", b"yarix:/data$ "),
                         ("rm /data/Documents/temporary && echo removed-ok", b"\nremoved-ok\n")])
    boot(provision(path), scratch, [("cat /data/Documents/saved", b"\npersistence-ok\n"),
                                ("ls /data/Documents", b"saved")])
    print("PASS: file contents and rename survived a hard VM stop")
