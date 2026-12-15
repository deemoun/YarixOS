"""Compare ARM CPU cube rendering on regular VirtIO 2D, one guest at a time."""
import argparse
import re
import statistics

from linux_qt import guest_session, wait_for


def sample(profile):
    with guest_session("aarch64", profile=profile, bootargs="virgl=on") as (guest, _, _):
        for option in ("", "--upscale"):
            values = []
            for _ in range(3):
                guest.stdin.write(f"game3d --bench {option}\r".encode())
                guest.stdin.flush()
                output = wait_for(guest, b" FPS")
                values.append(int(re.search(rb"game3d: (\d+) FPS", output)[1]))
            print(profile, option or "native", values, "median", statistics.median(values), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profiles", nargs="*", default=["debug"],
                        help="build profiles or absolute directories with kernel.bin and system.img")
    for profile in parser.parse_args().profiles:
        sample(profile)
