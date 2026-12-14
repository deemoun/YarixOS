# Phase 11.3 and 11.4 performance

The baseline is the Phase 11.2 release with shared Qt already enabled.
Both builds ran on the same host. Each measurement uses three fresh boots
with a clean data disk, one emulated CPU, 768 MiB RAM and networking off.
The table reports medians for each architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 144.24 | 144.24 | 173.56 | 173.56 |
| Editors plus Qt (MiB) | 18.20 | 18.20 | 25.87 | 25.87 |
| Free RAM at desktop (MiB) | 597.94 | 597.94 | 204.63 | 204.64 |
| Free RAM at FeatherPad (MiB) | 591.79 | 591.79 | 170.71 | 170.72 |
| Free RAM at both editors (MiB) | 563.74 | 563.73 | 130.13 | 122.62 |
| RAM used since desktop (MiB) | 34.20 | 34.21 | 74.50 | 82.02 |
| FeatherPad first (ms) | 443 | 446 | 939 | 1001 |
| FocusWriter second (ms) | 383 | 383 | 936 | 998 |

Free RAM is guest-wide. Editor launches include serial dispatch and
framebuffer sampling. Treat small differences as noise. System image size
excludes the separately booted kernel and optional packages.

On x86_64 the median with both editors open fell by 7.52 MiB of free RAM.
The before and after ranges overlap. Each editor took 62 ms longer at
the median. The packages were absent from these desktop tests, so these
three runs cannot attribute the differences to either port. Desktop free
memory changed by 4 KiB on x86_64 and was unchanged on ARM64.

## Optional tools

| Metric | ARM64 | x86_64 |
|---|---:|---:|
| Core archive (MiB) | 14.34 | 14.14 |
| Experimental HTTPS overlay (MiB) | 13.18 | 12.70 |
| Previous SDK Git 0.99 --version (ms) | 5.86 | 34.3 |
| LinuxRun Git 2.39.5 --version (ms) | 46 | 325 |
| Local clone (ms) | 167 | 878 |
| Local push (ms) | 524 | 2923 |
| Fast-forward pull (ms) | 596 | 3178 |
| MC panels visible (ms) | 192 | 1227 |

The historical [SDK sample](phase11-2-performance.md) ran a much smaller
plumbing tool. The two Git executables differ in features and ABI.
Version timings are medians of five serial command round trips. Other
tool timings are single observations from a fresh guest with both archives
installed. MC timing ends when a file name and function key labels appear.
Clone uses a one-file repository. Push sends two commits to an empty
bare repository and pull updates the first clone. No earlier equivalent
operations were available. No network throughput or process RSS was measured.

Run xtask/tests/qt_bench.py on each release, then follow the
[package guide](../ports/workbench/README.md) with --https enabled for the
offline transport probe. See the [raw results](phase11-4-benchmarks.json).
