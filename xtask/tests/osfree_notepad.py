"""Source-derived W16Run probes, not a build of osFree Notepad.

Use a checkout of https://github.com/osfree-project/notepad at
42ba3af9a2b00d3fcdab8a15c58eed350f9831f9. No third-party files enter the OS image.
"""
import argparse
from pathlib import Path
import re
import subprocess
import time
from struct import pack, pack_into
from tempfile import TemporaryDirectory

from guest_serial import root, wait_for
from linux_qt import guest_session
from w16_fixture import editor

# Win16 ABI ordinals, cross-checked with Mullion spec/{kernel,user}.spec.
STARTUP = {
    "RegisterWindowMessage": (2, 118), "GetProfileString": (1, 58),
    "GetProfileInt": (1, 57), "LoadIcon": (2, 174), "LoadCursor": (2, 173),
    "RegisterClass": (2, 57), "CreateWindow": (2, 41), "GetClientRect": (2, 33),
    "SendMessage": (2, 111), "ShowWindow": (2, 42), "UpdateWindow": (2, 124),
    "LoadAccelerators": (2, 177), "GetMessage": (2, 108),
    "TranslateAccelerator": (2, 178), "IsDialogMessage": (2, 90),
    "TranslateMessage": (2, 113), "DispatchMessage": (2, 114),
}


def resources(folder):
    defs = dict(re.findall(r"^#define\s+(\w+)\s+(0x[\da-fA-F]+|\d+)",
                           (folder / "notepad_res.h").read_text(), re.M))
    ids = {name: int(value, 0) for name, value in defs.items()}
    rc = (folder / "En.rc").read_text(encoding="cp1252")
    groups = re.findall(r'POPUP\s+"([^"]+)"\s*\{([^}]+)\}', rc)
    menu = bytearray(4)
    count = 0
    for i, (title, body) in enumerate(groups):
        menu.extend(pack("<H", 16 | (128 if i == len(groups)-1 else 0)))
        menu.extend(title.encode("cp1252") + b"\0")
        items = re.findall(r'MENUITEM\s+(?:SEPARATOR|"([^"]+)"\s*,\s*(\w+))', body)
        for j, (label, key) in enumerate(items):
            flags = (128 if j == len(items)-1 else 0) | (0 if key else 0x800)
            menu.extend(pack("<HH", flags, ids[key] if key else 0))
            menu.extend(label.replace(r"\t", "\t").encode("cp1252") + b"\0")
            count += bool(key)
    vk = {"VK_BACK": 8, "VK_F3": 114, "VK_F5": 116, "VK_INSERT": 45}
    source = (folder / "notepad.rc").read_text(encoding="cp1252")
    entries = re.findall(r'^\s*("\^[A-Z]"|VK_\w+),\s*(CMD_\w+)([^\n]*)', source, re.M)
    accel = bytearray()
    for i, (key, cmd, options) in enumerate(entries):
        flags = int("VIRTKEY" in options) + 4*("SHIFT" in options)
        flags += 8*("CONTROL" in options) + 16*("ALT" in options)
        value = vk[key] if key.startswith("VK") else ord(key[2])-64
        accel.extend(pack("<BHH", flags | (128 if i == len(entries)-1 else 0), value, ids[cmd]))
    assert len(groups) == 4 and len(entries) == 15 and count == 23, (len(groups), len(entries), count)
    print(f"Resource input: {len(groups)} menus, {count} commands, {len(entries)} accelerators")
    return [(0x8004, ids["MAIN_MENU"], menu), (0x8009, ids["ID_ACCEL"], accel)]


def startup_probe(folder):
    src = (folder / "main.c").read_text(encoding="cp1252")
    src = re.sub(r"/\*.*?\*/|//[^\n]*", "", src, flags=re.S)
    assert re.search(r"WinMain\([^)]*\)\s*\{[^()]+RegisterWindowMessage\(", src)
    image = editor()
    rows = []
    for name, (module, ordinal) in STARTUP.items():
        assert re.search(r"\b" + name + r"\s*\(", src), name
        rows.append(pack("<BBHHH", 3, 1, 4*len(rows), module, ordinal))
    # Link only. Never execute artificial import slots.
    data = b"\xff\xff\0\0"*len(rows)
    pack_into("<H", image, 194, len(data))
    body = data + pack("<H", len(rows)) + b"".join(rows)
    image[256:256+len(body)] = body
    return image


def resource_probe(folder):
    tables = resources(folder)
    image = editor(reference_ids=[n for _, n, _ in tables])
    directory = len(image)
    image.extend(bytes(4+20*len(tables)))
    pack_into("<HH", image, 164, directory-128, len(image)-128)
    for i, (kind, rid, data) in enumerate(tables):
        pack_into("<HHIHHHHI", image, directory+2+20*i, kind, 1, 0,
                  len(image), len(data), 0, 0x8000 | rid, 0)
        image.extend(data)
    return image


def run(folder, arch):
    with TemporaryDirectory() as tmp:
        files = {"startup.exe": startup_probe(folder), "resources.exe": resource_probe(folder)}
        def seed(disk):
            for name, content in files.items():
                path = Path(tmp) / name
                path.write_bytes(content)
                subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk,
                                path, "/" + name], check=True)
        with guest_session(arch, profile="debug", seed=seed) as (guest, monitor, _):
            def command(line, marker):
                guest.stdin.write((line+"\r").encode())
                guest.stdin.flush()
                return wait_for(guest, marker).decode(errors="replace").replace("\r", "")
            print(command("w16run --imports /data/startup.exe", b"yarix:/data$ "))
            print(command("w16run --inspect /data/startup.exe", b"yarix:/data$ "))
            command("w16run /data/resources.exe; echo $?", b"w16run: window shown")
            time.sleep(.5)
            for key in ("ctrl-a", "x", "y", "alt-f4"):
                monitor.sendall(f"sendkey {key} 60\n".encode())
                time.sleep(.35)
            output = wait_for(guest, b"yarix:/data$ ").replace(b"\r", b"")
            assert b"2" in output.splitlines(), output
            print(f"{arch}: resource load and two-byte edit passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--arch", default="aarch64", choices=["aarch64", "x86_64"])
    args = parser.parse_args()
    run(args.folder, args.arch)
