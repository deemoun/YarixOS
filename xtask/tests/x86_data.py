"""Provision the writable whole-disk yarix-fs volume for a native x86 session."""
import argparse
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def data_controller(nvme):
    if nvme:
        return "nvme,drive=userdata,serial=YARIX-DATA"
    return "virtio-blk-pci,drive=userdata,disable-legacy=on"


def default_image():
    if sys.platform == "darwin":
        state = Path.home() / "Library/Application Support"
    else:
        state = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
    return state / "YarixOS/x86-64/data.img"


def existing(path):
    try:
        mode = path.lstat().st_mode
    except FileNotFoundError:
        return False
    if not stat.S_ISREG(mode):
        raise ValueError(f"Expected a regular image file at {path}")
    with path.open("rb") as image:
        for offset in (0, 4096):
            image.seek(offset)
            if image.read(8) == b"VIBEFS\x00\x01":
                return True
    raise ValueError(f"{path} has no yarix-fs signature. Choose a different --data path.")


def provision(path):
    path = path.expanduser().absolute()
    if existing(path):
        return path
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=path.parent) as staging:
        image = Path(staging) / "data.img"
        subprocess.run(["cargo", "run", "--quiet", "--locked", "-p", "yarix-fs",
                        "--features", "std", "--example", "yarix-fs", "--",
                        "mkfs", str(image), "--size", "512M"], cwd=ROOT, check=True)
        image.chmod(0o600)
        # Publish a complete image only if another launcher hasn't created it first.
        try:
            os.link(image, path)
        except FileExistsError:
            if not existing(path):
                raise
    return path


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path)
    try:
        print(provision(parser.parse_args().path))
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"{exc}\n")
