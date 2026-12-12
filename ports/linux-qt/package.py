"""Package a Debian Qt Analog Clock with its Linux libraries and the guest display plugin."""
import argparse
import hashlib
from pathlib import Path
import struct
import tarfile

def dependencies(path):
    data = path.read_bytes()
    table = struct.unpack_from("<Q", data, 40)[0]
    stride, count = struct.unpack_from("<HH", data, 58)
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, table + i * stride)
                for i in range(count)]
    dynamic = next(section for section in sections if section[1] == 6)
    strings = sections[dynamic[6]][4]
    for pos in range(dynamic[4], dynamic[4] + dynamic[5], 16):
        tag, offset = struct.unpack_from("<QQ", data, pos)
        if tag == 1:
            start = strings + offset
            yield data[start:data.index(0, start)].decode()

def package(root, plugin, output):
    clock = next(root.glob("usr/lib/*/qt5/examples/gui/analogclock/analogclock"))
    editor = next(root.glob("usr/lib/*/qt5/examples/widgets/mainwindows/application/application"))
    entries = {"editor": editor, "analogclock": clock, "platforms/libqyarix.so": plugin}
    provided = {"libc.so.6", "libm.so.6", "ld-linux-x86-64.so.2", "ld-linux-aarch64.so.1"}
    pending = list(entries.values())
    while pending:
        for name in dependencies(pending.pop()):
            dest = "lib/" + name
            if name in provided or dest in entries:
                continue
            candidates = [p for directory in ("usr/lib", "lib")
                          for p in (root / directory).glob("*/" + name) if p.is_file()]
            if not candidates:
                raise FileNotFoundError(name)
            entries[dest] = candidates[0]
            pending.append(candidates[0])
    for notice in (root / "usr/share/doc").glob("*/copyright"):
        if notice.is_file():
            entries["licenses/" + notice.parent.name] = notice
    with tarfile.open(output, "w:gz", format=tarfile.USTAR_FORMAT, dereference=True) as archive:
        for name, path in sorted(entries.items()):
            archive.add(path, arcname="QtClock/" + name, recursive=False)
    print(f"{output}: Analog Clock SHA-256 {hashlib.sha256(clock.read_bytes()).hexdigest()}")

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("sysroot", "plugin", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    package(args.sysroot, args.plugin, args.output)
