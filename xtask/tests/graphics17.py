"""Run after cargo xtask build. Each ARM64 desktop gets a disposable disk."""
import re
from statistics import median
from linux_qt import guest_session, wait_for, screenshot


def benchmark():
    samples = {}
    with guest_session("aarch64", profile="debug") as (guest, _, _work):
        for _ in range(3):
            guest.stdin.write(b"gfxbench\r")
            guest.stdin.flush()
            data = wait_for(guest, b"scenes/s").decode(errors="replace")
            for name, ns in re.findall(r"([A-Za-z ]+): (\d+) ns/pass", data):
                samples.setdefault(name.strip(), []).append(int(ns))
    assert len(samples) == 3 and all(len(v) == 3 for v in samples.values()), samples
    for name, values in samples.items():
        print(f"{name}: {values}, median {median(values)} ns/pass")


def meter():
    with guest_session("aarch64", profile="debug", bootargs="fps perfpanel") as (guest, monitor, work):
        stats = wait_for(guest, b"staged ")
        assert b"render p95" in stats and b"fps)" in stats, stats
        print(stats.decode(errors="replace"))
        pixels = screenshot(monitor, work / "fps.ppm")
        assert pixels[:3] == bytes.fromhex("101820"), "missing FPS background"
        assert bytes.fromhex("73e9c6") in pixels[:1280*24*3], "missing FPS text"


if __name__ == "__main__":
    benchmark()
    meter()
