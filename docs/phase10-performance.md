# Phase 10.1 and 10.2 performance

The baseline is the Phase 9.6 release with shared Qt already enabled.
Both builds ran on the same host. Each measurement uses three fresh boots
with a clean data disk, one emulated CPU, 768 MiB RAM and networking off.
The table reports medians for each architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 144.24 | 144.24 | 173.55 | 173.56 |
| Editors plus Qt (MiB) | 18.20 | 18.20 | 25.87 | 25.87 |
| Free RAM at desktop (MiB) | 598.00 | 597.99 | 204.66 | 204.64 |
| Free RAM at FeatherPad (MiB) | 591.85 | 591.85 | 170.74 | 170.72 |
| Free RAM at both editors (MiB) | 563.80 | 563.53 | 122.65 | 122.62 |
| RAM used since desktop (MiB) | 34.20 | 34.46 | 82.01 | 82.02 |
| FeatherPad first (ms) | 446 | 477 | 997 | 991 |
| FocusWriter second (ms) | 390 | 361 | 939 | 947 |


The system image grew by 4 KiB on ARM64 and 8 KiB on x86_64. Desktop free
RAM decreased by 4 KiB and 16 KiB respectively. With both editors open,
the final free-memory samples spanned 3.24 MiB on ARM64 and 7.70 MiB on
x86_64. Both median shifts were smaller than the observed spread. All four
startup shifts were smaller than a single screenshot polling interval.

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
The SQLite and Lua ports and posixcheck are new. They have no comparable
pre-change startup or RAM measurement.

## Optional native executables

Stripped, statically linked executables outside the base images. Times are
the median of five warm command executions in a separate guest after smoke
tests. They include shell dispatch, program work and the serial response.
Lua and SQLite evaluate 72 times 2. The diagnostic runs all checks, including
a second process and a deliberate sleep.

| Program | ARM64 bytes | x86_64 bytes | ARM64 ms | x86_64 ms |
|---|---:|---:|---:|---:|
| lua | 270496 | 311592 | 15.3 | 69.42 |
| sqlite3 | 703256 | 789432 | 29.16 | 115.87 |
| posixcheck | 143520 | 176456 | 26.39 | 111.76 |
| Total bytes | 1117272 | 1277480 |  |  |

## Existing C applications rebuilt with the SDK

These optional executables use the same port configuration as in Phase 9.6.
The before column uses the recorded Phase 9.6 build sizes. Values are bytes.

| Program | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| gzappend | 110712 | 110744 | 127168 | 127200 |
| gzjoin | 86136 | 86168 | 102592 | 102624 |
| minigzip | 114816 | 114848 | 131336 | 135464 |
| pkgconf | 116088 | 120216 | 136712 | 136744 |

See [build and guest tests](../ports/native10/README.md).


See [the individual runs](phase10-benchmarks.json),
[the SDK contract](sdk.md#shared-files-and-threading) and
[the original Qt comparison](phase9-performance.md).

To repeat the measurements, run the following on each release build with
the same staged applications and no other QEMU guests running.

```sh
python3 xtask/tests/qt_bench.py aarch64 --output /tmp/arm64.json
python3 xtask/tests/qt_bench.py x86_64 --output /tmp/x86_64.json
```
