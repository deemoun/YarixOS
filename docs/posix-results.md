# Native POSIX interface results

The December 13, 2026 run used the [Open POSIX Test Suite in LTP 20240930](https://github.com/linux-test-project/ltp/tree/20240930/testcases/open_posix_testsuite)
with the native YarixOS C SDK. The runner compiled direct C cases under
`conformance/interfaces/*/*.c` without changing the sources. It excludes
nested speculative tests, functional and stress tests, and tests of other
POSIX profiles. These results measure this build and harness. They are
insufficient for certification or a percentage of POSIX implemented.

| Outcome | ARM64 | x86_64 |
|---|---:|---:|
| C sources examined | 1,573 | 1,573 |
| Failed compilation | 1,422 | 1,422 |
| Compile-only case passed | 1 | 1 |
| Linked and run in QEMU | 150 | 150 |
| Guest pass | 124 | 124 |
| Guest unsupported | 24 | 24 |
| Guest unresolved | 2 | 2 |
| Guest failure or timeout | 0 | 0 |

[Per-case results](posix-interface-results.csv) include every attempted source.
The compile-only test is `pthread_once/4-1-buildonly.c`. It has no main function.
The two unresolved probes were `mmap/3-1.c` (no MAP_FIXED) and
`munmap/2-1.c` (no /dev/zero). The unsupported results include scheduling,
priority ceilings, memory locking, mappings and CPU clocks. The sleep
parameter matrix needs about 27 seconds, so its timeout is 60 seconds.

The largest groups by first compiler diagnostic involved pthread_setcancelstate
(133), mqueue.h (120), stack_t (88) and fork (87). A single test can need
multiple missing interfaces. Some cases also assume upstream build
configuration or support files. The runner uses standalone translation
units, so a compile error does not always indicate missing kernel support.

## Reproduce

Build release images first. The host needs Python 3.12 or newer, curl, Clang,
the native SDK prerequisites and QEMU for each target.

```sh
set -e
for arch in aarch64 x86_64; do
    sdk/install "$arch"
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/sdk_compat.py "$arch"
done
python3 xtask/tests/open_posix.py both --run
```

The last command checks the pinned archive digest, builds the interface
cases, then runs linked programs in disposable guests with networking disabled.
Use `--reuse --run` with an architecture to repeat the guest portion.
Compilation diagnostics and guest output are in
`target/posix-upstream/ARCH/report.json` and `results.json`. Review the
outcome counts, since unsupported cases and compiler errors are recorded
without aborting the run.

The separate SDK tests cover LinuxRun child processes, signals and page
faults. LinuxRun uses the Linux ABI and its results are excluded from the
native totals.
