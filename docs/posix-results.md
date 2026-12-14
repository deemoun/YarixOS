# Native Open POSIX results

The December 13, 2026 run used the [Open POSIX Test Suite in LTP 20240930](https://github.com/linux-test-project/ltp/tree/20240930/testcases/open_posix_testsuite)
with the native YarixOS C SDK. Both architectures attempted all 2,037
cases selected by upstream scripts/locate-test. Every linked program and
numbered shell script ran in QEMU. No guest timed out or exited prematurely.

| Outcome | ARM64 | x86_64 |
|---|---:|---:|
| Compilation error | 1,003 | 1,003 |
| Build-only pass | 130 | 130 |
| Compiled program pass | 730 | 728 |
| Shell assertion pass | 134 | 134 |
| Unsupported | 24 | 24 |
| Unresolved | 12 | 14 |
| Untested | 3 | 3 |
| Failed | 1 | 1 |
| Total | 2,037 | 2,037 |

[Full results](posix-full-results.csv) list each upstream case once. Of
770 compiled guest programs, 730 passed on ARM64 and 728 on x86-64.
The shell scripts mostly refer to assertions covered elsewhere. Treat
their exit codes separately when estimating coverage. These results do
not establish POSIX certification.

The [historical interface selection](posix-interface-results.csv) lists
all 1,573 direct interface C sources, including two helper files under
testfrmw excluded from upstream totals. The full report uses the latest
complete runs without substituting results from narrower retries.

## Remaining gaps

- Both guests failed sem_unlink/4-1. The upstream source passes an
  uninitialized character array as the name. It expects ENOENT, but
  the input does not reliably designate a nonexistent semaphore.
- The only differences were mq_notify/4-1 and shm_open/5-1. Both passed
  on ARM64. On x86-64 the first reported an unresolved notification
  check and the second reported errno 24 from fork.
- Missing headers include aio.h, pwd.h and sys/shm.h. Other compilation
  errors include missing declarations, constants and types. Unsupported,
  unresolved and untested outcomes remain open.
- See [Phase 15](phase15-posix.md) for behavior and limitations. The
  native POSIX and packaged workbench regressions passed on both targets.
  The offline kernel and userspace suites passed 152 and 301 tests.
  The sandbox denied the HTTP listener for network-enabled tests.

## Reproduce

Build current release media first. From the repository root run

```sh
set -e
for arch in aarch64 x86_64; do
    sdk/install "$arch"
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/workbench.py "$arch" --image
done
python3 xtask/tests/open_posix.py both --full --run
python3 xtask/tests/posix_report.py
```

The harness verifies the pinned archive digest and uses disposable
1 GiB guests in batches of up to 150 cases. The direct and additional
cases write report.json and results.json under target/posix-upstream/full/ARCH
and target/posix-upstream/full/extra/ARCH. Use --full --reuse --run --resume
only with unchanged binaries. The report checks coverage against upstream
discovery and rejects missing or stale result keys.
