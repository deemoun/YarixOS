"""Cross-build the libdbus 1.16.2 client for the static YarixOS Qt SDK."""
import argparse
from pathlib import Path
import re
import shutil
import subprocess

PORT = Path(__file__).resolve().parent
ROOT = PORT.parents[2]
# Both guests use the LP64 data model.
HEADER_VALUES = {
    "DBUS_INT64_TYPE": "long", "DBUS_INT64_MODIFIER": "l",
    "DBUS_INT64_CONSTANT": "val##L", "DBUS_UINT64_CONSTANT": "val##UL",
    "DBUS_INT32_TYPE": "int", "DBUS_INT16_TYPE": "short", "DBUS_SIZEOF_VOID_P": "8",
    "DBUS_MAJOR_VERSION": "1", "DBUS_MINOR_VERSION": "16", "DBUS_MICRO_VERSION": "2",
    "DBUS_VERSION": "1.16.2",
}
UNIX_SOURCES = [
    "dbus-uuidgen.c", "dbus-server-unix.c", "dbus-file-unix.c", "dbus-pipe-unix.c",
    "dbus-sysdeps-pthread.c", "dbus-sysdeps-unix.c", "dbus-transport-unix.c", "dbus-userdb.c",
]

def build(arch, source):
    sdk = ROOT / "target/qt-sdk" / arch
    out = ROOT / "target/dbus-native" / arch
    # Apply port changes to a private copy so parallel architectures can build independently.
    patched = out / "source"
    shutil.copytree(source / "dbus", patched / "dbus", dirs_exist_ok=True)
    subprocess.run(["patch", "-s", "-p1", "-i", PORT / "upstream.patch"], cwd=patched, check=True)
    generated = out / "dbus/dbus-arch-deps.h"
    generated.parent.mkdir(parents=True, exist_ok=True)
    template = (source / "dbus/dbus-arch-deps.h.in").read_text()
    generated.write_text(re.sub(r"@(\w+)@", lambda m: HEADER_VALUES[m[1]], template))

    meson = (source / "dbus/meson.build").read_text()
    units = []
    for group in ("dbus_lib_sources", "dbus_shared_sources"):
        listing = meson.split(group + " = [", 1)[1].split("]", 1)[0]
        units.extend(re.findall(r"'([^']+\.c)'", listing))
    units.extend(UNIX_SOURCES)
    flags = [
        "clang", f"--target={arch}-none-elf", "-std=gnu11", "-ffreestanding", "-Os",
        "-ffunction-sections", "-fdata-sections", "-fno-stack-protector", "-femulated-tls",
        "-D__YARIXOS__", "-DDBUS_COMPILATION", "-D_GNU_SOURCE",
        "-I", PORT, "-I", out, "-I", source, "-I", sdk / "musl-headers/include",
        "-idirafter", ROOT / "sdk/c/include", "-I", patched / "dbus",
    ]
    if arch == "x86_64":
        flags.extend(["-mno-red-zone", "-mcmodel=large"])
    objects = []
    for unit in units:
        obj = out / (unit + ".o")
        subprocess.run([*flags, "-c", patched / "dbus" / unit, "-o", obj], check=True)
        objects.append(obj)

    prefix = out / "sdk"
    cmake = prefix / "lib/cmake/DBus1"
    cmake.mkdir(parents=True, exist_ok=True)
    subprocess.run([sdk / "llvm-ar", "rcs", prefix / "lib/libdbus-1.a", *objects], check=True)
    include = prefix / "include/dbus"
    include.mkdir(parents=True, exist_ok=True)
    for header in (source / "dbus").glob("*.h"):
        shutil.copyfile(header, include / header.name)
    shutil.copyfile(generated, include / generated.name)
    shutil.copyfile(PORT / "DBus1Config.cmake", cmake / "DBus1Config.cmake")
    (cmake / "DBus1ConfigVersion.cmake").write_text(
        'set(PACKAGE_VERSION "1.16.2")\n'
        'if(NOT PACKAGE_FIND_VERSION VERSION_GREATER PACKAGE_VERSION)\n'
        '    set(PACKAGE_VERSION_COMPATIBLE TRUE)\nendif()\n'
    )

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("source", type=Path)
    args = parser.parse_args()
    build(args.arch, args.source.resolve())
