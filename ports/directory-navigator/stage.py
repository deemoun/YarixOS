"""Stage the upstream Linux release and its notices, with no host installation."""

import argparse
import hashlib
import subprocess
import tarfile
import tempfile
from pathlib import Path

VERSION = "1.1.21"
RELEASES = {
    "aarch64": (183, "07c384a4ddf1263bcad63706acc80eed8655b49c20abb1a181c045d14def6199"),
    "x86_64": (62, "9f78e69008b4ca4a7915826e4a5b67aae08cd68de7dd60356ee5c79505a9a69d"),
}


def stage(arch):
    machine, digest = RELEASES[arch]
    directory = Path(__file__).resolve().parents[2] / "target/dn" / arch
    directory.mkdir(parents=True, exist_ok=True)
    archive = directory / f"dn-{VERSION}-linux-{arch}.tar.gz"
    if not archive.exists():
        url = f"https://github.com/deemoun/Directory-Navigator/releases/download/v{VERSION}/{archive.name}"
        with tempfile.NamedTemporaryFile(dir=directory) as download:
            subprocess.run(["curl", "-fsSL", "--retry", "2", "--max-time", "120",
                            url, "-o", download.name], check=True)
            data = Path(download.name).read_bytes()
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError("unexpected Directory Navigator download")
            archive.write_bytes(data)
    if hashlib.sha256(archive.read_bytes()).hexdigest() != digest:
        raise ValueError(f"invalid cached archive: {archive}")
    with tarfile.open(archive, "r:gz") as package:
        for member, output in [
            ("dn", "linux/bin/dn"),
            ("LICENSE", "licenses/dn-release.txt"),
            ("THIRD_PARTY_NOTICES.md", "licenses/dn-dependencies.txt"),
        ]:
            payload = package.extractfile(member).read()
            if member == "dn" and (payload[:6] != b"\x7fELF\x02\x01"
                                   or payload[18:20] != machine.to_bytes(2, "little")):
                raise ValueError(f"expected {arch} Linux ELF")
            path = directory / "image" / output
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(payload)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=RELEASES)
    stage(parser.parse_args().arch)
