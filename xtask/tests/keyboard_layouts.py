"""Switch layouts through the guest Settings UI and check text and persisted preferences."""
from pathlib import Path
import shutil
import sys
import tempfile
import time

from linux_qt import guest_session, screenshot, wait_for


def configure(arch, saved_disk):
    with guest_session(arch, mouse=True, memory=768) as (guest, monitor, work):
        def command(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        def key(name):
            monitor.sendall(f"sendkey {name} 80\n".encode())
            time.sleep(.25)

        command("settings --page Keyboard &")
        wait_for(guest, b"settings: window shown")
        time.sleep(.6)
        path = work / "keyboard.ppm"
        frame = screenshot(monitor, path)
        width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
        # Locate the first enabled switch (English) to anchor the other controls.
        pos = frame.find(bytes.fromhex("b8cfdf") * 14, width * 120 * 3)
        if pos < 0:
            raise RuntimeError("English layout switch missing")
        x0, y0 = pos // 3 % width, pos // 3 // width

        def move(dx, dy):
            while dx or dy:
                x, y = max(-80, min(80, dx)), max(-80, min(80, dy))
                monitor.sendall(f"mouse_move {x} {y}\n".encode())
                dx -= x
                dy -= y
                time.sleep(.035)

        def click(dx, dy):
            move(-width, -height)
            move(x0 + dx, y0 + dy)
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.09)
            monitor.sendall(b"mouse_button 0\n")
            time.sleep(.25)

        def prefs(*values):
            time.sleep(.8)
            command("cat /data/etc/desktop.conf; echo prefs-end")
            output = wait_for(guest, b"\nprefs-end").replace(b"\r", b"").splitlines()
            for value in values:
                assert value.encode() in output, (arch, value, output)

        click(-240, 330)  # Typing field
        key("ctrl-shift")
        key("q")
        wait_for(guest, 'test field "й"'.encode())
        key("ctrl-shift-c")
        key("shift-q")
        wait_for(guest, 'test field "йЙ"'.encode())
        key("ctrl-shift")
        prefs("keyboard = us")

        click(10, 118)  # Add French
        prefs("layouts = 7")
        click(-50, 195)  # Shortcut dropdown
        key("esc")
        key("down")
        prefs("layout_shortcut = 1")
        key("alt-shift")
        prefs("keyboard = ru")
        key("alt-shift")
        prefs("keyboard = fr")
        click(10, 118)  # Remove active French
        prefs("keyboard = us", "layouts = 3")
        # The extra layouts occupy the left column of the same three rows.
        click(-260, 10)
        prefs("layouts = 11")
        click(-240, 330)
        key("alt-shift")
        key("alt-shift")
        prefs("keyboard = zh")
        for name in ("n", "i", "1", "h", "a", "o", "spc"):
            key(name)
        wait_for(guest, 'test field "йЙ你好"'.encode())
        click(-260, 10)
        prefs("keyboard = us", "layouts = 3")
        for dy, lang, mask, physical, letter in [(64, "uk", 19, "s", "і"), (118, "be", 35, "o", "ў")]:
            click(-260, dy)
            prefs(f"layouts = {mask}")
            click(-240, 330)
            key("alt-shift")
            key("alt-shift")
            prefs(f"keyboard = {lang}")
            key(physical)
            wait_for(guest, (letter + '"').encode())
            click(-260, dy)
            prefs("keyboard = us", "layouts = 3")
        click(-50, 195)
        key("esc")
        key("down")
        prefs("layout_shortcut = 2")
        key("shift-shift_r")
        prefs("keyboard = ru")
        command("sync && echo disk-ready")
        wait_for(guest, b"\ndisk-ready")
        shutil.copyfile(work / "data.img", saved_disk)


def run(arch):
    with tempfile.TemporaryDirectory() as temp:
        disk = Path(temp) / "configured.img"
        configure(arch, disk)
        with guest_session(arch, seed=lambda dest: shutil.copyfile(disk, dest)) as (guest, monitor, _):
            monitor.sendall(b"sendkey shift-shift_r 80\n")
            time.sleep(1.2)
            guest.stdin.write(b"cat /data/etc/desktop.conf\r")
            guest.stdin.flush()
            wait_for(guest, b"keyboard = us", b"layouts = 3", b"layout_shortcut = 2")
        print(f"{arch}: typed Russian, Chinese 你好, Ukrainian and Belarusian, verified three shortcuts, added and removed French, restored settings on reboot")


if __name__ == "__main__":
    run(sys.argv[1])
