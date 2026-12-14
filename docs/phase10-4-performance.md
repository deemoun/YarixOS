# Phase 10.3 and 10.4 performance

The baseline is the Phase 10.2 release with shared Qt already enabled.
Both builds ran on the same host. Each measurement uses three fresh boots
with a clean data disk, one emulated CPU, 768 MiB RAM and networking off.
The table reports medians for each architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 144.24 | 144.24 | 173.56 | 173.56 |
| Editors plus Qt (MiB) | 18.20 | 18.20 | 25.87 | 25.87 |
| Free RAM at desktop (MiB) | 597.99 | 597.99 | 204.64 | 204.64 |
| Free RAM at FeatherPad (MiB) | 591.85 | 591.85 | 170.72 | 170.71 |
| Free RAM at both editors (MiB) | 563.80 | 563.80 | 122.62 | 122.62 |
| RAM used since desktop (MiB) | 34.20 | 34.20 | 82.02 | 82.02 |
| FeatherPad first (ms) | 441 | 440 | 984 | 995 |
| FocusWriter second (ms) | 383 | 385 | 937 | 938 |


Both system images kept their exact size. Median free RAM with both editors
open was unchanged. The largest startup difference was 11 ms, below the
50 ms polling interval. The four existing C applications retained their
exact executable sizes after rebuilding.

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
The two Hunspell utilities and the C++ runtime probe are new. They have no comparable
pre-change startup or RAM measurement.

## Optional native executables

Stripped, statically linked executables outside the base images. Times are
the median of five warm command executions in a separate guest after smoke
tests. They include shell dispatch, program work and the serial response.
hzip compresses a six-line, 40-byte dictionary and hunzip prints the decoded
text. cxxcheck exercises STL, exceptions, RTTI and secure temporary files.
These are command latency measurements, not compression throughput. The
shared-library smoke test uses separate images with two optional libraries.

| Program | ARM64 bytes | x86_64 bytes | ARM64 ms | x86_64 ms |
|---|---:|---:|---:|---:|
| cxxcheck | 242472 | 316416 | 11.18 | 58.11 |
| hzip | 246472 | 316328 | 10.09 | 59.15 |
| hunzip | 435040 | 545856 | 12.34 | 61.98 |
| Total bytes | 923984 | 1178600 |  |  |

## Existing C applications rebuilt with the SDK

These optional executables use the same port configuration as in Phase 10.2.
The before column uses the recorded Phase 10.2 rebuild sizes. Values are bytes.

| Program | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| gzappend | 110744 | 110744 | 127200 | 127200 |
| gzjoin | 86168 | 86168 | 102624 | 102624 |
| minigzip | 114848 | 114848 | 135464 | 135464 |
| pkgconf | 120216 | 120216 | 136744 | 136744 |

See [build and guest tests](../ports/native-cxx/README.md).


See [the individual runs](phase10-4-benchmarks.json),
[the SDK contract](sdk.md#native-c-and-shared-libraries) and
[the original Qt comparison](phase9-performance.md).

To repeat the measurements, run the following on each release build with
the same staged applications and no other QEMU guests running.

```sh
python3 xtask/tests/qt_bench.py aarch64 --output /tmp/arm64.json
python3 xtask/tests/qt_bench.py x86_64 --output /tmp/x86_64.json
```
