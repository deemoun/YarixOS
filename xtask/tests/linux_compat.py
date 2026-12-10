"""Run Linux ELF acceptance checks in a built release guest."""
import argparse
from pathlib import Path
import subprocess
import tempfile

from guest_serial import root, wait_for


def run(arch, dn):
    with tempfile.TemporaryDirectory() as tmp:
        if arch == "arm64":
            disk = Path(tmp) / "data.img"
            with disk.open("wb") as f:
                f.truncate(64 << 20)
            args = ["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
                    "-kernel", "target/vibeos/release/kernel.bin", "-initrd", "target/vibeos/release/system.img",
                    "-global", "virtio-mmio.force-legacy=false", "-device", "virtio-rng-device",
                    "-drive", f"if=none,id=d,format=raw,file={disk}", "-device", "virtio-blk-device,drive=d",
                    "-append", "net=off"]
            if dn:
                if not (root / "Shared/dn").is_file():
                    raise ValueError("--dn requires the ARM64 Linux executable in Shared/dn")
                args += ["-fsdev", "local,id=shared,path=Shared,security_model=none,readonly=on",
                         "-device", "virtio-9p-device,fsdev=shared,mount_tag=shared"]
        else:
            args = ["qemu-system-x86_64", "-machine", "q35", "-boot", "d",
                    "-cdrom", "target/x86-native/YarixOS-x86_64.iso"]
        args += ["-m", "512", "-accel", "tcg", "-nic", "none", "-display", "none",
                 "-serial", "stdio", "-monitor", "none"]
        guest = subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT)

        def check(command, output):
            # Both output and exit status must come from execution rather than shell echo.
            guest.stdin.write((command + "; printf '\\ncompat-%s-%d\\n' done $?\r").encode())
            guest.stdin.flush()
            wait_for(guest, b"compat-done-0", output.encode())

        try:
            wait_for(guest, b"$ ")
            suffix = "aarch64" if arch == "arm64" else arch
            check("linuxrun /examples/linux/hello-" + suffix, "Linux hello")
            if arch == "arm64":
                bb = "linuxrun /linux/bin/busybox"
                check(bb + " echo Linux-userspace", "\nLinux-userspace\r\n")
                check(bb + " uname -n", "\nyarix\r\n")
                check(bb + " cat /proc/sys/kernel/osrelease", "-yarix\r\n")
                check(bb + " readlink /proc/self/fd/0", "\n/dev/tty\r\n")
                check(bb + " uptime", "load average")
                check(bb + " cat /proc/meminfo", "\nMemAvailable: ")
                check(bb + " cat /proc/self/status", "\nVmRSS: ")
                check(bb + " ls /examples/dos", "COLOR.EXE")
                check(bb + " cat /examples/dos/RUN.BAT | " + bb + " wc -c", "\n22\r\n")
                check("cd /data; " + bb + " mkdir compat-dir; " + bb + " ls -1 --color=never .", "\ncompat-dir")
                if dn:
                    check("linuxrun /shared/dn --version", "Directory Navigator ")
            print(f"{arch} Linux compatibility checks passed")
        finally:
            guest.kill()
            guest.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("arm64", "x86_64"))
    parser.add_argument("--dn", action="store_true", help="also launch Shared/dn on ARM64")
    options = parser.parse_args()
    if options.dn and options.arch != "arm64":
        parser.error("--dn uses the ARM64 runtime")
    run(options.arch, options.dn)
