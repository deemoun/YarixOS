"""Select Try YarixOS in firmware, verify RAM /data and compare the attached disk."""
import argparse
import hashlib
import time
import subprocess
from linux_qt import guest_session, screenshot, root
from guest_serial import wait_for


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").digest()


def run(bios, mode):
    def choose(guest, monitor, work):
        nonlocal before
        before = digest(work / "data.img")
        # Send the menu key until the branded splash appears. The serial console is independent.
        path = work / "boot.ppm"
        deadline = time.monotonic() + 17
        while time.monotonic() < deadline:
            monitor.sendall(("sendkey " + mode[0] + "\n").encode())
            path.unlink(missing_ok=True)
            frame = screenshot(monitor, path)
            if bytes.fromhex("69e2ce") * 4 in frame and bytes.fromhex("f3f2ed") * 100 in frame:
                return
            time.sleep(0.15)
        raise AssertionError("YarixOS splash did not appear")

    def seed(disk):
        marker = disk.with_name("marker")
        marker.write_bytes(b"recovery-check\n" + b"." * 8192)
        subprocess.run([root / "target/debug/examples/yarix-fs", "put", disk, marker, "/marker"], check=True)

    before = None
    with guest_session("x86_64", bios=bios, memory=768, seed=seed if mode == "recovery" else None, before_boot=choose) as (guest, monitor, work):
        if mode == "recovery":
            guest.stdin.write(b"\x03\nhead -n 1 /data/marker; echo; echo changed >/data/marker; head -n 1 /data/marker; echo; echo recovery-$((2+3))-done\n")
            guest.stdin.flush()
            log = wait_for(guest, b"recovery-5-done")
            assert log.count(b"recovery-check") == 2, log[-1400:]
            assert before == digest(work / "data.img"), "recovery changed the disk"
            print(("BIOS" if bios else "UEFI") + ": recovery reads and unchanged disk passed")
            return
        guest.stdin.write(b'\x03\ncat "/data/home/Desktop/Try YarixOS.txt"; echo RAM-CHECK >/data/check; cat /data/check; bootlog --stages; echo test-$((1+1))-finished\n')
        guest.stdin.flush()
        log = wait_for(guest, b"test-2-finished")
        for expected in [b"Double-click this file", b"\nRAM-CHECK", b"PCI scan complete",
                         b"Temporary /data ready", b"Desktop first frame"]:
            assert expected in log, (expected, log[:1400], log[-600:])
        if mode != "try":
            guest.stdin.write(b"hardware --report; ls /data/home/Desktop; cat /data/home/Desktop/Hardware-*.txt; echo report-$((2+3))-done\n")
            guest.stdin.flush()
            report = wait_for(guest, b"report-5-done")
            for marker in (b"Hardware report saved",b"PCI:",b"Boot mode: "+mode.capitalize().encode()):
                assert marker in report, (marker,report[-1600:])
        # Use the emulated keyboard to open a real desktop Terminal and create a file.
        def key(name):
            monitor.sendall(f"sendkey {name} 30\n".encode())
            time.sleep(0.09)

        key("alt-f1")
        for ch in "terminal":
            key(ch)
        key("ret")
        wait_for(guest, b"terminal: first output painted")
        for ch in "touch /data/typed":
            key({" ": "spc", "/": "slash"}.get(ch, ch))
        key("ret")
        guest.stdin.write(b"ls /data; echo check-$((1+1))-done\n")
        guest.stdin.flush()
        assert b"typed" in wait_for(guest, b"check-2-done")
        guest.kill()
        guest.wait()
        assert before == digest(work / "data.img"), "attached disk changed"
        print(("BIOS" if bios else "UEFI") + ": splash, temporary desktop, file round trip and unchanged disk passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--bios", action="store_true")
    parser.add_argument("--mode",choices=["try","safe","diagnostics","recovery"],default="try")
    args=parser.parse_args()
    run(args.bios,args.mode)
