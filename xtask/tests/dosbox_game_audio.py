"""Exercise an externally supplied shareware DOS DOOM with General MIDI and SB effects."""
import argparse
import math
import select
import socket
import struct
import subprocess
import tempfile
import time
import wave
from pathlib import Path

from guest_audio import open_capture
from guest_serial import root


def make_game_disk(tmp, game):
    directory = tmp / "files"
    directory.mkdir()
    for name in ("DOOM.EXE", "DOOM1.WAD"):
        (directory / name).write_bytes((game / name).read_bytes())
    # DOOM's DMX device IDs: 8 = General MIDI, 3 = Sound Blaster.
    (directory / "DEFAULT.CFG").write_bytes(
        b"snd_musicdevice 8\r\nsnd_sfxdevice 3\r\nsnd_sbirq 7\r\nsnd_sbdma 1\r\n"
        b"snd_sbport 544\r\nsnd_mport 816\r\nsfx_volume 12\r\nmusic_volume 12\r\n")
    for mode, switches in {"music": "-nosfx", "effects": "-nomusic",
                           "both": "", "silent": "-nosound"}.items():
        (directory / (mode.upper() + ".BAT")).write_bytes(
            f"@echo off\r\nDOOM.EXE -playdemo demo1 -config DEFAULT.CFG {switches}\r\n".encode())
    disk = tmp / "game.img"
    tool = ["cargo", "xtask", "disk", "--image", str(disk)]
    subprocess.run(tool + ["mkfs", "--size", "64M"], cwd=root, check=True)
    subprocess.run(tool + ["import", str(directory), "/DOOM"], cwd=root, check=True)
    return disk


def record(arch, mode, disk, output, duration):
    if arch == "arm64":
        args = ["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
                "-kernel", "target/vibeos/release/kernel.bin", "-initrd", "target/vibeos/release/system.img",
                "-append", "net=off", "-global", "virtio-mmio.force-legacy=false"]
        for device in ("gpu", "keyboard", "tablet", "rng"):
            args += ["-device", f"virtio-{device}-device"]
        sound, block = "virtio-sound-pci,streams=1", "virtio-blk-device"
    else:
        args = ["qemu-system-x86_64", "-machine", "q35", "-boot", "d",
                "-cdrom", "target/x86-native/YarixOS-x86_64.iso"]
        sound, block = "AC97", "virtio-blk-pci,disable-legacy=on"
    wav = output / f"{arch}-{mode}.wav"
    picture = output / f"{arch}-{mode}.ppm"
    picture.unlink(missing_ok=True)
    monitor, peer = socket.socketpair()
    with monitor, peer:
        args += ["-accel", "tcg", "-m", "768", "-nic", "none", "-display", "none",
                 "-audiodev", f"wav,id=s,path={wav},out.frequency=48000", "-device", f"{sound},audiodev=s",
                 "-drive", f"if=none,id=d,format=raw,snapshot=on,file={disk}", "-device", f"{block},drive=d",
                 "-serial", "stdio", "-chardev", f"socket,id=m,fd={peer.fileno()}", "-mon", "chardev=m,mode=readline"]
        guest = subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, pass_fds=(peer.fileno(),))
        try:
            log = bytearray()
            deadline = time.monotonic() + 120
            launched = False
            while time.monotonic() < deadline:
                if select.select([guest.stdout], [], [], 0.5)[0]:
                    chunk = guest.stdout.read1(65536)
                    if not chunk:
                        break
                    log.extend(chunk)
                if not launched and b"first frame on screen" in log and b"$ " in log:
                    guest.stdin.write(f"dosbox /data/DOOM/{mode.upper()}.BAT\r".encode())
                    guest.stdin.flush()
                    launched = True
                if b"Program: DOOM" in log and b"=> 320x200" in log:
                    time.sleep(duration)
                    monitor.sendall(f'screendump "{picture}"\n'.encode())
                    time.sleep(0.3)
                    monitor.sendall(b"quit\n")
                    tail, _ = guest.communicate(timeout=8)
                    log.extend(tail)
                    break
            (output / f"{arch}-{mode}.log").write_bytes(log)
            if not (b"Program: DOOM" in log and b"=> 320x200" in log
                    and b"MIDI: Opened device:adlib" in log and picture.exists()):
                raise RuntimeError(log[-3000:].decode(errors="replace"))
        finally:
            if guest.poll() is None:
                guest.kill()
                guest.wait()
    # Count audible 20 ms windows and their peak for each isolated game setting.
    active = peak = 0
    if mode == "silent" and wav.stat().st_size == 0:
        print(f"{arch} silent: game running, no PCM submitted", flush=True)
        return
    # Finalize the portable WAV while reading QEMU's possibly unsized stream.
    finalized = wav.with_suffix(".tmp")
    with open_capture(wav) as samples, wave.open(str(finalized), "wb") as saved:
        saved.setparams(samples.getparams())
        assert (samples.getframerate(), samples.getnchannels(), samples.getsampwidth()) == (48000, 2, 2)
        while data := samples.readframes(960):
            saved.writeframesraw(data)
            left = [l for l, _ in struct.iter_unpack("<hh", data)]
            peak = max(peak, max(map(abs, left)))
            if math.sqrt(sum(x*x for x in left) / len(left)) > 35:
                active += 1
    finalized.replace(wav)
    print(f"{arch} {mode}: {active * 0.02:.2f}s active audio, peak {peak}", flush=True)
    if (mode == "silent" and peak != 0) or (mode != "silent" and active < 10):
        raise RuntimeError(f"Unexpected {mode} audio in {wav}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["arm64", "x86_64"])
    parser.add_argument("game", type=Path, help="Directory containing DOS DOOM.EXE and DOOM1.WAD")
    parser.add_argument("output", type=Path)
    parser.add_argument("--duration", type=float, default=25)
    parser.add_argument("--mode", choices=["music", "effects", "both", "silent"])
    opts = parser.parse_args()
    opts.output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        disk = make_game_disk(Path(tmp), opts.game)
        for mode in ([opts.mode] if opts.mode else ["music", "effects", "both", "silent"]):
            record(opts.arch, mode, disk, opts.output.resolve(), opts.duration)
