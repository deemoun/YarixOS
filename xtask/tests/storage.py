"""Exercise YarixFS operations on a disposable virtio disk."""
import argparse
import subprocess
from linux_qt import guest_session, root
from x86_snapshots import command


def run(arch, bios=False):
    tool = root / "target/debug/examples/yarix-fs"

    def seed(image):
        payload = image.parent / "input"
        payload.write_bytes(b"abcd" * 1024)
        subprocess.run([tool, "put", image, payload, "/input"], check=True)

    with guest_session(arch, bios=bios, memory=768, seed=seed) as (guest, _, work):
        command(guest, "storage clone /data/input /data/copy && cmp /data/input /data/copy && echo clone-$((1+1))", b"clone-2")
        command(guest, "storage compress /data/copy", b"\npacked\n")
        command(guest, "storage link /data/copy /data/hard; storage symlink hard /data/sym; storage readlink /data/sym", b"\nhard\n")
        command(guest, "echo linked >/data/sym; cat /data/copy", b"\nlinked\n")
        command(guest, "snapshot create test; storage trim", b"free blocks discarded")
        command(guest, "snapshot cat test /data/hard", b"\nlinked\n")
        guest.kill()
        guest.wait()
        subprocess.run([tool, "fsck", work / "data.img"], check=True)
    print("PASS", arch, "storage")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bios", action="store_true")
    parser.add_argument("--arm", action="store_true")
    args = parser.parse_args()
    run("aarch64" if args.arm else "x86_64", args.bios)
