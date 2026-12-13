#!/usr/bin/env python3
"""Provision root only on a detached YarixFS data image."""
import argparse
import getpass
import hashlib
import os
from pathlib import Path
import subprocess
import warnings


def verifier(password):
    salt = os.urandom(16)
    return salt + hashlib.scrypt(password, salt=salt, n=16384, r=8, p=1, dklen=32)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path, help="offline data image (stop the guest first)")
    args = parser.parse_args()
    warnings.simplefilter("error", getpass.GetPassWarning)
    password = getpass.getpass("New root password: ").encode()
    if not 8 <= len(password) <= 128 or password != getpass.getpass("Repeat password: ").encode():
        parser.error("enter matching passwords of 8 to 128 bytes")
    tool = Path(__file__).resolve().parents[1] / "target/debug/examples/yarix-fs"
    subprocess.run([tool, "install-root-verifier", args.image], input=verifier(password), check=True)
