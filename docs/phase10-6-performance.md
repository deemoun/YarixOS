# Phase 10.5 and 10.6 performance

The baseline is the Phase 10.4 release with shared Qt already enabled.
Both builds ran on the same host. Each measurement uses three fresh boots
with a clean data disk, one emulated CPU, 768 MiB RAM and networking off.
The table reports medians for each architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 144.24 | 144.24 | 173.56 | 173.56 |
| Editors plus Qt (MiB) | 18.20 | 18.20 | 25.87 | 25.87 |
| Free RAM at desktop (MiB) | 597.99 | 597.93 | 204.63 | 204.64 |
| Free RAM at FeatherPad (MiB) | 591.85 | 591.79 | 170.71 | 170.72 |
| Free RAM at both editors (MiB) | 563.80 | 563.73 | 122.61 | 122.30 |
| RAM used since desktop (MiB) | 34.20 | 34.20 | 82.02 | 82.34 |
| FeatherPad first (ms) | 441 | 441 | 990 | 985 |
| FocusWriter second (ms) | 387 | 334 | 942 | 939 |

Free RAM is guest-wide. Launch times include the wait for the window.
The small sample and boot-to-boot variation preclude a speedup claim.
The x86_64 two-editor workload used 328 KiB more RAM relative to desktop.
The ARM64 two-editor increment was unchanged.

## Optional native ports

These tools had no Phase 10.4 equivalent. The time column is the median
of five warm --version round trips after exercising each program, including
the serial shell, printing and exit. It does not measure time to a usable
editor. Size is the stripped static ELF on disk.

| Target | Program | KiB | Round trip (ms) |
|---|---|---:|---:|
| aarch64 | git | 164.3 | 5.64 |
| aarch64 | nano | 176.3 | 6.88 |
| aarch64 | unixcheck | 108.1 | — |
| x86_64 | git | 184.6 | 33.65 |
| x86_64 | nano | 204.4 | 37.96 |
| x86_64 | unixcheck | 128.2 | — |

Reproduce with xtask/tests/qt_bench.py on each release and
xtask/tests/unix_ports.py on the optional build. Both accept aarch64 or
x86_64. See [raw samples](phase10-6-benchmarks.json) and
[port limitations](../ports/unix/README.md).
