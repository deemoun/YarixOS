"""Verify Up-arrow recall and history across reboot using a disposable disk."""
import argparse
import socket
import time
from pathlib import Path
import subprocess
import tempfile

from guest_serial import root, wait_for


def boot(arch, disk, monitor=None):
    if arch == "arm64":
        args = ["qemu-system-aarch64", "-machine", "virt", "-cpu", "cortex-a72",
                "-kernel", "target/vibeos/release/kernel.bin", "-initrd", "target/vibeos/release/system.img",
                "-append", "net=off", "-global", "virtio-mmio.force-legacy=false",
                "-device", "virtio-blk-device,drive=d"]
    else:
        args = ["qemu-system-x86_64", "-machine", "q35", "-boot", "d",
                "-cdrom", "target/x86-native/YarixOS-x86_64.iso",
                "-device", "virtio-blk-pci,drive=d,disable-legacy=on"]
    if monitor is not None and arch == "arm64":
        args += ["-device", "virtio-gpu-device", "-device", "virtio-keyboard-device"]
    args += ["-drive", f"if=none,id=d,format=raw,file={disk}", "-accel", "tcg", "-m", "768" if arch == "x86_64" else "512",
             "-display", "none", "-nic", "none", "-serial", "stdio"]
    if monitor is None:
        args += ["-monitor", "none"]
    else:
        args += ["-chardev", f"socket,id=keys,fd={monitor.fileno()}", "-mon", "chardev=keys,mode=readline"]
    return subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, pass_fds=(() if monitor is None else (monitor.fileno(),)))


def send(guest, data):
    guest.stdin.write(data + b"\r")
    guest.stdin.flush()


def shared_windows(arch, disk):
    monitor, peer = socket.socketpair()
    with monitor, peer:
        guest = boot(arch, disk, peer)

        def keys(*names):
            for name in names:
                monitor.sendall(f"sendkey {name} 40\n".encode())
                time.sleep(0.09)

        def screen(expected):
            keys("ctrl-shift-f11")
            wait_for(guest, b"terminal: end of screen", expected)

        try:
            wait_for(guest, b"$ ", b"first frame on screen")
            for index in range(2):
                send(guest, b"terminal /bin/sh &")
                wait_for(guest, b"terminal: first output painted")
                if index == 0:
                    keys(*"echo", "spc", *"firstpane", "ret")
                    screen(b"|firstpane")
            # Type a new command after both windows already have a prompt.
            keys(*"echo", "spc", *"windowalpha", "ret")
            screen(b"|windowalpha")
            keys("alt-tab")
            time.sleep(0.3)
            screen(b"|firstpane")
            keys("ctrl-r", *"windowalpha", "tab", *"beta", "ret")
            screen(b"|windowalphabeta")
            keys("alt-tab")
            time.sleep(0.3)
            screen(b"|windowalpha")
            keys("ctrl-r", *"alphabeta", "ret")
            screen(b"|windowalphabeta")
        finally:
            guest.kill()
            guest.wait()


def verify(arch):
    with tempfile.TemporaryDirectory() as tmp:
        disk = Path(tmp) / "data.img"
        subprocess.run(["cargo", "xtask", "disk", "--image", str(disk), "mkfs", "--size", "64M"],
                       cwd=root, check=True)
        command = b"printf 'recalled-%s\\n' command"
        for first in (True, False):
            guest = boot(arch, disk)
            try:
                wait_for(guest, b"$ ")
                if first:
                    for tag in (b"older", b"newer"):
                        send(guest, b"printf 'lookup-%s\\n' " + tag)
                        wait_for(guest, b"lookup-" + tag, b"$ ")
                # Skip the prior sync command and recall the marker after reboot.
                send(guest, command if first else b"\x1b[A\x1b[A")
                wait_for(guest, b"recalled-command", b"$ ")
                if not first:
                    send(guest, b"\x12lookup-")
                    wait_for(guest, b"lookup-newer", b"$ ")
                    # The newer entry occurs twice after it was just executed.
                    send(guest, b"\x12lookup-\x12\x12")
                    wait_for(guest, b"lookup-older", b"$ ")
                    # A failed search and Ctrl+G must preserve the draft.
                    send(guest, b"printf 'draft-%s\\n' kept\x12absent-needle\x07")
                    wait_for(guest, b"draft-kept", b"$ ")
                    # Accept for editing, then change the argument before running.
                    send(guest, b"\x12lookup-\t-edited")
                    wait_for(guest, b"lookup-older-edited", b"$ ")
                    send(guest, b"history")
                    wait_for(guest, command, b"sync", b"$ ")
                send(guest, b"sync && printf 'saved-%s\\n' disk")
                wait_for(guest, b"saved-disk", b"$ ")
            finally:
                guest.kill()
                guest.wait()
        shared_windows(arch, disk)
    print(f"{arch}: history survived reboot and Ctrl+R found commands from another open window")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["arm64", "x86_64"])
    verify(parser.parse_args().arch)
