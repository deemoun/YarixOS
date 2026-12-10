"""Boot a serial QEMU guest for isolated guest-to-guest network tests."""
import os
from pathlib import Path
import select
import subprocess
import time

root = Path(__file__).resolve().parents[2]
image = root / "target/vibeos/debug"


def build():
    subprocess.run(["cargo", "xtask", "build"], cwd=root, check=True)


def boot(wire, mac, bootargs=""):
    return subprocess.Popen([
        "qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
        "-accel", "tcg", "-m", "256", "-nodefaults", "-serial", "stdio",
        "-append", bootargs, "-monitor", "none", "-display", "none", "-kernel", image / "kernel.bin",
        "-initrd", image / "system.img", "-global", "virtio-mmio.force-legacy=false",
        "-device", "virtio-rng-device", "-device", "virtio-gpu-device",
        "-netdev", f"socket,id=n,fd={wire.fileno()}" if wire else "user,id=n,ipv4=off,ipv6=on",
        "-device", f"virtio-net-device,netdev=n,mac={mac}",
    ], pass_fds=(wire.fileno(),) if wire else (), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
       stderr=subprocess.STDOUT)


def wait_for(guest, marker, *additional):
    data = bytearray()
    deadline = time.monotonic() + 45
    while not all(item in data for item in (marker, *additional)):
        if time.monotonic() > deadline:
            raise RuntimeError(f"waiting for {(marker, *additional)!r}: {data[-3000:].decode(errors='replace')}")
        if select.select([guest.stdout], [], [], 1)[0]:
            chunk = os.read(guest.stdout.fileno(), 4096)
            if not chunk:
                raise RuntimeError(data.decode(errors="replace"))
            data.extend(chunk)


    return bytes(data)
