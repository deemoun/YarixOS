# Phase 9.5 and 9.6 performance

The baseline is the Phase 9.4 release with shared Qt already enabled.
Both builds ran on the same host. Each measurement uses three fresh boots
with a clean data disk, one emulated CPU, 768 MiB RAM and networking off.
The table reports medians for each architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 144.24 | 144.24 | 173.56 | 173.55 |
| Editors plus Qt (MiB) | 18.20 | 18.20 | 25.87 | 25.87 |
| Free RAM at desktop (MiB) | 598.00 | 598.00 | 204.63 | 204.66 |
| Free RAM at FeatherPad (MiB) | 591.85 | 591.85 | 170.71 | 170.74 |
| Free RAM at both editors (MiB) | 563.81 | 563.81 | 122.62 | 130.16 |
| RAM used since desktop (MiB) | 34.19 | 34.19 | 82.00 | 74.50 |
| FeatherPad first (ms) | 441 | 445 | 990 | 941 |
| FocusWriter second (ms) | 388 | 382 | 933 | 944 |


## Interpreting the numbers

System size is the installed system.img, excluding installer padding, the
kernel and the separate writable volume. The editor measurement includes
the two application bundles and one copy of the shared Qt runtime.
The memory samples use guest-wide MemFree from /proc/meminfo at the desktop
and two seconds after each window appears. The incremental RAM row is
the difference between the desktop and both-open medians. Guest caches and
background work can cause variations between boots. After the change,
x86_64 free memory with both windows open varied by over 10 MiB across
three boots. The median improvement of 7.54 MiB is within that spread.
The ARM64 image size was unchanged and x86_64 shrank by one 4 KiB block.

The host timer starts at shell command submission and stops when more than
one eighth of sampled display components change. QEMU screenshots are polled
at roughly 50 ms intervals. These are visible-window timings. Differences
near one polling interval are inconclusive. FeatherPad stays open when
FocusWriter launches. Both programs retain the fixed Qt provider, so this
comparison measures the impact of the new system features on existing apps.
The four optional CLI programs could not build with the previous libc.
There is no comparable pre-change startup or RAM measurement for those tools.

## Optional native executables

Stripped, statically linked ELF sizes in bytes. These files are outside both
system images. Headers, licenses and the developer archive are excluded.

| Program | ARM64 | x86_64 |
|---|---:|---:|
| gzappend | 110712 | 127168 |
| gzjoin | 86136 | 102592 |
| minigzip | 114816 | 131336 |
| pkgconf | 116088 | 136712 |
| Total | 427752 | 497808 |

See [build and guest tests](../ports/native-cli/README.md).


See [the individual runs](phase9-6-benchmarks.json),
[the SDK contract](sdk.md#native-c-ports) and
[the original Qt comparison](phase9-performance.md).

To repeat the measurements, run the following on each release build with
the same staged applications and no other QEMU guests running.

```sh
python3 xtask/tests/qt_bench.py aarch64 --output /tmp/arm64.json
python3 xtask/tests/qt_bench.py x86_64 --output /tmp/x86_64.json
```
