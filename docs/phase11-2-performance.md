# Phase 11.1 and 11.2 performance

The baseline is the Phase 10.6 release with shared Qt already enabled.
Both builds ran on the same host. Each measurement uses three fresh boots
with a clean data disk, one emulated CPU, 768 MiB RAM and networking off.
The table reports medians for each architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 144.24 | 144.24 | 173.56 | 173.56 |
| Editors plus Qt (MiB) | 18.20 | 18.20 | 25.87 | 25.87 |
| Free RAM at desktop (MiB) | 597.94 | 597.93 | 204.64 | 204.63 |
| Free RAM at FeatherPad (MiB) | 591.79 | 591.77 | 170.72 | 170.71 |
| Free RAM at both editors (MiB) | 563.74 | 563.73 | 126.02 | 122.61 |
| RAM used since desktop (MiB) | 34.20 | 34.20 | 78.62 | 82.02 |
| FeatherPad first (ms) | 443 | 464 | 1030 | 979 |
| FocusWriter second (ms) | 383 | 402 | 988 | 975 |

Free memory is guest-wide. Launches are timed to first visible paint,
including serial dispatch and framebuffer sampling. Small changes can be
boot or host timing noise. The system image excludes the boot kernel and
optional tools. No extra service is started at boot.

## Optional native executables

Port baselines come from the [Phase 10.6 records](phase10-6-benchmarks.json).
Sizes are stripped ELF bytes divided by 1024. Command times are medians
of five warm serial round trips, including shell dispatch, output and exit.
Git and nano use --version. This is not time to interactive readiness.
Nano changed from tiny single-byte mode to the UTF-8 non-tiny build.
The separate Git 2.48.1 tool hashes a six-byte file on each run.

| Architecture | Program | Before KiB | After KiB | Before ms | After ms |
|---|---|---:|---:|---:|---:|
| aarch64 | git | 164.3 | 172.3 | 5.64 | 5.86 |
| aarch64 | nano | 176.3 | 396.6 | 6.88 | 8.71 |
| aarch64 | git-hash-object | — | 72.1 | — | 7.99 |
| aarch64 | unixcheck | 108.1 | 108.1 | — | — |
| aarch64 | compatcheck | — | 88.2 | — | — |
| x86_64 | git | 184.6 | 188.6 | 33.65 | 34.3 |
| x86_64 | nano | 204.4 | 460.8 | 37.96 | 50.37 |
| x86_64 | git-hash-object | — | 88.3 | — | 36.46 |
| x86_64 | unixcheck | 128.2 | 128.2 | — | — |
| x86_64 | compatcheck | — | 100.2 | — | — |

Run xtask/tests/qt_bench.py on each release, then use
xtask/tests/unix_ports.py with the matching optional binaries. Both
accept aarch64 or x86_64. The tests run in QEMU, not on physical machines.
See [raw samples](phase11-2-benchmarks.json) and [port scope](../ports/unix/README.md).
