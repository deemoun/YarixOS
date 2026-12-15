"""Headless ARM64 VirGL benchmarks using UTM's installed QEMU framework."""
import argparse
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile

from guest_serial import root, wait_for


def build_launcher(folder, app):
    frameworks = app / "Contents/Frameworks"
    binary = folder / "yarix-utm"
    subprocess.run(["clang", root / "xtask/macos/utm.c", "-F", frameworks,
                    "-framework", "qemu-aarch64-softmmu", "-framework", "OpenGL",
                    "-Xlinker", "-rpath", "-Xlinker", frameworks, "-o", binary], check=True)
    return binary


def run(binary, profile, mode, reuse, cases, runs):
    image = root / "target/vibeos" / profile
    args = [binary, "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
            "-kernel", image / "kernel.bin", "-initrd", image / "system.img",
            "-global", "virtio-mmio.force-legacy=false", "-device", "virtio-rng-device",
            "-device", "virtio-keyboard-device", "-device", "virtio-gpu-gl-pci",
            "-display", "none", "-spice", "gl=on", "-serial", "stdio", "-monitor", "none",
            "-nic", "none", "-m", "512", "-append", "virgl=" + mode + ("" if reuse else " virgl-nocache")]
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT) as guest:
        try:
            log = wait_for(guest, b"first frame on screen").decode(errors="replace")
            for line in log.splitlines():
                if "Host renderer:" in line or "virgl:" in line or "IOSurface" in line:
                    print(line, flush=True)
            match = re.search(r"blit mask (0x[0-9a-f]+)", log)
            if not match or not int(match[1], 16) & (16 if mode == "triangles" else 4):
                raise RuntimeError("required operation failed its pixel probe")
            for flags, marker in cases:
                scores = []
                for _ in range(runs):
                    guest.stdin.write(f"game3d --bench {flags}\r".encode())
                    guest.stdin.flush()
                    report = wait_for(guest, b" FPS").decode(errors="replace")
                    match = re.search(r"game3d: (\d+) FPS", report)
                    if marker not in report or not match:
                        raise RuntimeError(report)
                    scores.append(int(match[1]))
                print(f"{flags} reuse={reuse} {scores} median {median(scores)} FPS", flush=True)
            guest.stdin.write(b"poweroff\r")
            guest.stdin.flush()
            guest.wait(timeout=10)
            if guest.returncode:
                raise RuntimeError(f"QEMU exited with {guest.returncode}")
        finally:
            if guest.poll() is None:
                guest.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--utm", type=Path, default=Path("/Applications/UTM.app"))
    parser.add_argument("--profile", choices=["debug", "release"], default="debug")
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("runs must be positive")
    with tempfile.TemporaryDirectory() as tmp:
        launcher = build_launcher(Path(tmp), args.utm)
        for reuse in (False, True):
            run(launcher, args.profile, "blits", reuse, [("--upscale", "device scaling verified")], args.runs)
            cases = [("--triangles", "triangles VirGL sync")]
            if reuse:
                cases += [("--triangles --async", "triangles VirGL async"),
                          ("--triangles --cpu", "triangles CPU sync")]
            run(launcher, args.profile, "triangles", reuse, cases, args.runs)
