"""Link a native Qt runtime and two independent clients from the staged Qt object files."""

import argparse
import hashlib
import shlex
import shutil
import struct
import subprocess
from pathlib import Path

root = Path(__file__).resolve().parents[3]
qt = root / "target/qt-sources"
here = Path(__file__).resolve().parent


def symbols(path):
    """Read ELF64 definitions and unresolved references, without host binutils."""
    b = path.read_bytes()
    off = struct.unpack_from("<Q", b, 40)[0]
    count = struct.unpack_from("<H", b, 60)[0]
    sections = [struct.unpack_from("<IIQQQQIIQQ", b, off + 64 * i) for i in range(count)]
    table = next(s for s in sections if s[1] == 2)
    names = sections[table[6]][4]
    for i in range(table[4], table[4] + table[5], 24):
        pos, info, _, index, value, _ = struct.unpack_from("<IBBHQQ", b, i)
        if pos and (info >> 4 or index and info & 15 in (1, 2)):
            start = names + pos
            yield b[start : b.index(b"\0", start)].decode(), info & 15, index, value


def address_taken(path):
    """AArch64 branch-only imports can use a veneer. Qt compares callback addresses."""
    b = path.read_bytes()
    off = struct.unpack_from("<Q", b, 40)[0]
    sections = [
        struct.unpack_from("<IIQQQQIIQQ", b, off + 64 * i)
        for i in range(struct.unpack_from("<H", b, 60)[0])
    ]
    result = set()
    for sec in sections:
        if sec[1] != 4:
            continue
        table = sections[sec[6]]
        names = sections[table[6]][4]
        for i in range(sec[4], sec[4] + sec[5], 24):
            kind, index = struct.unpack_from("<II", b, i + 8)
            if kind in (282, 283):  # JUMP26 / CALL26
                continue
            pos, _, _, sh = struct.unpack_from("<IBBH", b, table[4] + index * 24)
            if not sh and pos:
                start = names + pos
                result.add(b[start : b.index(b"\0", start)].decode())
    return result


def encode_got(path, slots):
    """Turn the x86 large-code-model GOT into indexed imports, resolved at _start."""
    b = bytearray(path.read_bytes())
    bounds = {s: v for s, _, _, v in symbols(path) if s in ("__got_start", "__got_end")}
    lo, hi = bounds["__got_start"], bounds["__got_end"]
    off = struct.unpack_from("<Q", b, 32)[0]
    for i in range(struct.unpack_from("<H", b, 56)[0]):
        kind, flags, pos, va, _, size = struct.unpack_from("<IIQQQQ", b, off + i * 56)
        if kind == 1 and flags & 2 and va <= lo < hi <= va + size:
            for at in range(pos + lo - va, pos + hi - va, 8):
                ptr = struct.unpack_from("<Q", b, at)[0]
                if ptr in slots:
                    struct.pack_into("<Q", b, at, (1 << 63) | slots[ptr])
            path.write_bytes(b)
            return
    raise ValueError("missing writable GOT")


def tag(path, identity=None):
    """Replace the reserved build-id note with a native dependency or provider record."""
    image = bytearray(path.read_bytes())
    off = struct.unpack_from("<Q", image, 32)[0]
    count = struct.unpack_from("<H", image, 56)[0]
    notes = [
        off + 56 * i for i in range(count) if struct.unpack_from("<I", image, off + 56 * i)[0] == 4
    ]
    if len(notes) != 1:
        raise ValueError("expected one reserved program note")
    at = notes[0]
    pos = struct.unpack_from("<Q", image, at + 8)[0]
    size = struct.unpack_from("<Q", image, at + 32)[0]
    if size != 80 or image[pos + 12 : pos + 16] != b"GNU\0":
        raise ValueError("unexpected link record")
    kind = 0x6F595201 if identity is None else 0x6F595202
    if identity is None:
        identity = hashlib.sha256(image).digest()
    struct.pack_into("<I", image, at, kind)
    image[pos + 16 : pos + 80] = b"libyarixqt.so.1".ljust(32, b"\0") + identity
    path.write_bytes(image)
    return identity


def link(arch):
    arm = arch == "aarch64"
    base = 0x200000 if arm else 0x400000000
    out = qt / ("shared-" + arch)
    out.mkdir(exist_ok=True)
    sdk = root / "target/qt-sdk" / arch
    ninja = shutil.which("ninja") or next((qt / "build-tools").glob("ninja-*.data/scripts/ninja"))
    ld = sdk / "ld.lld"
    cc = ["clang", "--target=" + arch + "-none-elf", "-ffreestanding", "-fno-stack-protector", "-O2"]
    if not arm:
        cc += ["-mno-red-zone", "-mcmodel=large"]

    def run(*args):
        subprocess.run(args, cwd=out, check=True)

    common = [
        "-static",
        "--build-id=0x" + "00" * 64,
        "--gc-sections",
        "-z",
        "max-page-size=4096",
        "-z",
        "separate-loadable-segments",
        "-e",
        "_start",
        "--eh-frame-hdr",
        "-T",
        root / "ports/qt/eh-frame.ld",
    ]
    libs = {}
    imports = {}
    kinds = {}
    for name, folder, binary in [
        ("featherpad", qt / ("editor-" + arch), "featherpad/featherpad"),
        ("focuswriter", root / "target/focuswriter" / ("native-" + arch), "focuswriter"),
    ]:
        text = subprocess.check_output([ninja, "-C", folder, "-t", "commands", name], text=True)
        args = shlex.split(text.splitlines()[-1])
        # Ninja lists project objects relative to its build directory.
        # Imported Qt plugin initializers, SDK objects and archives use absolute paths.
        objects = []
        for arg in args:
            if arg.endswith((".a", ".o")):
                if Path(arg).is_absolute():
                    libs[arg] = None
                else:
                    objects.append(folder / arg)
        run(ld, "-r", *objects, "-o", name + ".o")
        imports[name] = {s for s, _, idx, _ in symbols(out / (name + ".o")) if not idx}
        kinds.update({s: t for s, t, idx, _ in symbols(folder / binary) if idx})
    # The two independent static links provide ELF symbol types, including
    # Qt symbols localized by hidden visibility. No runtime name lookup.
    needed = set.union(*imports.values()) | {"yarix_enter"}
    needed -= {"__init_array_start", "__init_array_end", "_GLOBAL_OFFSET_TABLE_"}
    funcs = sorted(s for s in needed if kinds.get(s) == 2 or s == "yarix_enter")
    data = sorted(needed - set(funcs))
    print(arch, len(funcs), "function slots,", len(data), "data imports", flush=True)
    run(*cc, "-c", here / "start.c", "-o", "start.o")
    # The exported function table lives in shared read-only pages.
    (out / "exports.S").write_text(
        '.section .rodata.yarix,"a"\n.balign 8\n.globl yarix_exports\nyarix_exports:\n'
        + "".join(f'.quad "{s}"\n' for s in funcs)
    )
    run(*cc, "-c", "exports.S", "-o", "exports.o")
    runtime = out / "libyarixqt.so.1"
    run(
        ld,
        *common,
        "--image-base=" + hex(base + 0x4000000),
        "--wrap=exit",
        "--wrap=main",
        "-u",
        "yarix_exports",
        *["-u" + s for s in data],
        "start.o",
        "exports.o",
        "--start-group",
        *libs,
        "--end-group",
        "-o",
        runtime,
    )
    exported = {s: v for s, _, idx, v in symbols(runtime) if idx}
    table = exported["yarix_exports"]
    slots = {exported[s]: i for i, s in enumerate(funcs)}
    identity = tag(runtime)
    # Address-taken symbols must retain the provider address: QObject::connect
    # compares member pointers against those compiled into its metaobject.
    for name, syms in imports.items():
        defines = ["-DHAS_EXCEPTIONS"] if "__cxa_throw" in syms else []
        run(
            *cc,
            "-DCLIENT",
            f"-DEXPORT_COUNT={len(funcs)}",
            *defines,
            "-c",
            here / "start.c",
            "-o",
            "client.o",
        )
        direct = address_taken(out / (name + ".o")) if arm else set(funcs)
        definitions = [
            f'"{s}" = {exported[s]:#x};' for s in sorted((direct | set(data)) & needed) if s in exported
        ]
        if not arm:
            definitions += ["__got_start = ADDR(.got);", "__got_end = ADDR(.got) + SIZEOF(.got);"]
        (out / "data.ld").write_text("\n".join(definitions) + "\n")
        asm = [".text"]
        for i, s in enumerate(funcs):
            if s in direct or (s not in syms and s != "yarix_enter"):
                continue
            asm += [f'.globl "{s}"', f'"{s}":']
            asm += [
                f"adrp x16, yarix_exports+{i * 8}",
                f"ldr x16,[x16,:lo12:yarix_exports+{i * 8}]",
                "br x16",
            ]
        (out / "plt.S").write_text("\n".join(asm) + "\n")
        run(*cc, "-c", "plt.S", "-o", "plt.o")
        run(
            ld,
            *common,
            "--image-base=" + hex(base),
            "--defsym=yarix_exports=" + hex(table),
            "client.o",
            name + ".o",
            "plt.o",
            "data.ld",
            "-o",
            name,
        )
        if not arm:
            encode_got(out / name, slots)
        tag(out / name, identity)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    link(parser.parse_args().arch)
