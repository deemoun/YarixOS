"""Compare the shipped command set, launcher, app bundles and manuals across native images."""
import argparse
import io
import struct
import tarfile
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
        if not (name.startswith(("bin/", "lib/libyarixqt.", "Applications/", "help/", "share/man/", "examples/")) or name == "etc/apps.conf"):
            continue
        data = image[offset:offset + size]
        if name == "examples/linux/QtClock.tar.gz":
            # Both installers ship the same paths with target-specific Linux binaries.
            members = {}
            with tarfile.open(fileobj=io.BytesIO(data)) as archive:
                for item in archive:
                    if not item.isfile():
                        members[item.name] = (item.type, item.linkname)
                        continue
                    content = archive.extractfile(item).read()
                    if content.startswith(b"\x7fELF"):
                        if int.from_bytes(content[18:20], "little") != machine:
                            raise ValueError(f"{path}: wrong architecture for {item.name}")
                        content = None
                    members[item.name] = content
            files[name] = members
        elif name.startswith(("bin/", "lib/libyarixqt.")) or "/bin/" in name or name == "examples/dbus/qt-dbus-echo":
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
    entries = {}
    for line in arm["share/man/index"].decode().splitlines():
        name, stem, summary = line.split("\t")
        if name in entries or not summary:
            parser.exit(1, f"Invalid manual index entry for {name}\n")
        entries[name] = stem
        page = arm[f"share/man/man1/{stem}.1"].decode()
        if not page.startswith(f"{name}(1) — {summary}\n") or "\nSYNTAX\n" not in page:
            parser.exit(1, f"Invalid terminal manual for {name}\n")
        link = f'href="cmd-{stem}.html"'.encode()
        if not any(link in arm[f"help/{key}.html"] for key in ("commands", "builtins")):
            parser.exit(1, f"Unlinked desktop manual for {name}\n")
    for command in commands:
        if command not in entries:
            parser.exit(1, f"Missing terminal manual for {command}\n")
        if f"help/cmd-{command}.html" not in arm:
            parser.exit(1, f"Missing command manual for {command}\n")
    print(f"Verified {len(commands)} commands, {len(entries)} manuals and {len(arm)} shared paths")


if __name__ == "__main__":
    main()
