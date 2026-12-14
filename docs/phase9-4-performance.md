# Phase 9.3 and 9.4 performance

The baseline is the Phase 9.2 release with shared Qt already enabled.
Both builds ran on the same host. Each measurement uses three fresh boots
with a clean data disk, one emulated CPU, 768 MiB RAM and networking off.
The baseline and final runs took place in different sessions. The table
reports medians for each architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 144.13 | 144.24 | 173.44 | 173.56 |
| Editors plus Qt (MiB) | 18.20 | 18.20 | 25.87 | 25.87 |
| Free RAM at desktop (MiB) | 598.09 | 598.01 | 204.66 | 204.64 |
| Free RAM with FeatherPad open (MiB) | 591.94 | 591.85 | 170.75 | 170.72 |
| Free RAM with both editors open (MiB) | 562.35 | 563.81 | 130.57 | 130.13 |
| RAM used since desktop (MiB) | 35.74 | 34.20 | 74.09 | 74.51 |
| FeatherPad first (ms) | 437 | 441 | 977 | 988 |
| FocusWriter second (ms) | 382 | 386 | 938 | 931 |

The system image grew by 108 KiB on ARM64 and 124 KiB on x86_64.
Both editor bundles plus Qt stayed byte-for-byte equal in total size.
Median idle free RAM fell by 80 KiB and 20 KiB respectively. The largest
startup change was 11 ms, below the resolution of this test. The ARM64
baseline varied by 3.3 MiB with both editors open, so the 1.46 MiB gain
does not establish a memory saving.

## Interpreting the numbers

System size is the installed system.img, excluding installer padding, the
kernel and the separate writable volume. The editor measurement includes
the two application bundles and one copy of the shared Qt runtime.
The memory samples use guest-wide MemFree from /proc/meminfo at the desktop
and two seconds after each window appears. The incremental RAM row is
the difference between the desktop and both-open medians. Guest caches and
background work can cause variations between boots.

The host timer starts at shell command submission and stops when more than
one eighth of sampled display components change. QEMU screenshots are polled
at roughly 50 ms intervals. These are visible-window timings. Differences
near one polling interval are inconclusive. FeatherPad stays open when
FocusWriter launches. Both programs retain the fixed Qt provider, so this
comparison measures the impact of the new system features on existing apps.
The signed SDK library test exercises dynamic linking separately.

See [the individual runs](phase9-4-benchmarks.json),
[the SDK contract](sdk.md#native-dynamic-libraries-phase-93-and-94) and
[the original Qt comparison](phase9-performance.md).

To repeat the measurements, run the following on each release build with
the same staged applications and no other QEMU guests running.

```sh
python3 xtask/tests/qt_bench.py aarch64 --output /tmp/arm64.json
python3 xtask/tests/qt_bench.py x86_64 --output /tmp/x86_64.json
```
