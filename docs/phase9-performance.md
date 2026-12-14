# Phase 9 native Qt measurements

FeatherPad and FocusWriter share one native Qt library. The numbers compare
the original standalone release images and the shared builds. The footprint
includes both app bundles, manifests, resources and one copy of the shared
library. System image sizes include the rest of the OS and alignment padding.

| Metric | ARM64 static | ARM64 shared | x86_64 static | x86_64 shared |
|---|---:|---:|---:|---:|
| Editor bundles and runtime, MiB | 32.13 | 18.20 | 45.87 | 25.87 |
| System image, MiB | 158.06 | 144.13 | 193.43 | 173.44 |
| Free RAM with desktop, MiB | 584.16 | 598.10 | 204.46 | 204.66 |
| Free RAM with FeatherPad open, MiB | 578.03 | 591.96 | 171.40 | 170.75 |
| Free RAM with both editors open, MiB | 550.02 | 563.91 | 110.48 | 128.02 |
| RAM used since desktop, both open, MiB | 34.14 | 34.19 | 93.98 | 76.64 |
| FeatherPad first, ms | 442 | 461 | 938 | 892 |
| FocusWriter second, ms | 490 | 344 | 1263 | 936 |

## What changed

Sharing removes about 43% of the combined installed editor footprint on
each architecture. On ARM64 the system image is resident at boot and the
loader maps its read-only pages directly. Most of the RAM gain is already
visible at the desktop. The extra RAM used to open both editors changes
very little. On x86_64 the first editor loads the common runtime and the
second reuses its immutable frames. The first editor alone can cost more
memory. Compare changes within each architecture because boot reservations
and image placement differ.

## Method

Each configuration used three fresh release boots on the same host with
QEMU 11.1.4, one emulated CPU, 768 MiB RAM, no network and a new disposable
data disk. ARM64 used the virt machine and x86_64 booted the q35 ISO.
Disk measurements use the contents of system.img, excluding installation
media and the disposable disk.

The table reports medians. The test samples guest-wide MemFree from
/proc/meminfo after a one-second desktop settling period and two seconds
after each window appears. This includes kernel and cache effects. It
cannot be interpreted as process RSS. The incremental RAM row subtracts
the two reported free-memory medians.

Timing runs from sending the shell command to the first display capture
where more than one eighth of sampled color components change. QEMU
screenshots are polled at roughly 50 ms intervals. This measures visible
startup, with no guarantee of input readiness. Small differences within
a polling interval are inconclusive. FeatherPad always starts first and
stays open while FocusWriter launches, so the second timing includes
runtime reuse. These measurements do not predict standalone FocusWriter
startup or physical hardware performance.

See the [raw samples](phase9-benchmarks.json) and
[reproduction steps](../ports/qt/shared/README.md).

FocusWriter appeared 146 ms sooner on ARM64 and 327 ms sooner on x86_64.
FeatherPad took 19 ms longer on ARM64 and 46 ms less on x86_64, both
within one polling interval. With both editors open, median free RAM
increased by 13.89 MiB and 17.54 MiB respectively.
