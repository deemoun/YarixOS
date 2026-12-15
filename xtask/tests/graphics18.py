"""Boot the 2D fallback, or require verified VirGL readback with --gl."""
import argparse
import re
from linux_qt import guest_session, screenshot, wait_for


def run(gl):
    log = bytearray()
    expected = b"virgl: texture copy verified" if gl else b"virgl: unavailable"
    with guest_session("aarch64", profile="debug", bootargs="virgl=on fps perfpanel",
                       virgl=gl, boot_log=log) as (guest, monitor, work):
        assert expected in log, log.decode(errors="replace")
        print(next(line for line in log.decode(errors="replace").splitlines() if "virgl:" in line))
        if gl:
            mask = re.search(rb"blit mask (0x[0-9a-f]+)", log)
            assert mask and int(mask[1], 16) & 14 == 14, "device did not verify all three blits"
        wait_for(guest, b"staged ")
        pixels = screenshot(monitor, work / "frame.ppm")
        assert bytes.fromhex("73e9c6") in pixels[:1280*24*3], "FPS text missing"
        guest.stdin.write(b"gfxbench\r")
        guest.stdin.flush()
        print(wait_for(guest, b"scenes/s").decode(errors="replace"))
        for mode in ("", " --upscale"):
            for _ in range(3):
                guest.stdin.write(f"game3d --bench{mode}\r".encode())
                guest.stdin.flush()
                report = wait_for(guest, b" FPS")
                if gl and mode:
                    assert b"device scaling verified" in report, report
                print(report.decode(errors="replace"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--gl", action="store_true", help="require virtio-gpu-gl-pci and EGL")
    run(parser.parse_args().gl)
