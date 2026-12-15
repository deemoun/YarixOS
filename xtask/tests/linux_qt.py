"""Verify Debian's Qt Analog Clock opens, draws and closes in a disposable YarixOS guest."""
import argparse
from contextlib import contextmanager
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

from guest_serial import root, wait_for


def screenshot(monitor, path):
    monitor.sendall(f"screendump {path}\n".encode())
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if path.is_file():
            parts = path.read_bytes().split(b"\n", 3)
            if len(parts) == 4:
                width, height = map(int, parts[1].split())
                if len(parts[3]) == width * height * 3:
                    return parts[3]
        time.sleep(0.05)
    raise RuntimeError("incomplete guest screenshot")


@contextmanager
def guest_session(arch, bios=False, seed=None, audio=None, mouse=False, shared=None, memory=None, before_boot=None, backup_disk=None, backup_readonly=True, network_wire=None, network=False, profile="release", bootargs="", virgl=False, boot_log=None):
    if memory is None:
        memory = 768 if arch == "x86_64" else 512
    if arch == "aarch64":
        image = root / "target/vibeos" / profile
        args = ["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
                "-kernel", image / "kernel.bin", "-initrd", image / "system.img",
                "-global", "virtio-mmio.force-legacy=false", "-device", "virtio-rng-device",
                "-device", "virtio-keyboard-device", "-device", "virtio-gpu-gl-pci" if virgl else "virtio-gpu-device",
                "-device", "virtio-blk-device,drive=data"]
        if bootargs:
            args.extend(["-append", bootargs])
        if mouse:
            args.extend(["-device", "virtio-mouse-device"])
    else:
        args = ["qemu-system-x86_64", "-cpu", "qemu64,+rdrand", "-machine", "q35", "-boot", "d",
                "-cdrom", root / "target/x86-native/YarixOS-x86_64.iso",
                "-device", "virtio-blk-pci,drive=data,disable-legacy=on"]
    with tempfile.TemporaryDirectory() as tmp:
        disk = Path(tmp) / "data.img"
        subprocess.run([root / "target/debug/examples/yarix-fs", "mkfs", disk, "--size", "160M"], check=True)
        if seed:
            seed(disk)
        if arch == "x86_64" and not bios:
            # Use the normal desktop launcher's firmware when QEMU ships the pair.
            firmware = Path(shutil.which("qemu-system-x86_64")).resolve().parents[1] / "share/qemu"
            code = firmware / "edk2-x86_64-code.fd"
            variables = firmware / "edk2-i386-vars.fd"
            if code.is_file() and variables.is_file():
                nvram = Path(tmp) / "vars.fd"
                shutil.copyfile(variables, nvram)
                args.extend(["-drive", f"if=pflash,format=raw,readonly=on,file={code}",
                             "-drive", f"if=pflash,format=raw,file={nvram}"])
        if shared is not None:
            device = "virtio-9p-device" if arch == "aarch64" else "virtio-9p-pci,disable-legacy=on"
            args.extend(["-fsdev", f"local,id=shared,path={shared},security_model=none,readonly=on",
                         "-device", f"{device},fsdev=shared,mount_tag=shared"])
        if audio is not None:
            device = "virtio-sound-pci" if arch == "aarch64" else "AC97"
            args.extend(["-audiodev", f"wav,id=sound,path={audio},out.frequency=48000",
                         "-device", f"{device},audiodev=sound"])
        if backup_disk is not None:
            access = "on" if backup_readonly else "off"
            args.extend(["-drive", f"if=none,id=backupdisk,format=raw,readonly={access},file={backup_disk}"])
            if arch == "aarch64":
                args.extend(["-device","virtio-blk-device,drive=backupdisk"])
            else:
                args.extend(["-device","piix3-usb-uhci,id=backupusb","-device",
                             "usb-storage,drive=backupdisk,bus=backupusb.0,port=1"])
        extra_fds = ()
        if network:
            model = "virtio-net-device" if arch == "aarch64" else "e1000"
            args.extend(["-netdev", "user,id=lan,restrict=on,ipv6=off", "-device", model + ",netdev=lan"])
        elif network_wire is not None:
            model = "virtio-net-device" if arch == "aarch64" else "e1000"
            extra_fds = tuple(sock.fileno() for sock in network_wire)
            for label,fd in zip(("request","forward","answer"),extra_fds):
                args.extend(["-chardev", f"socket,id={label},fd={fd}"])
            args.extend(["-netdev", "user,id=lan,ipv6=off", "-device", model + ",netdev=lan",
                         "-object", "filter-redirector,id=dnsout,netdev=lan,queue=rx,outdev=request,indev=forward",
                         "-object", "filter-redirector,id=dnsin,netdev=lan,queue=tx,indev=answer"])
        monitor, peer = socket.socketpair()
        with monitor, peer, subprocess.Popen(args + [
                "-m", str(memory), "-display", "egl-headless" if virgl else "none", "-nic", "none", "-serial", "stdio",
                "-chardev", f"socket,id=mon,fd={peer.fileno()}", "-mon", "chardev=mon,mode=readline",
                "-drive", f"if=none,id=data,format=raw,file={disk}"], pass_fds=(peer.fileno(), *extra_fds),
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as guest:
            try:
                if before_boot:
                    before_boot(guest, monitor, Path(tmp))
                log = wait_for(guest, b"$ ", b"first frame on screen")
                if boot_log is not None:
                    boot_log.extend(log)
                yield guest, monitor, Path(tmp)
            finally:
                guest.kill()


def run(arch, bios=False):
    # The Debian Qt bundle includes ICU and maps large segments during startup.
    memory = 768 if arch == "x86_64" else 512
    with guest_session(arch, bios, memory=memory) as (guest, monitor, tmp):
        guest.stdin.write(b"cd /data; tar -xf /examples/linux/QtClock.tar.gz && echo package-ready\r")
        guest.stdin.flush()
        wait_for(guest, b"\npackage-ready")
        guest.stdin.write(b"linuxrun --window /data/QtClock/analogclock; printf 'clock-exit=%d\\n' $?\r")
        guest.stdin.flush()
        wait_for(guest, b"presented 200x200 Qt frame")
        time.sleep(0.5)
        pixels = screenshot(monitor, Path(tmp) / "clock.ppm")
        # The stock example paints its hour hand and tick marks solid purple.
        if pixels.count(bytes([127, 0, 127])) < 50:
            raise RuntimeError("Qt clock hand missing from compositor output")
        monitor.sendall(b"sendkey alt-f4 80\n")
        wait_for(guest, b"clock-exit=0")
        # Verify the persisted record has its original kernel timestamp and return value.
        command = ("linuxrun /linux/bin/busybox grep -Eq "
                   "'^\\[\\+[0-9]+ms\\] linuxrun pid=[0-9]+ image=analogclock.*eventfd2#[0-9]+.* = [0-9]+$' "
                   "/data/log/system.log && printf 'eventfd-%s\\n' logged\r")
        guest.stdin.write(command.encode())
        guest.stdin.flush()
        wait_for(guest, b"eventfd-logged")
        guest.stdin.write(b"linuxrun /linux/bin/busybox stat -c 'runtime-mode=%a' /data/home/.qt-runtime\r")
        guest.stdin.flush()
        wait_for(guest, b"runtime-mode=700")
        print(f"{arch}: extracted, drew and closed the unmodified Qt clock")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("aarch64", "x86_64"))
    parser.add_argument("--bios", action="store_true", help="use legacy BIOS for x86-64")
    args = parser.parse_args()
    run(args.arch, args.bios)
