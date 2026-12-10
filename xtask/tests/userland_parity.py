"""Compare the shipped command set, launcher, app bundles and manuals across native images."""
import argparse
import struct
from pathlib import Path


def catalog(path, machine):
    image = path.read_bytes()
    magic, version, count, _, entries, names, _ = struct.unpack_from("<8sIIQQQQ", image)
    if (magic, version) != (b"VIBEIMG1", 1):
        raise ValueError(f"{path}: unknown system image")
    files = {}
    for i in range(count):
        start, length, offset, size, _ = struct.unpack_from("<IIQQQ", image, entries + i * 32)
        name = image[names + start:names + start + length].decode()
        if name == "bin/tests":
            continue  # Installed only in guest test images.
        if not (name.startswith(("bin/", "Applications/", "help/", "examples/")) or name == "etc/apps.conf"):
            continue
        data = image[offset:offset + size]
        if name.startswith("bin/") or "/bin/" in name:
            if data[:4] != b"\x7fELF" or int.from_bytes(data[18:20], "little") != machine:
                raise ValueError(f"{path}: wrong executable architecture for {name}")
            files[name] = None
        else:
            files[name] = data
    return files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arm_image", type=Path)
    parser.add_argument("x86_image", type=Path)
    args = parser.parse_args()
    arm = catalog(args.arm_image, 183)
    x86 = catalog(args.x86_image, 62)
    for name in sorted(arm.keys() | x86.keys()):
        if name not in arm or name not in x86 or arm[name] != x86[name]:
            parser.exit(1, f"Userland differs at {name}\n")
    commands = [name[4:] for name in arm if name.startswith("bin/")]
    if not commands:
        parser.exit(1, "Empty command catalog\n")
    for command in commands:
        if f"help/cmd-{command}.html" not in arm:
            parser.exit(1, f"Missing command manual for {command}\n")
    print(f"Verified {len(commands)} commands and {len(arm)} shared paths")


if __name__ == "__main__":
    main()
