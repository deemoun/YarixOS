"""Verify that clean release artifacts contain no disposable YPKG public key."""

import argparse
import hashlib
import mmap
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def verify(path, key):
    with (
        path.open("rb") as stream,
        mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as blob,
    ):
        if blob.find(key) >= 0:
            raise ValueError(f"{path} still contains the test public key")
        if path.name == "system.img":
            magic, version, count, _, entries, names, _ = struct.unpack_from(
                "<8sIIQQQQ", blob
            )
            if (magic, version) != (b"VIBEIMG1", 1):
                raise ValueError(f"{path} is not a system image")
            for index in range(count):
                start, length = struct.unpack_from("<II", blob, entries + index * 32)
                if blob[names + start : names + start + length] == b"etc/ypkg.pub":
                    raise ValueError(f"{path} includes a package signing key")
        if path.name.startswith("YarixOS-"):
            expected = Path(str(path) + ".sha256").read_text().split()[0]
            if hashlib.sha256(blob).hexdigest() != expected:
                raise ValueError(f"{path} has an incorrect SHA-256 checksum")
    print("Verified", path.relative_to(ROOT))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("test_public_key", type=Path)
    key = parser.parse_args().test_public_key.read_bytes()
    if len(key) != 32:
        parser.error("expected a raw 32-byte public key")
    if (ROOT / "assets/etc/ypkg.pub").exists():
        parser.error("keyless release check requires assets/etc/ypkg.pub to be absent")
    arm = ROOT / "target/vibeos/release"
    x86 = ROOT / "target/x86-native"
    for image in (arm / "system.img", arm / "kernel.bin", x86 / "user/system.img"):
        verify(image, key)
    for extension in ("efi", "img", "iso"):
        verify(x86 / ("YarixOS-x86_64." + extension), key)
