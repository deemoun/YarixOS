"""Recreate the guest Linux broker, client and libraries from pinned Debian archives."""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

PORT = Path(__file__).resolve().parent
ROOT = PORT.parents[1]
# Select only the runtime files needed by dbus-daemon and dbus-send.
FILES = {
    "dbus-daemon": "usr/bin/dbus-daemon", "dbus-bin": "usr/bin/dbus-send",
    "libapparmor1": "libapparmor.so.1", "libaudit1": "libaudit.so.1",
    "libcap-ng0": "libcap-ng.so.0", "libcap2": "libcap.so.2",
    "libdbus-1-3": "libdbus-1.so.3", "libexpat1": "libexpat.so.1",
    "libgcrypt20": "libgcrypt.so.20", "libgpg-error0": "libgpg-error.so.0",
    "liblz4-1": "liblz4.so.1", "liblzma5": "liblzma.so.5",
    "libpcre2-8-0": "libpcre2-8.so.0", "libselinux1": "libselinux.so.1",
    "libsystemd0": "libsystemd.so.0", "libzstd1": "libzstd.so.1",
}

def package(arch, cache):
    deb_arch = {"aarch64": "arm64", "x86_64": "amd64"}[arch]
    packages = json.loads((PORT / "debian.json").read_text())[deb_arch]
    cache.mkdir(parents=True, exist_ok=True)
    destination = PORT / "packages" / arch
    destination.mkdir(parents=True, exist_ok=True)
    for name, member in FILES.items():
        remote, checksum = packages[name]
        archive = cache / Path(remote).name
        if not archive.exists():
            subprocess.run(["curl", "-fLsS", "--retry", "2", "https://deb.debian.org/debian/" + remote,
                            "-o", archive], check=True)
        if hashlib.sha256(archive.read_bytes()).hexdigest() != checksum:
            raise ValueError(f"Incorrect SHA-256 for {archive.name}")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            subprocess.run(["bsdtar", "-xf", archive.resolve()], cwd=work, check=True)
            subprocess.run(["bsdtar", "-xf", next(work.glob("data.tar.*"))], cwd=work, check=True)
            if "/" in member:
                path = work / member
            else:
                path, = [file for d in ("lib", "usr/lib") for file in (work / d).glob("*/" + member)]
            packed = gzip.compress(path.read_bytes(), compresslevel=9, mtime=0)
            (destination / (path.name + ".gz")).write_bytes(packed)
            notice = work / "usr/share/doc" / name / "copyright"
            # Debian sometimes shares /usr/share/doc across binary packages.
            if notice.is_file():
                shutil.copyfile(notice, ROOT / "assets/licenses/session-bus" / name)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("--cache", type=Path, default=ROOT / "target/dbus-debian")
    args = parser.parse_args()
    package(args.arch, args.cache)
