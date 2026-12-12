"""Run app compatibility checks on both YarixOS guest architectures."""
import argparse
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
CHECKS = (
    "file_opener", "chmod_guest", "dbus_guest", "linux_qt", "linux_editor", "qt_appearance",
    "featherpad_guest", "gemini_guest", "qt_drop",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("architectures", nargs="*", metavar="ARCH")
    args = parser.parse_args()
    architectures = args.architectures or ("aarch64", "x86_64")
    failed = []
    for arch in architectures:
        if arch not in ("aarch64", "x86_64"):
            parser.error(f"unsupported architecture {arch}")
        for check in CHECKS:
            print(f"Running {check} on {arch}", flush=True)
            result = subprocess.run([sys.executable, str(HERE / f"{check}.py"), arch])
            if result.returncode:
                failed.append(f"{check} ({arch})")
    if failed:
        sys.exit("Failed checks: " + ", ".join(failed))


if __name__ == "__main__":
    main()
