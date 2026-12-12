"""Read a fragmented file from a GPT exFAT partition made by the guest partitioner."""
import hashlib
from pathlib import Path
import struct
import subprocess
import tempfile

from ext_media import verify
from guest_serial import root, wait_for
from linux_qt import guest_session


def checksum(data, bits):
    value = 0
    for byte in data:
        value = (((value >> 1) | ((value & 1) << (bits - 1))) + byte) % (1 << bits)
    return value


def main():
    with tempfile.TemporaryDirectory() as tmp:
        image = Path(tmp) / "test.img"
        with guest_session("aarch64") as (guest, _, work):
            guest.stdin.write(b"partitioner --create /data/test.img exFAT:8; sync; echo ready-$((5+5))\n")
            guest.stdin.flush()
            wait_for(guest, b"ready-10")
            guest.kill()
            guest.wait()
            subprocess.run([root / "target/debug/examples/yarix-fs", "get", work / "data.img",
                            "/test.img", image], check=True)
        data = bytearray(image.read_bytes())
        base = struct.unpack_from("<Q", data, 1024 + 32)[0] * 512
        fat, _, heap, _, root_cluster = struct.unpack_from("<IIIII", data, base + 80)
        cluster_size = 512 << data[base + 109]
        def cluster(number):
            return base + heap * 512 + (number - 2) * cluster_size
        first, second = root_cluster + 1, root_cluster + 3
        name = "Fragmented.txt"
        payload = b"x" * cluster_size + b"second cluster"
        # Uninitialized stream bytes must read as zeros even when disk bytes are stale.
        total = len(payload) + 16
        records = bytearray(96)
        records[0:2] = bytes((0x85, 2))
        records[32:34] = bytes((0xc0, 1))
        records[35] = len(name)
        struct.pack_into("<H", records, 36, checksum(name.upper().encode("utf-16le"), 16))
        struct.pack_into("<Q", records, 40, len(payload))
        struct.pack_into("<IQ", records, 52, first, total)
        records[64] = 0xc1
        records[66:66+2*len(name)] = name.encode("utf-16le")
        struct.pack_into("<H", records, 2, checksum(records[:2]+records[4:], 16))
        data[cluster(root_cluster)+96:cluster(root_cluster)+192] = records
        for number, link in [(first, second), (second, 0xffffffff)]:
            struct.pack_into("<I", data, base + fat * 512 + number * 4, link)
            data[cluster(2)+(number-2)//8] |= 1 << ((number-2)%8)
        data[cluster(first):cluster(first)+cluster_size] = payload[:cluster_size]
        tail = payload[cluster_size:] + bytes([0xa5])*16
        data[cluster(second):cluster(second)+len(tail)] = tail
        image.write_bytes(data)
        digest = hashlib.sha256(payload + bytes(16)).hexdigest().encode()
        for arch in ["aarch64", "x86_64"]:
            verify(arch, image, digest.decode(), "exFAT", name)
            print(f"{arch}: GPT exFAT payload checksum matched", flush=True)


if __name__ == "__main__":
    main()
