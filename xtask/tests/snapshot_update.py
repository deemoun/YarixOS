"""Sign a test update using a temporary key and boot an isolated ARM image copy."""
from pathlib import Path
import os
import re
import struct
import subprocess
import tempfile

from guest_serial import image, root, wait_for


def test_image(work):
    pack = root / "target/debug/examples/pack"
    seed, key = work / "seed", work / "public"
    seed.write_bytes(os.urandom(32))
    subprocess.run([pack, seed, "--public-key", key], check=True)
    # Append a new directory to the test copy only. Keep existing data offsets.
    data = bytearray((image / "system.img").read_bytes())
    magic, version, count, end, entries, names, length = struct.unpack_from("<8sIIQQQQ", data)
    assert magic == b"VIBEIMG1" and version == 1 and end == len(data)
    table = bytearray()
    paths = data[names:names + length]
    for i in range(count):
        record = data[entries+i*32:entries+(i+1)*32]
        start, n, offset, size, _ = struct.unpack("<IIQQQ", record)
        path = paths[start:start+n]
        if path == b"bin/module-version":
            (work / "program").write_bytes(data[offset:offset+size])
        if path != b"etc/update.pub":
            table.extend(record)
    subprocess.run([pack, seed, "module-version", "2", work / "program", work / "test.pkg"], check=True)
    name = b"etc/update.pub"
    table.extend(struct.pack("<IIQQQ", len(paths), len(name), end, 32, 0))
    paths.extend(name)
    data.extend(key.read_bytes())
    data.extend(table)
    data.extend(paths)
    data.extend(bytes(-len(data) % 4096))
    struct.pack_into("<IQQQQ", data, 12, len(table)//32, len(data), end+32, end+32+len(table), len(paths))
    (work / "system.img").write_bytes(data)


def run(work):
    test_image(work)
    tool = root / "target/debug/examples/yarix-fs"
    disk = work / "data.img"
    subprocess.run([tool, "mkfs", disk, "--size", "32M"], check=True)
    subprocess.run([tool, "put", disk, work / "test.pkg", "/test.pkg"], check=True)
    args = ["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
            "-kernel", image / "kernel.bin", "-initrd", work / "system.img", "-m", "512",
            "-global", "virtio-mmio.force-legacy=false", "-device", "virtio-rng-device",
            "-device", "virtio-gpu-device", "-device", "virtio-keyboard-device",
            "-device", "virtio-blk-device,drive=data", "-drive", f"if=none,id=data,format=raw,file={disk}",
            "-display", "none", "-serial", "stdio", "-monitor", "none", "-nic", "none"]
    def boot(command, recovery=False):
        options = args + (["-append", "data-ro"] if recovery else [])
        with subprocess.Popen(options, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as guest:
            try:
                wait_for(guest, b"$ ")
                guest.stdin.write(command + b"; echo update-$((2+2))-done\n")
                guest.stdin.flush()
                return wait_for(guest, b"update-4-done")
            finally:
                guest.kill()

    result = boot(b"update install /data/test.pkg; update status module-version; snapshot list")
    label = re.search(rb"pre-update-[0-9]+", result)
    assert label and b"module-version active=2" in result, result[-1500:]
    result = boot(b"snapshot rollback " + label.group() + b" --confirm", recovery=True)
    assert b"Rollback scheduled" in result, result[-1500:]
    result = boot(b"update status module-version")
    assert b"module-version active=0" in result, result[-1500:]
    subprocess.run([tool, "fsck", disk], check=True)
    print("PASS: signed install, automatic snapshot and ARM recovery to base version")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
