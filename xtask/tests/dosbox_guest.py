"""Exercise DOSBox Pure inside a built YarixOS guest, including keyboard and VGA."""
import argparse
import struct
from guest_audio import open_capture
import os
from pathlib import Path
import select
import socket
import subprocess
import tempfile
import time


def verify_tone(recording):
    with open_capture(recording) as wav:
        assert wav.getsampwidth() == 2 and wav.getframerate() == 48000
        channels = wav.getnchannels()
        matching = 0
        while data := wav.readframes(960):
            samples = [x[0] for x in struct.iter_unpack("<h", data)][::channels]
            if len(samples) != 960:
                break
            rises = sum(a <= 0 < b for a, b in zip(samples, samples[1:]))
            if max(samples) - min(samples) > 150 and 8 <= rises <= 10:
                matching += 1
        if matching < 10:
            raise RuntimeError(f"Expected a sustained DOS 440 Hz tone, matched {matching} periods")


def verify(arch, audio=False):
    if arch == "arm64":
        args = ["qemu-system-aarch64", "-machine", "virt,gic-version=2",
                "-cpu", "cortex-a72", "-global", "virtio-mmio.force-legacy=false",
                "-kernel", "target/vibeos/release/kernel.bin",
                "-initrd", "target/vibeos/release/system.img", "-append", "net=off"]
        for device in ["gpu", "keyboard", "tablet", "rng"]:
            args += ["-device", f"virtio-{device}-device"]
    else:
        args = ["qemu-system-x86_64", "-machine", "q35", "-boot", "d",
                "-cdrom", "target/x86-native/YarixOS-x86_64.iso"]
    with tempfile.TemporaryDirectory() as tmp:
        screen = Path(tmp) / "screen.ppm"
        recording = Path(tmp) / "audio.wav"
        if audio:
            device = "virtio-sound-pci,streams=1" if arch == "arm64" else "AC97"
            args += ["-audiodev", f"wav,id=sound,path={recording},out.frequency=48000",
                     "-device", f"{device},audiodev=sound"]
        monitor, peer = socket.socketpair()
        with monitor, peer:
            args += ["-accel", "tcg", "-m", "768", "-nic", "none", "-display", "none",
                     "-serial", "stdio", "-chardev", f"socket,id=mon,fd={peer.fileno()}",
                     "-mon", "chardev=mon,mode=readline"]
            guest = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.STDOUT, pass_fds=(peer.fileno(),))
            try:
                log = bytearray()
                started = typed = saw_red = False
                deadline = time.monotonic() + 90
                while time.monotonic() < deadline:
                    if select.select([guest.stdout], [], [], 0.2)[0]:
                        chunk = os.read(guest.stdout.fileno(), 65536)
                        if not chunk:
                            break
                        log.extend(chunk)
                    if not started and b"first frame on screen" in log and b"$ " in log:
                        guest.stdin.write(b"dosbox /examples/dos/TONE.COM\r" if audio else b"dosbox\r")
                        guest.stdin.flush()
                        started = True
                    if audio:
                        if b"Program: TONE" in log:
                            time.sleep(3)
                            monitor.sendall(b"quit\n")
                            guest.wait(timeout=5)
                            verify_tone(recording)
                            print(f"{arch}: DOS PC speaker tone captured through guest audio")
                            return
                        continue
                    if not typed and b"Program: COMMAND" in log:
                        time.sleep(1)
                        for key in ["c", "o", "l", "o", "r", "dot", "c", "o", "m", "ret"]:
                            monitor.sendall(f"sendkey {key} 45\n".encode())
                            time.sleep(0.13)
                        typed = True
                    if typed:
                        monitor.sendall(f"screendump {screen}\n".encode())
                        time.sleep(0.35)
                        if screen.exists():
                            pixels = screen.read_bytes()
                            if not saw_red and pixels.count(bytes([170, 0, 0])) > 20000:
                                saw_red = True
                                monitor.sendall(b"sendkey a 100\n")
                            elif saw_red and pixels.count(bytes([0, 170, 0])) > 20000:
                                print(f"{arch}: DOS prompt, COM program, VGA and keyboard passed")
                                return
                raise RuntimeError(log[-4000:].decode(errors="replace"))
            finally:
                guest.kill()
                guest.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("architecture", choices=["arm64", "x86_64"])
    parser.add_argument("--audio", action="store_true")
    options = parser.parse_args()
    verify(options.architecture, options.audio)
