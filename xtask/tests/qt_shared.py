"""Check loader rejection and private state across two native Qt clients."""

import argparse
import struct
import subprocess
import time

from linux_qt import guest_session, root, wait_for


def verify(arch):
    tool = root / "target/debug/examples/yarix-fs"

    def seed(disk):
        # Change only the dependency build ID. A mismatched client must be
        # rejected by spawn before it calls into an incompatible runtime.
        path = root / "target/qt-sources" / ("shared-" + arch) / "focuswriter"
        image = bytearray(path.read_bytes())
        phoff = struct.unpack_from("<Q", image, 32)[0]
        for index in range(struct.unpack_from("<H", image, 56)[0]):
            kind, _, offset = struct.unpack_from("<IIQ", image, phoff + 56 * index)
            if kind == 0x6F595202:
                image[offset + 48] ^= 1
                break
        else:
            raise RuntimeError("missing native import record")
        client = disk.parent / "mismatch"
        client.write_bytes(image)
        subprocess.run([tool, "put", disk, client, "/mismatch"], check=True)

    with guest_session(arch, seed=seed, memory=768) as (guest, monitor, _):

        def run(line):
            guest.stdin.write((line + "; echo status-$?-done-$((2+3))\r").encode())
            guest.stdin.flush()
            return wait_for(guest, b"done-5").replace(b"\r", b"")

        result = run("chmod 755 /data/mismatch && /data/mismatch")
        if b"not an executable" not in result:
            raise RuntimeError(result)
        for name in ("FeatherPad", "FocusWriter"):
            file = "/data/" + name + ".txt"
            run(f"echo original > {file}")
            guest.stdin.write(f"/Applications/{name}.app/bin/{name.lower()} {file} &\r".encode())
            guest.stdin.flush()
            wait_for(guest, b"propagateSizeHints")
            time.sleep(8 if arch == "x86_64" else 3)

        for name, word in (("FocusWriter", "first"), ("FeatherPad", "second")):
            for key in ("ctrl-a", *word, "ctrl-s", "alt-f4"):
                monitor.sendall(f"sendkey {key} 75\n".encode())
                time.sleep(1 if key in ("ctrl-s", "alt-f4") else 0.3)
            result = run(f"cat /data/{name}.txt; echo")
            if word.encode() not in result.splitlines():
                raise RuntimeError(result)
        print(arch, "rejected mismatched runtime, saved independent documents and survived peer exit")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    verify(parser.parse_args().arch)
