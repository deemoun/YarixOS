"""Check manual lookup, search, shell punctuation and error status in QEMU."""
import argparse
from linux_qt import guest_session
from x86_snapshots import command


def run(arch, bios):
    with guest_session(arch, bios=bios, memory=768) as (guest, _, _):
        command(guest, "man ldd", b"ldd PATH")
        command(guest, "man ypkg", b"ypkg libs NAME")
        command(guest, "man storage", b"storage clone /data/SOURCE /data/NEW")
        command(guest, "man 1 /bin/snapshot", b"snapshot rollback NAME --confirm")
        command(guest, "man -k SNAPSHOT", b"snapshot(1)")
        command(guest, "man -f cd ls", b"ls(1)")
        command(guest, "man '['", b"Test a shell condition")
        command(guest, "man .", b"Read a script")
        command(guest, "man :", b"Return success")
        command(guest, "man --list | grep -F 'man(1)'", b"Read the offline command manual")
        command(guest, "man ../etc/hosts; echo missing-$?", b"missing-1")
        command(guest, "man -k; echo usage-$?", b"usage-2")
        command(guest, "man printf | grep count", b"printf '%s=%d")
    print("PASS", arch, "offline manuals")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arm", action="store_true")
    parser.add_argument("--bios", action="store_true")
    args = parser.parse_args()
    run("aarch64" if args.arm else "x86_64", args.bios)
