"""Run x64 live media interactively or verify it with QMP."""
import argparse
import json
import struct
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time

from guest_audio import open_capture
from x86_data import default_image, provision


def check_chimes(path):
    with open_capture(path) as wav:
        assert (wav.getframerate(), wav.getnchannels(), wav.getsampwidth()) == (48000, 2, 2)
        samples = struct.iter_unpack("<hh", wav.readframes(wav.getnframes()))
        assert sum(abs(left) > 1000 and left == right for left, right in samples) > 24000, "Missing stereo chimes"

def desktop_terminal(sock, scratch, report, vm):
    """Exercise the launcher and command entry via a keyboard, independently of COM1."""
    def await_log(marker, path=report):
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline and vm.poll() is None:
            if path.exists() and marker in path.read_bytes():
                return
            time.sleep(0.1)
        raise RuntimeError(f"Native desktop did not reach {marker!r}")

    await_log(b"native desktop: presented")
    sock.settimeout(10)
    with sock.makefile("rwb", buffering=0) as stream:
        def request(cmd, arguments=None):
            stream.write(json.dumps({"execute": cmd, "arguments": arguments or {}}).encode() + b"\n")
            while True:
                reply = json.loads(stream.readline())
                if "event" not in reply:
                    if "error" in reply:
                        raise RuntimeError(reply["error"])
                    return

        def keys(*codes):
            request("send-key", {"keys": [{"type":"qcode", "data":c} for c in codes], "hold-time":30})
            time.sleep(0.08)

        assert "QMP" in json.loads(stream.readline())
        request("qmp_capabilities")
        if options.usb_hid:
            frames = []
            for value in (8192, 24576):
                request("input-send-event", {"events": [
                    {"type": "abs", "data": {"axis": axis, "value": value}}
                    for axis in ("x", "y")]})
                time.sleep(0.4)
                shot = scratch / f"pointer-{value}.ppm"
                request("screendump", {"filename": str(shot)})
                frames.append(shot.read_bytes())
            # Inspect the two cursor locations independently of clock damage.
            header, pixels = frames[0].split(b"\n255\n", 1)
            width, height = map(int, header.splitlines()[-1].split())
            other = frames[1].split(b"\n255\n", 1)[1]
            for fraction in (0.25, 0.75):
                x, y = int(width*fraction), int(height*fraction)
                assert any(pixels[a:a+96] != other[a:a+96] for a in
                           (3*((y+dy)*width+x-4) for dy in range(-4, 28))), "USB cursor did not move"
        keys("alt", "f1")
        for char in "terminal":
            keys(char)
        keys("ret")
        await_log(b"native desktop: terminal shell started")
        await_log(b"terminal: first output painted", scratch / "serial.log")
        for char in "bootlog":
            keys(char)
        keys("ret")
        await_log(b"native: bootlog started")


root = Path(__file__).resolve().parents[2]
out = root / "target/x86-live"
parser = argparse.ArgumentParser(description=__doc__)
group = parser.add_mutually_exclusive_group()
group.add_argument("--iso", action="store_true", help="boot the ISO as a CD (default)")
group.add_argument("--img", action="store_true", help="boot the IMG as a USB drive")
group.add_argument("--iso-usb", action="store_true", help="boot the hybrid ISO as a USB drive")
parser.add_argument("--no-build", action="store_true", help="use the existing image")
parser.add_argument("--interactive", action="store_true", help="open a QEMU window")
parser.add_argument("--bios", action="store_true", help="boot with legacy PC BIOS")
parser.add_argument("--native", action="store_true", help="boot and verify the native kernel")
parser.add_argument("--usb-hid", action="store_true", help="exercise UHCI keyboard and tablet with PS/2 disabled (native optical ISO)")
storage = parser.add_mutually_exclusive_group()
storage.add_argument("--data", type=Path, metavar="IMAGE", help="use or create a persistent native data image")
storage.add_argument("--live-only", action="store_true", help="boot without a persistent data disk")
options = parser.parse_args()
if (options.data or options.live_only) and not options.native:
    parser.error("persistent data options require the native kernel")
if options.usb_hid and (not options.native or options.img or options.iso_usb):
    parser.error("--usb-hid requires --native and optical media")
if options.native:
    out = root / "target/x86-native"
ext = "img" if options.img else "iso"
optical = not (options.img or options.iso_usb)
media = out / f"YarixOS-x86_64.{ext}"
qemu = shutil.which("qemu-system-x86_64")
if not qemu:
    raise SystemExit("Install qemu-system-x86_64")
share = Path(qemu).resolve().parents[1] / "share/qemu"
ovmf = Path("/usr/share/OVMF")
pairs = [(share / "edk2-x86_64-code.fd", share / "edk2-i386-vars.fd")]
pairs.extend((ovmf / f"OVMF_CODE{suffix}.fd", ovmf / f"OVMF_VARS{suffix}.fd")
             for suffix in ("_4M", ""))
if "OVMF_CODE" in os.environ or "OVMF_VARS" in os.environ:
    pairs = [(Path(os.getenv("OVMF_CODE", "")), Path(os.getenv("OVMF_VARS", "")))]
firmware = next(((a,b) for a,b in pairs if a.is_file() and b.is_file()), None)
if not options.bios and not firmware:
    raise SystemExit("Set OVMF_CODE and OVMF_VARS to a matching x64 firmware pair")

if not options.no_build:
    subprocess.run([root / "build-x86.sh", ("--native" if options.native else "--standalone"), "--" + ext], check=True)
if not media.is_file():
    raise SystemExit(f"Missing {media}. Run ./build-x86.sh --{ext}")
print(f"Booting {media.name} as {'CD-ROM' if optical else 'USB'}", flush=True)
with tempfile.TemporaryDirectory() as tmp:
    nvram = Path(tmp) / "vars.fd"
    flash = []
    if not options.bios:
        code, variables = firmware
        shutil.copyfile(variables, nvram)
        flash = ["-drive", f"if=pflash,format=raw,readonly=on,file={code}",
                 "-drive", f"if=pflash,format=raw,file={nvram}"]
    args = [qemu, "-machine", "q35", "-accel", "tcg", "-cpu", "qemu64,+rdrand", "-m", "512", "-nic", "none",
            *flash,
            "-device", "qemu-xhci", "-device", "usb-mouse",
            "-drive", f"if=none,id=live,format=raw,readonly=on,file={media}",
            "-device", ("ide-cd" if optical else "usb-storage") + ",drive=live,bootindex=1"]
    if options.usb_hid:
        args[args.index("q35")] = "pc,i8042=off"
        usb = args.index("qemu-xhci")
        args[usb:usb+3] = ["piix3-usb-uhci,id=hid", "-device", "usb-kbd,bus=hid.0,port=1",
                           "-device", "usb-tablet,bus=hid.0,port=2"]
    report = out / f"hardware-{time.time_ns()}.txt" if options.interactive else Path(tmp) / "hardware.txt"
    args.extend(["-debugcon", f"file:{report}"])
    if options.native:
        if options.data or (options.interactive and not options.live_only):
            try:
                data = provision(options.data or default_image())
            except (OSError, ValueError, subprocess.CalledProcessError) as exc:
                raise SystemExit(str(exc))
            args.extend(["-drive", f"if=none,id=userdata,format=raw,file={str(data).replace(',', ',,')}",
                         "-device", "virtio-blk-pci,drive=userdata,disable-legacy=on"])
            print(f"Persistent /data: {data}", flush=True)
        if options.interactive:
            folder = root / "Shared"
            if folder.is_dir():
                args.extend(["-fsdev", f"local,id=shared,path={str(folder).replace(',', ',,')},security_model=none,readonly=on",
                             "-device", "virtio-9p-pci,disable-legacy=on,fsdev=shared,mount_tag=shared"])
            backend = os.environ.get("YARIX_AUDIO_DRIVER", "coreaudio" if sys.platform == "darwin" else "pa")
            if backend != "off":
                args.extend(["-audiodev", f"{backend},id=sound", "-device", "AC97,audiodev=sound"])
        else:
            capture = Path(tmp) / "audio.wav"
            args.extend(["-audiodev", f"wav,id=sound,path={capture},out.frequency=48000",
                         "-device", "AC97,audiodev=sound"])
        args.append("-no-reboot")
        if not options.interactive:
            args.extend(["-rtc","base=2031-03-14T12:34:00,clock=vm"])
        if not options.interactive:
            args.extend(["-display", "none"])
        if options.interactive:
            print("COM1 console. Press Ctrl-A X to exit QEMU.", flush=True)
            raise SystemExit(subprocess.call(args + ["-serial", "mon:stdio"]))
        serial = Path(tmp) / "serial.log"
        client, guest = socket.socketpair()
        args.extend(["-serial", "stdio", "-monitor", "none","-chardev",f"socket,id=control,fd={guest.fileno()}","-mon","chardev=control,mode=control"])
        checks = [
            (b"echo $((6*7))", b"\n42\n"),
            (b"sound-test", b"Sound test complete"),
            (b"sound-test", b"Sound test complete"),
            (b"date -u +%F", b"2031-03-14"),
            (b"ls /bin", b"monitor"),
            (b"update check http://example.invalid/index", b"HTTPS package URL required"),
            (b"cat /etc/apps.conf", b"Files, folder, /bin/files"),
            (b"ps", b"compositor"),
            (b"bootlog", b"Display and input passed to init"),
            (b"/bin/false; echo exit=$?", b"\nexit=1\n"),
            (b"svc status init", b"service manager responding"),
            (b"svc status sshd", b"sshd  Off"),
            (b"svc start sshd", b"sshd: start requested"),
            (b"svc status", b"no entropy source"),
            (b"svc stop sshd", b"sshd: stop requested"),
            (b"svc status", b"sshd  Off"),
        ]
        step, offset, sent = 0, 0, False
        with client, guest, serial.open("wb") as output, subprocess.Popen(args, stdin=subprocess.PIPE, stdout=output, pass_fds=(guest.fileno(),)) as vm:
            try:
                desktop_terminal(client, Path(tmp), report, vm)
                deadline = time.monotonic() + 45
                while time.monotonic() < deadline and vm.poll() is None:
                    log = report.read_text() if report.exists() else ""
                    console = serial.read_bytes()
                    response = console[offset:].replace(b"\r", b"")
                    if (b"yarix:/data$ " if options.data else b"yarix:/$ ") in response:
                        if sent:
                            assert checks[step][1] in response, (checks[step], response)
                            step += 1
                        if step < len(checks):
                            offset = len(console)
                            vm.stdin.write(checks[step][0] + b"\r")
                            vm.stdin.flush()
                            sent = True
                    if step == len(checks) and "PASS native x86-64:" in log and "native desktop: presented" in log:
                        print(log, end="")
                        assert b"init: pid 1," in console
                        for marker in ("ACPI MADT=true", "process 3 exit 0", "process 4 exit 1", "exception 14 error=0x7"):
                            assert marker in log, marker
                        client.sendall(b'{"execute":"quit"}\n')
                        vm.wait(timeout=10)
                        check_chimes(capture)
                        raise SystemExit(0)
                    time.sleep(0.1)
                raise SystemExit("Native boot failed\n" + report.read_text() + serial.read_text(errors="replace"))
            finally:
                vm.terminate()
    if options.interactive:
        print(f"F3 opens Hardware Inspector. F6 exports to {report}", flush=True)
        raise SystemExit(subprocess.call(args))
    # Exercise pagination with more PCI functions than one screen holds.
    if optical:
        args.extend(["-device", "virtio-rng-pci"] * 7)
    args.extend(["-display", "none", "-qmp", "stdio", "-no-reboot", "-serial", "none"])
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as vm:
        try:
            assert "QMP" in json.loads(vm.stdout.readline())

            def execute(name, **kwargs):
                print(json.dumps(dict(execute=name, arguments=kwargs)), file=vm.stdin, flush=True)
                for line in vm.stdout:
                    response = json.loads(line)
                    if "event" in response:
                        continue
                    assert "return" in response, response
                    return response["return"]
                raise RuntimeError("QEMU terminated early")

            def key(code):
                execute("send-key", keys=[{"type": "qcode", "data": code}])

            def capture():
                file = Path(tmp) / "screen.ppm"
                execute("screendump", filename=str(file))
                return file.read_bytes()

            execute("qmp_capabilities")
            # Match the wallpaper, About window and taskbar, not the firmware logo.
            deadline = time.monotonic() + 60
            while time.monotonic() < deadline:
                frame = capture()
                if frame.startswith(b"P6\n1024 768\n255\n") and frame.count(bytes.fromhex("f6f9fc")) > 65000:
                    break
                time.sleep(.5)
            else:
                raise RuntimeError("No live desktop after 60 seconds")
            (out / ("desktop.ppm" if optical else f"desktop-{ext}-usb.ppm")).write_bytes(frame)
            key("right")
            time.sleep(.6)
            moved = capture()
            delta = sum(a != b for a, b in zip(frame, moved))
            assert 100 < delta < 15000, f"cursor movement changed {delta} bytes"
            usb = next(m for m in execute("query-mice") if "hid" in m["name"].lower() or "usb" in m["name"].lower())
            execute("human-monitor-command", **{"command-line": f"mouse_set {usb['index']}"})
            execute("input-send-event", events=[
                {"type": "rel", "data": {"axis": "x", "value": -38}},
                {"type": "rel", "data": {"axis": "y", "value": -28}},
            ])
            time.sleep(.6)
            pointer = capture()
            print("Mouse motion:", "detected" if pointer != moved else "unavailable")
            key("f2")
            time.sleep(1)
            dark = capture()
            assert sum(a != b for a, b in zip(moved, dark)) > 300000
            key("f3")
            time.sleep(1)
            inspector = capture()
            assert sum(a != b for a,b in zip(dark, inspector)) > 200000
            if optical:
                key("f5")
                time.sleep(.6)
                second = capture()
                assert sum(a != b for a, b in zip(inspector, second)) > 20000
                key("f4")
                time.sleep(.6)
                first = capture()
                assert sum(a != b for a, b in zip(first, second)) > 20000
            key("f6")
            time.sleep(.8)
            data = report.read_text()
            print(data)
            assert "PCI " in data and "USB xHCI" in data and "End hardware report" in data
            if optical:
                assert data.count("PCI ") >= 14
            if not options.bios:
                assert "Mouse unbound" in data
                if not optical:
                    assert "Mass storage unbound" in data
            key("f10")
            assert vm.wait(timeout=10) == 0
            print("PASS: x64 live boot, desktop, cursor, theme, Hardware Inspector, shutdown")
        finally:
            if vm.poll() is None:
                vm.kill()
