"""Exercise System Log with real W16Run loader and file errors, on disposable disks."""
import argparse
import re
from pathlib import Path
from tempfile import TemporaryDirectory
import time

from guest_serial import root, wait_for
from linux_qt import guest_session


def check(arch):
    with TemporaryDirectory() as shared:
        # Change the Hello sample's MessageBox relocation to an unmapped ordinal.
        data = bytearray((root / "assets/examples/w16/hello.exe").read_bytes())
        assert data[0x121:0x129] == bytes.fromhex("03 01 10 00 02 00 01 00")
        data[0x127:0x129] = bytes.fromhex("fe ff")
        (Path(shared) / "FAULT.EXE").write_bytes(data)
        verify(arch, shared)


def verify(arch, shared):
    with guest_session(arch, profile="debug", shared=shared) as (guest, monitor, _):
        def command(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        def keys(*names):
            for key in names:
                monitor.sendall(f"sendkey {key} 60\n".encode())
                time.sleep(.22)

        command("w16run --probe /data/MISSING.EXE; printf 'bad' >/data/error.EXE; w16run /data/error.EXE; w16run --probe /shared/FAULT.EXE; bootlog | grep 'w16run pid='; echo checked")
        output = wait_for(guest, b"\nchecked")
        match = re.search(rb'w16run pid=(\d+) image=MISSING\.EXE\tError open: cannot open file', output)
        assert match, output[-700:]
        pid = int(match[1])
        assert re.search(rb'w16run pid=\d+ image=error\.EXE\tError load:', output)
        assert re.search(rb'w16run pid=\d+ image=FAULT\.EXE\tError [0-9a-f]{4}:[0-9a-f]{4}: missing USER #65534', output), output[-1100:]
        command("eventlog &")
        wait_for(guest, b"eventlog: window shown")
        time.sleep(.7)
        keys("tab", "tab", "tab", "tab", "tab", "right", "right")
        keys("tab", "down", "tab", "spc")
        keys("ctrl-shift-s")
        time.sleep(.6)
        keys("ret")
        time.sleep(.8)
        command("cat /data/home/system-log.txt; echo export-checked")
        exported = wait_for(guest, b"\nexport-checked")
        assert f"w16run pid={pid} image=MISSING.EXE\tError open: cannot open file".encode() in exported, exported[-600:]
        assert exported.count(b"w16run pid=") == 1, exported[-600:]
        print(arch, "W16Run event filtering passed")


def check_lookups(arch):
    """Optional local English 3.11 fixtures. Keep the default test redistributable."""
    with guest_session(arch, profile="debug", shared=root / "Shared") as (guest, _, _):
        for app in ("SOL", "WRITE", "PROGMAN"):
            guest.stdin.write(f"w16run --probe --from-group /shared/{app}.EXE &\r".encode())
            guest.stdin.flush()
            wait_for(guest, b"w16run: window shown")
            time.sleep(.5)
        guest.stdin.write(b"bootlog | grep 'w16run pid='; echo lookup-checked\r")
        guest.stdin.flush()
        output = wait_for(guest, b"\nlookup-checked")
        assert b"UNKNOWN!MISSING_MODULE" not in output, output[-1200:]
        for app in ("SOL", "WRITE", "PROGMAN"):
            for symbol in (["RegisterPenApp", "ProcessWriting"] if app == "WRITE" else ["RegisterPenApp"]):
                pattern = rf"image={app}\.EXE\tInfo [0-9a-f]{{4}}:[0-9a-f]{{4}} PENWIN!{symbol} \(optional pen input unavailable\)"
                assert re.search(pattern.encode(), output), output[-1200:]
        print(arch, "optional W16Run module lookups passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arch", choices=("aarch64", "x86_64"), default="aarch64")
    parser.add_argument("--accessories", action="store_true", help="also test local SOL, WRITE and PROGMAN")
    args = parser.parse_args()
    check(args.arch)
    if args.accessories:
        check_lookups(args.arch)
