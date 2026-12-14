"""Generate tail-call stubs only for C functions the client object imports."""

import re
import struct
import sys
from pathlib import Path


def symbols(path, kind):
    data = Path(path).read_bytes()
    if data[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError(f"{path}: expected ELF64")
    shoff = struct.unpack_from("<Q", data, 40)[0]
    sections = [
        struct.unpack_from("<IIQQQQIIQQ", data, shoff + 64 * i)
        for i in range(struct.unpack_from("<H", data, 60)[0])
    ]
    for section in sections:
        if section[1] != kind:
            continue
        strings = sections[section[6]][4]
        for offset in range(section[4], section[4] + section[5], 24):
            name, info, _, index = struct.unpack_from("<IBBH", data, offset)
            if (kind == 2 and index == 0) or (
                kind == 11 and index and info in (18, 34)
            ):
                start = strings + name
                yield data[start : data.index(0, start)].decode()


def generate(arch, tmp, paths, cxx=False):
    needed = set(symbols(tmp / "program.o", 2))
    calls = []
    lines = [
        "#include <dlfcn.h>",
        "#include <stdio.h>",
        "extern int __real_main(int,char**);",
    ]
    metadata = []
    for path in paths:
        name = Path(path).name
        if (
            not re.fullmatch(r"[A-Za-z0-9_.-]+\.so(?:\.[0-9]+)?", name)
            or len(name) > 96
        ):
            raise ValueError(f"invalid library name {name}")
        header = Path(path).read_bytes()[:20]
        if header[16:20] != struct.pack(
            "<HH", 3, 62 if arch.startswith("x86") else 183
        ):
            raise ValueError(f"{name}: incompatible target")
        imports = sorted(needed.intersection(symbols(path, 11)))
        if not imports:
            continue
        metadata.append(" ".join([name, *imports]))
        calls.append(f'if (!(h=dlopen("{name}",RTLD_NOW))) goto fail;')
        for sym in imports:
            if not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", sym):
                raise ValueError("expected a C symbol")
            needed.remove(sym)
            slot = "__yarix_slot_" + sym
            lines.append(f"void *{slot};")
            jump = (
                f"jmp *{slot}(%rip)"
                if arch.startswith("x86")
                else f"adrp x16,{slot}; ldr x16,[x16,:lo12:{slot}]; br x16"
            )
            lines.append(
                f'__asm__(".text; .p2align 2; .global {sym}; .type {sym},%function; {sym}: {jump}");'
            )
            calls.append(f'if (!({slot}=dlsym(h,"{sym}"))) goto fail;')
    desc = "\n".join(metadata).encode()
    if not desc or len(desc) > 4096 or len(metadata) > 12:
        raise ValueError("expected 1-12 used libraries and up to 4096 bytes of imports")
    note = struct.pack("<III8s", 6, len(desc), 0x594C4942, b"YARIX") + desc
    (tmp / "note.S").write_text(
        '.section .note.yarix,"aR",%note\n.balign 4\n.byte '
        + ",".join(map(str, note))
        + "\n.balign 4\n"
    )
    lines += [
        "int yarix_bind_imports(void){void *h;"
        if cxx
        else "int __wrap_main(int argc,char**argv){void *h;",
        *calls,
        "return 0;" if cxx else "return __real_main(argc,argv);",
        "fail: puts(dlerror()); return 126;}",
    ]
    (tmp / "imports.c").write_text("\n".join(lines))


if __name__ == "__main__":
    generate(sys.argv[1], Path(sys.argv[2]), sys.argv[3:])
