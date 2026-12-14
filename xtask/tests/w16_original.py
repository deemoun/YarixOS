"""Run a locally supplied 3.11 Notepad in a disposable guest. Never package it."""
import argparse
import subprocess
import time
from pathlib import Path
from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def pointer_test(guest, monitor, work):
    """Click menus at 100% scale on the ARM64 test desktop."""
    def launch(options):
        guest.stdin.write(f"w16run --probe {options} /data/original.exe && echo mouse-done\r".encode())
        guest.stdin.flush()
        wait_for(guest, b"w16run: window shown")
        time.sleep(.6)
        return screenshot(monitor, work / ("editor" + options + ".ppm"))

    def move(dx, dy):
        while dx or dy:
            x = max(-80, min(80, dx))
            y = max(-80, min(80, dy))
            monitor.sendall(f"mouse_move {x} {y}\n".encode())
            dx -= x
            dy -= y
            time.sleep(.06)

    def click(x, y):
        nonlocal position
        move(x - position[0], y - position[1])
        position = (x, y)
        monitor.sendall(b"mouse_button 1\n")
        time.sleep(.2)
        monitor.sendall(b"mouse_button 0\n")
        time.sleep(.55)

    classic = launch("")
    white = bytes.fromhex("ffffff")
    assert classic.count(white) > 180_000, "expected a white document"
    width, height = map(int, (work / "editor.ppm").read_bytes().split(b"\n", 2)[1].split())
    move(-width - 100, -height - 100)
    position = (0, 0)
    left, top = width // 2 - 310, height // 2 - 249
    for x, y, name in [(16, 134, "Page Setup"), (142, 94, "About")]:
        click(left + x, top + 11)
        click(left + x + 15, top + y)
        wait_for(guest, b"w16run: window shown")
        pixels = screenshot(monitor, work / (name.replace(" ", "") + ".ppm"))
        assert pixels.count(bytes.fromhex("c0c0c0")) > 25_000, name
        monitor.sendall(b"sendkey esc 60\n")
        wait_for(guest, b"w16run: awaiting input")
    monitor.sendall(b"sendkey alt-f4 60\n")
    wait_for(guest, b"mouse-done")
    native = launch("--native")
    assert native.count(white) < 50_000, "expected native dark editor"
    monitor.sendall(b"sendkey alt-f4 60\n")
    wait_for(guest, b"mouse-done")
    print("Original editor pointer, classic palette and native fallback passed")


def run(path, arch, pointer=False):
    def seed(disk):
        subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk,
                        path, "/original.exe"], check=True)

    with guest_session(arch, profile="debug", seed=seed, mouse=pointer) as (guest, monitor, work):
        if pointer:
            return pointer_test(guest, monitor, work)

        def command(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        def keys(*names):
            for name in names:
                monitor.sendall(f"sendkey {name} 60\n".encode())
                time.sleep(.28)

        def frame(step, dialog=False):
            print(step, flush=True)
            wait_for(guest, b"w16run: window shown" if dialog else b"w16run: awaiting input")
            time.sleep(.65)
            screenshot(monitor, work / (step + ".ppm"))

        command("w16run --probe /data/original.exe && echo original-done")
        frame("editor", True)

        def menu(letter, index):
            keys("alt-" + letter, *(["down"] * index), "ret")

        for letter, index, name in [("h", 4, "about"), ("f", 7, "print-setup"),
                                    ("f", 5, "print"), ("f", 6, "page-setup"),
                                    ("f", 2, "cancel-open"), ("f", 4, "cancel-save")]:
            menu(letter, index)
            frame(name, True)
            keys("esc")
            frame(name + "-closed")
        keys("f5")
        frame("date")
        menu("e", 1)
        frame("undo")
        menu("e", 8)
        frame("wrapped")
        menu("e", 8)
        frame("unwrapped")
        keys(*"yarix", "ret", *"test", "alt-f", "down", "down", "down", "down", "ret")
        frame("save", True)
        keys("ret")
        frame("saved")
        keys("alt-f", "down", "ret")
        frame("new")
        keys("alt-f", "down", "down", "ret")
        frame("open", True)
        keys("down", "down", "ret")
        frame("reopened")
        menu("s", 1)
        keys(*"test", "ret", "esc", "f3", "esc")
        menu("e", 6)
        frame("select-all")
        menu("e", 3)
        frame("copy")
        keys("alt-f4")
        wait_for(guest, b"original-done")
        command("cat /data/home/NOTE.TXT; echo; echo verified")
        result = wait_for(guest, b"\nverified").replace(b"\r", b"")
        assert b"yarix\ntest\n" in result, result
        # Read the selection copied after Open via a second NE application.
        command("w16run /examples/w16/edit.exe; echo $?")
        frame("clipboard", True)
        keys("ctrl-a", "ctrl-v", "alt-f4")
        wait_for(guest, b"\n11" + (b"\n" if arch == "x86_64" else b"\r\n"))
        print(arch, "original editor save, reopen and clipboard passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    parser.add_argument("--arch", choices=("aarch64", "x86_64"), default="aarch64")
    parser.add_argument("--pointer", action="store_true", help="ARM64 mouse and palette check")
    args = parser.parse_args()
    if args.pointer and args.arch != "aarch64":
        parser.error("--pointer requires the ARM64 test desktop")
    run(args.path, args.arch, args.pointer)
