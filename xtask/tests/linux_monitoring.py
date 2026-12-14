"""Check the packaged Linux binaries with DHCP on an isolated QEMU LAN."""
import argparse
import re
import time

from linux_qt import guest_session, wait_for


def run(arch):
    with guest_session(arch, memory=768, network=True) as (guest, _, _):
        def send(keys):
            guest.stdin.write(keys)
            guest.stdin.flush()

        send(b"cd /data; htop -C\n")
        screen = wait_for(guest, b"Tasks:", b"Quit")
        plain = re.sub(rb"\x1b(?:\[[0-9;?]*[a-zA-Z]|\(B)", b"", screen)
        load = re.search(rb"Load average:\s+(\d+\.\d+\s+\d+\.\d+\s+\d+\.\d+)", plain)
        if not load:
            raise RuntimeError(plain[:500])
        print(arch, "htop", load[1].decode(), flush=True)
        send(b"q")
        wait_for(guest, b"yarix:/data$")

        send(b"dn\n")
        wait_for(guest, b"Welcome to Directory Navigator", b"F10")
        # Close help and welcome, then F9, File -> Utilities -> Network.
        for keys in (b"\x1b", b"\x1b", b"\x1b[20~", b"\t"):
            send(keys)
            time.sleep(0.5)
        send(b"i")
        panel = wait_for(guest, b"eth0", b"10.0.2.15/24", b"B/s")
        if b"Down or unknown" in panel or b"Downorunknown" in panel:
            raise RuntimeError("DN did not see carrier")
        print(arch, "DN eth0 DHCP address and live rate PASS", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("aarch64", "x86_64"))
    run(parser.parse_args().arch)
