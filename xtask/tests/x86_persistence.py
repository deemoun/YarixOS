"""Boot the native ISO twice and recover ordinary file saves across a hard VM stop."""
import argparse
import struct
import hashlib
from pathlib import Path
import subprocess
import tempfile
import time
from x86_data import ROOT, provision, data_controller

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--fault", action="store_true", help="exercise the user-fault log on a temporary disk")
parser.add_argument("--nvme", action="store_true")
options = parser.parse_args()


def boot(disk, work, commands, *, unsupported=False):
    controller = data_controller(options.nvme)
    if unsupported:
        controller += ",logical_block_size=4096,physical_block_size=4096"
    serial = work / "serial"
    args = ["qemu-system-x86_64", "-machine", "q35", "-m", "768",
            "-accel", "tcg", "-nic", "none", "-display", "none", "-monitor", "none",
            "-no-reboot", "-serial", "stdio", "-boot", "d",
            "-cdrom", str(ROOT / "target/x86-native/YarixOS-x86_64.iso"),
            "-drive", f"id=userdata,if=none,format=raw,file={disk}",
            "-device", controller,
            "-debugcon", f"file:{work / 'debug.log'}"]
    with serial.open("wb") as output, subprocess.Popen(args, stdin=subprocess.PIPE, stdout=output) as vm:
        def prompt(offset):
            deadline = time.monotonic() + 45
            while time.monotonic() < deadline and vm.poll() is None:
                result = serial.read_bytes()[offset:].replace(b"\r", b"")
                if (b"yarix:/$ " if unsupported else b"yarix:/data$ ") in result:
                    return result
                time.sleep(0.1)
            raise RuntimeError((work / "debug.log").read_text(errors="replace") + serial.read_text(errors="replace"))
        try:
            prompt(0)
            if options.nvme:
                log = (work / "debug.log").read_text(errors="replace")
                if unsupported:
                    assert "unsupported LBA format" in log and "mounted yarix-fs" not in log, log
                    return
                assert "NVMe namespace 1:" in log and "mounted yarix-fs at /data" in log, log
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
    if options.fault:
        # Small static x86-64 ELF whose only instruction is UD2, in a disposable guest.
        fixture = scratch / "fault.elf"
        header = struct.pack("<16sHHIQQQIHHHHHH", b"\x7fELF\x02\x01\x01", 2, 62, 1,
                             0x400078, 64, 0, 0, 64, 56, 1, 0, 0, 0)
        segment = struct.pack("<IIQQQQQQ", 1, 5, 0, 0x400000, 0x400000, 122, 122, 4096)
        fixture.write_bytes(header + segment + b"\x0f\x0b")
        subprocess.run([ROOT / "target/debug/examples/yarix-fs", "put", disk, fixture, "/fault.elf"], check=True)
        boot(disk, scratch, [("linuxrun /linux/bin/env /data/fault.elf", b"yarix:/data$ "),
                             ("cat /data/log/last-crash.log", b"Fault pid=")])
        boot(disk, scratch, [("cat /data/log/last-crash.log", b"exception 6 error=")])
        print("PASS: user exception log survived restart")
    boot(disk, scratch, [("mkdir /data/Documents", b"yarix:/data$ "),
                         ("echo persistence-ok > /data/Documents/draft", b"yarix:/data$ "),
                         ("mv /data/Documents/draft /data/Documents/saved", b"yarix:/data$ "),
                         ("echo old > /data/Documents/temporary", b"yarix:/data$ "),
                         ("rm /data/Documents/temporary && echo removed-ok", b"\nremoved-ok\n")])
    boot(provision(path), scratch, [("cat /data/Documents/saved", b"\npersistence-ok\n"),
                                ("ls /data/Documents", b"saved")])
    print("PASS: file contents and rename survived a hard VM stop")
    if options.nvme:
        def digest():
            with disk.open("rb") as stream:
                return hashlib.file_digest(stream, "sha256").digest()

        before = digest()
        boot(disk, scratch, [], unsupported=True)
        assert digest() == before
        print("PASS: unsupported 4K namespace left unchanged")
