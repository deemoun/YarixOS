"""Edit an existing document, close FeatherPad, reopen it and verify both saves."""
import argparse
import socket
import subprocess
import tempfile
import time
from pathlib import Path

from guest_serial import wait_for


def verify(arch):
    arm = arch == "aarch64"
    if arm:
        args = ["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
                "-kernel", "target/vibeos/release/kernel.bin", "-initrd", "target/vibeos/release/system.img",
                "-append", "net=off", "-global", "virtio-mmio.force-legacy=false"]
        for device in ["gpu", "keyboard", "mouse", "rng"]:
            args.extend(["-device", f"virtio-{device}-device"])
    else:
        args = ["qemu-system-x86_64", "-machine", "q35", "-boot", "d",
                "-cdrom", "target/x86-native/YarixOS-x86_64.iso"]
    with tempfile.TemporaryDirectory() as tmp:
        disk = Path(tmp) / "data.img"
        subprocess.run(["target/debug/examples/yarix-fs", "mkfs", disk, "--size", "64M"], check=True)
        monitor, peer = socket.socketpair()
        with monitor, peer:
            device = "virtio-blk-device" if arm else "virtio-blk-pci,disable-legacy=on"
            args += ["-m", "768", "-drive", f"if=none,id=d,format=raw,file={disk}",
                     "-device", device + ",drive=d", "-nic", "none", "-display", "none",
                     "-serial", "stdio", "-chardev", f"socket,id=mon,fd={peer.fileno()}",
                     "-mon", "chardev=mon,mode=readline"]
            guest = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.STDOUT, pass_fds=(peer.fileno(),))
            def command(line):
                guest.stdin.write(line.encode() + b"\r")
                guest.stdin.flush()

            def send_keys(*keys):
                for key in keys:
                    monitor.sendall(f"sendkey {key} 60\n".encode())
                    time.sleep(0.2)

            def menu_edit():
                def snapshot(name):
                    path = Path(tmp) / (name + ".ppm")
                    monitor.sendall(f"screendump {path}\n".encode())
                    deadline = time.monotonic() + 5
                    while time.monotonic() < deadline:
                        if path.exists():
                            fields = path.read_bytes().split(b"\n", 3)
                            if len(fields) == 4:
                                width, height = map(int, fields[1].split())
                                if len(fields[3]) == width * height * 3:
                                    return width, height, fields[3]
                        time.sleep(0.05)
                    raise RuntimeError("Incomplete FeatherPad screenshot")

                width, height, base = snapshot("closed")
                # The fresh default editor is 700 pixels wide and centered.
                left = (width - 700) // 2
                top = next(y for y in range(height)
                           if base[3*(y*width+left+8):3*(y*width+left+9)] in (bytes([239])*3, bytes.fromhex("192836")))

                def move(dx, dy):
                    while dx or dy:
                        x, y = max(-80, min(dx, 80)), max(-80, min(dy, 80))
                        monitor.sendall(f"mouse_move {x} {y}\n".encode())
                        dx -= x
                        dy -= y
                        time.sleep(0.025)

                move(-width, -height)
                px, py = 0, 0

                def click(x, y):
                    nonlocal px, py
                    x, y = left + x, top + y
                    move(x - px, y - py)
                    px, py = x, y
                    monitor.sendall(b"mouse_button 1\n")
                    time.sleep(0.12)
                    monitor.sendall(b"mouse_button 0\n")
                    time.sleep(0.2)

                for title, x in [("File",17), ("Edit",59), ("Options",115), ("Search",178), ("Help",230)]:
                    click(x, 13)
                    opened = snapshot(title)
                    if title == "File":
                        snapshot_file = opened
                    _, _, pixels = opened
                    # Check the document area below the bar, excluding the title and cursor.
                    changed = sum(base[i] != pixels[i] for y in range(top+27, top+170)
                                  for i in range(3*(y*width+left), 3*(y*width+left+450), 3))
                    assert changed > 1000, f"{arch}: {title} menu did not open"
                    send_keys("esc")

                click(17, 13)
                click(100, 96)      # File > Recently Modified
                _, _, submenu = snapshot("submenu")
                # The submenu extends to the right of the File menu.
                _, _, file_menu = snapshot_file
                delta = sum(file_menu[i] != submenu[i] for y in range(top+50, top+190)
                            for i in range(3*(y*width+left+312), 3*(y*width+left+550), 3))
                assert delta > 200, f"{arch}: submenu did not open"
                send_keys("esc", "esc")

                click(59, 13)       # Edit
                click(108, 222)     # Select All
                send_keys(*"menus")
                click(17, 13)       # File
                click(48, 385)      # Save
                click(17, 13)
                send_keys("end", "ret")  # Quit at the bottom of the scrolling File menu

            try:
                wait_for(guest, b"$ ", b"first frame on screen")
                command("echo original > /data/home/Desktop/doc.txt")
                wait_for(guest, b"$ ")
                for prefix, expected in [("edit", "editoriginal"), ("r", "r")]:
                    command("/Applications/FeatherPad.app/bin/featherpad /data/home/Desktop/doc.txt")
                    wait_for(guest, b"propagateSizeHints")
                    time.sleep(1)
                    if prefix == "r":
                        send_keys("ctrl-shift", "ctrl-a", "ctrl-shift")
                    else:
                        send_keys("ctrl-home")
                    send_keys(*prefix)
                    if prefix == "r":
                        send_keys("ctrl-a", "ctrl-x", "ctrl-v")
                    send_keys("ctrl-s")
                    time.sleep(0.5)
                    send_keys("ctrl-q")
                    wait_for(guest, b"$ ")
                    command("cat /data/home/Desktop/doc.txt")
                    output = wait_for(guest, b"$ ")
                    assert expected.encode() in output.splitlines(), output
                command("/Applications/FeatherPad.app/bin/featherpad /data/home/Desktop/doc.txt")
                wait_for(guest, b"propagateSizeHints")
                time.sleep(1)
                menu_edit()
                wait_for(guest, b"$ ")
                command("cat /data/home/Desktop/doc.txt; echo")
                data = wait_for(guest, b"$ ")
                assert b"menus" in data.splitlines(), data
                command("/Applications/FeatherPad.app/bin/featherpad /data/home/Desktop/doc.txt")
                wait_for(guest, b"propagateSizeHints")
                time.sleep(1)
                send_keys("ctrl-shift-s")
                time.sleep(1)
                send_keys("ctrl-a")
                send_keys(*"saved", "dot", *"txt")
                send_keys("ret")
                time.sleep(1)
                send_keys("ctrl-q")
                wait_for(guest, b"$ ")
                command("cat /data/home/Desktop/saved.txt; echo")
                saved = wait_for(guest, b"$ ")
                assert b"menus" in saved.splitlines(), saved
                print(f"{arch}: Desktop Save As, menus and keyboard edits passed", flush=True)
                if not arm:
                    # Open the panel power menu at the lower-right corner.
                    for _ in range(32):
                        monitor.sendall(b"mouse_move 80 80\n")
                        time.sleep(.025)
                    monitor.sendall(b"mouse_move -23 -23\n")
                    time.sleep(.2)
                    monitor.sendall(b"mouse_button 1\n")
                    time.sleep(.15)
                    monitor.sendall(b"mouse_button 0\n")
                    time.sleep(.2)
                    # Explicitly navigate to the final (Shut down) item.
                    send_keys(*(["down"] * 6), "ret")
                    assert guest.wait(timeout=15) == 0
                    print(f"{arch}: ISO desktop shut down the VM")
            finally:
                guest.kill()
                guest.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    verify(parser.parse_args().arch)
