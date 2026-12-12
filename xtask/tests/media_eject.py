"""Test desktop and tray ejection using a disposable two-partition guest disk."""
import argparse
from pathlib import Path
import tempfile
import time

from linux_qt import guest_session, screenshot, wait_for
from multi_media import disk_image


def check(arch, image):
    with guest_session(arch, backup_disk=image, mouse=True, memory=768) as (guest, monitor, tmp):
        def inventory():
            guest.stdin.write(b"ls /media; echo eject-done-$((2+3))\n")
            guest.stdin.flush()
            return wait_for(guest, b"eject-done-5")

        def event(line):
            monitor.sendall((line + "\n").encode())
            time.sleep(.06)

        def move(x, y):
            while x or y:
                dx = min(70, max(-70, x))
                dy = min(70, max(-70, y))
                event(f"mouse_move {dx} {dy}")
                x -= dx
                y -= dy

        def click(x, y):
            move(-1500, -1100)
            move(x, y)
            event("mouse_button 1")
            event("mouse_button 0")
            time.sleep(.8)

        def desktop_icons(stage):
            pixels = screenshot(monitor, tmp / f"{stage}.ppm")
            return b"".join(pixels[y*1280*3:(y*1280+116)*3] for y in range(80, 405))

        before = inventory()
        assert b"p1/" in before and b"p3/" in before, before
        time.sleep(2)
        mounted = desktop_icons("mounted")
        # Default desktop at 1280x800 without an audio device.
        click(972, 766)
        click(490, 274)
        click(562, 467)
        click(674, 399)  # Cancel the confirmation.
        cancelled = inventory()
        assert b"p1/" in cancelled and b"p3/" in cancelled, cancelled
        assert mounted == desktop_icons("cancelled")
        click(562, 467)
        click(768, 399)  # Confirm ejection of the whole disk.
        after = inventory()
        assert b"p1/" not in after and b"p3/" not in after, after
        time.sleep(3)
        assert mounted != desktop_icons("ejected")
        print(f"{arch}: cancelled and confirmed tray eject passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("btrfs", type=Path)
    parser.add_argument("ntfs", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        image = Path(tmp) / "media.img"
        disk_image(image, [args.btrfs, args.ntfs], gpt=True)
        for arch in ("aarch64", "x86_64"):
            check(arch, image)
