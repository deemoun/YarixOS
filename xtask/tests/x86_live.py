"""Run x64 live media interactively or verify it with QMP."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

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
options = parser.parse_args()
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
    subprocess.run([root / "build-x86.sh", *(["--native"] if options.native else []), "--" + ext], check=True)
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
    args = [qemu, "-machine", "q35", "-accel", "tcg", "-m", "512", "-nic", "none",
            *flash,
            "-device", "qemu-xhci", "-device", "usb-mouse",
            "-drive", f"if=none,id=live,format=raw,readonly=on,file={media}",
            "-device", ("ide-cd" if optical else "usb-storage") + ",drive=live,bootindex=1"]
    report = out / f"hardware-{time.time_ns()}.txt" if options.interactive else Path(tmp) / "hardware.txt"
    args.extend(["-debugcon", f"file:{report}"])
    if options.native:
        args.extend(["-display", "none", "-no-reboot"])
        if options.interactive:
            print("COM1 console. Press Ctrl-A X to exit QEMU.", flush=True)
            raise SystemExit(subprocess.call(args + ["-serial", "mon:stdio"]))
        serial = Path(tmp) / "serial.log"
        args.extend(["-serial", "stdio", "-monitor", "none"])
        checks = [
            (b"echo $((6*7))", b"\n42\n"),
            (b"ls /bin", b"sshd"),
            (b"/bin/false; echo exit=$?", b"\nexit=1\n"),
            (b"svc status init", b"service manager responding"),
            (b"svc status sshd", b"sshd  Off"),
            (b"svc start sshd", b"sshd: start requested"),
            (b"svc status", b"no entropy source"),
            (b"svc stop sshd", b"sshd: stop requested"),
            (b"svc status", b"sshd  Off"),
        ]
        step, offset, sent = 0, 0, False
        with serial.open("wb") as output, subprocess.Popen(args, stdin=subprocess.PIPE, stdout=output) as vm:
            try:
                deadline = time.monotonic() + 45
                while time.monotonic() < deadline and vm.poll() is None:
                    log = report.read_text() if report.exists() else ""
                    console = serial.read_bytes()
                    response = console[offset:].replace(b"\r", b"")
                    if b"yarix:/$ " in response:
                        if sent:
                            assert checks[step][1] in response, (checks[step], response)
                            step += 1
                        if step < len(checks):
                            offset = len(console)
                            vm.stdin.write(checks[step][0] + b"\r")
                            vm.stdin.flush()
                            sent = True
                    if step == len(checks) and "PASS native x86-64:" in log:
                        print(log, end="")
                        assert b"init: pid 1," in console
                        for marker in ("ACPI MADT=true", "process 3 exit 0", "process 4 exit 1", "exception 14 error=0x7"):
                            assert marker in log, marker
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
