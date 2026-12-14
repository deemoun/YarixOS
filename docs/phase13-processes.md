# Native processes and signals on ARM64 and x86_64

Measured December 13, 2026. Times are guest milliseconds. Memory is KiB.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| Spawn to main, median | 4.714 | 4.942 | 30 | 10 |
| Free before first batch | 544,816 | 544,760 | 86,656 | 89,872 |
| Free after third batch | 544,688 | 544,648 | 86,328 | 89,508 |
| Fork to child return, median | — | 0.238 | — | Below one tick |
| Clean fork memory, median | — | 40 | — | 72 |
| Extra after touching 1 MiB, median | — | 1,024 | — | 1,028 |

ARM64 startup measured 0.228 ms slower (4.8%) with 40 KiB less free after
the workload. x86_64 measured two ticks faster and had 3,180 KiB more free
after the workload. The low-resolution clock and single boot per comparison
make the x86_64 timing directional. In an earlier run with the same page-table
optimization the x86_64 batch medians were 10, 20 and 20 ms.

| Guest and build | Batch medians, µs | Free before → after each batch, KiB |
|---|---|---|
| ARM64 baseline | 4850, 4714, 4700 | 544816 → 544620, 544620 → 544688, 544688 → 544688 |
| ARM64 final | 4942, 4848, 5852 | 544760 → 544580, 544580 → 544648, 544648 → 544648 |
| x86_64 baseline | 20000, 30000, 30000 | 86656 → 86328, 86328 → 86328, 86328 → 86328 |
| x86_64 final | 20000, 10000, 10000 | 89872 → 89508, 89576 → 89508, 89576 → 89508 |

The separate fork probe recorded 1276, 234 and 238 µs on ARM64 and
10000, 0 and 0 µs on x86_64. Clean costs were 40, 40, 40 KiB and 76, 72,
72 KiB respectively. Preliminary x86_64 measurements showed 2232 KiB
with the eager heap copy and 960 KiB after deferring heap copies but before
sharing supervisor page tables.

## Verification

Both final release images passed the native and shell checks. On each
architecture the selected Open POSIX run examined 571 sources. All 102
linked probes passed. The other 469 failed compilation. Common missing
interfaces include stack_t, siginfo_t, pthread_setcancelstate, SIGABRT and
SIGCHLD. The ARM64 full run passed 152 kernel and 301 user-space tests
in 419.07 seconds. That run started before the last SIGCONT callback fix.
The native and upstream runs include that fix. SDK compatibility checks
and Git, Directory Navigator and Midnight Commander smoke tests passed
on both architectures during development.

## Measurement method

Each release guest booted in QEMU with 768 MiB of configured memory and
a disposable data disk. The baseline was the process-group implementation
before native fork, image replacement and asynchronous delivery. Both runs
used the same small C program, rebuilt with the matching SDK and copied to
the data disk. Each guest ran three batches of 21 sequential launches.
The parent read the guest monotonic clock immediately before posix_spawn.
The child sampled it on entering main and sent that timestamp through a pipe.
Waiting, reading the result and reaping the child are outside the timed interval.
The comparison uses the median of the three batch medians.

MemFree comes from /proc/meminfo immediately before and after each batch.
It measures guest-wide free memory, including changes from caches and background
services. It cannot isolate process RSS or the host's QEMU footprint.
The x86_64 guest clock ticks every 10 ms. A zero sample means both timestamps
fell in the same tick. Compare each architecture with its own baseline.

## Copy-on-write check

In a separate probe the parent writes to each 4 KiB page in a 1 MiB buffer.
The child reads every page and waits on a pipe. The parent samples free memory,
then tells the child to modify every page and samples again before the child
exits. The parent verifies its own bytes are unchanged. The clean cost includes
the child's page tables and kernel metadata. The dirty delta includes incidental
writes outside the buffer. The previous SDK had no native fork to benchmark.

ARM64 retains immutable versions of anonymous regions and uses sparse private
overlays. After eight versions it consolidates committed pages to bound lookup
cost. On x86_64 the kernel retains supervisor mappings for the boot, copies
table levels on the way to a new user mapping and shares private frames until
a write fault. Both CPU stores and kernel writes to user memory must respect
copy-on-write.

## Reproduction

Build each release image with the matching SDK, then run these commands
from the repository root. Run the benchmarks separately from builds and tests.

```sh
cargo xtask build --release
./build-x86.sh --native --both
sdk/install aarch64
sdk/install x86_64
python3 xtask/tests/process_bench.py aarch64 --fork
python3 xtask/tests/process_bench.py x86_64 --fork
python3 xtask/tests/posix_suite.py aarch64
python3 xtask/tests/posix_suite.py x86_64
python3 xtask/tests/open_posix.py both --process --run
cargo xtask test --timeout 900
```

The [SDK documentation](sdk.md) describes supported calls and restrictions.
The native tests exercise fork isolation, inherited pipes, PID preservation,
failed exec, PATH search, close-on-exec, inherited child waits, changed process
groups, stop and resume status, and a signal handler interrupting a busy loop.
The Open POSIX subset includes direct C sources from twelve interface
directories. Fork coverage here comes from the native tests and signal tests
which fork children. The upstream fork-specific programs require additional
interfaces, including pthread cancellation. No POSIX certification is implied.
