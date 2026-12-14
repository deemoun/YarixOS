# Native Open POSIX results after Phase 16

On December 13, 2026, both architectures attempted all 2,037 cases
selected by scripts/locate-test in the [Open POSIX Test Suite from LTP
20240930](https://github.com/linux-test-project/ltp/tree/20240930/testcases/open_posix_testsuite).
The native YarixOS C SDK linked 1,501 guest programs per architecture,
up from 770 in the Phase 15 run. The full run below retains timeouts,
abnormal exits and unresolved results. No narrower retry replaced a result.

| Outcome | ARM64 | x86-64 |
|---|---:|---:|
| Compilation error | 173 | 173 |
| Link error | 0 | 0 |
| Build-only pass | 229 | 229 |
| Compiled program pass | 1,324 | 1,323 |
| Shell assertion pass | 134 | 134 |
| Unsupported | 37 | 37 |
| Unresolved | 65 | 65 |
| Untested | 42 | 42 |
| Failed | 10 | 12 |
| Timeout | 20 | 19 |
| Exit 129 | 1 | 1 |
| Exit 139 | 2 | 0 |
| Exit 142 | 0 | 2 |
| Total | 2,037 | 2,037 |

The [full results](posix-full-results.csv) list each upstream case once.
The [interface results](posix-interface-results.csv) cover 1,573 direct
interface sources including two test framework files excluded by upstream.
The 132 direct compilation errors include those two helpers. The additional
selection contributed 43 compilation errors. Both counts are per target.

## Changes since Phase 15

| Metric | ARM64 before | ARM64 now | x86-64 before | x86-64 now |
|---|---:|---:|---:|---:|
| Compilation errors | 1,003 | 173 | 1,003 | 173 |
| Guest program passes | 730 | 1,324 | 728 | 1,323 |
| All passing outcomes | 994 | 1,687 | 992 | 1,686 |
| Guest passes / linked programs | 94.8% | 88.2% | 94.5% | 88.1% |

The new run adds 595 passing programs on ARM64 and 596 on x86-64.
Each architecture also has one formerly passing program marked unresolved.
Many newly linked programs exercise previously untested paths. Counts
of passing outcomes include shell probes that can refer to other assertions.
These figures do not measure POSIX certification or independent feature coverage.

## Seven differences between architectures

| Interface case | ARM64 | x86-64 |
|---|---|---|
| aio_cancel/5-1 | pass | unresolved |
| fork/1-1 | unresolved | fail |
| mq_timedsend/5-2 | timeout | fail |
| munmap/1-1 | exit 139 | exit 142 |
| munmap/1-2 | exit 139 | exit 142 |
| pthread_setcancelstate/2-1 | unresolved | pass |
| timer_create/8-1 | pass | unresolved |

The ARM64 cancellation case passed in an isolated rerun. The x86-64 timer
case remained unresolved with EINTR during wait after SIGALRM. Both were
passing in Phase 15. The previous differences in mq_notify/4-1 and
shm_open/5-1 now pass on both targets. The shm_open/23-1 stress test
attempts 1,000 concurrent processes and remains unresolved in isolation.

## Remaining work

- Real-time signals, thread priority protocols, credential-changing calls,
  resource limits and memory locking account for many compilation errors.
- Investigate interrupted waits, cancellation races, queue deadlines and
  timer delivery. Review the munmap probes separately from ordinary failures.
- The Phase 16 target of fewer than 200 compilation errors was met.
  The targets of 85% overall passing outcomes, 97% passing guest programs
  and identical outcomes across both architectures remain open.

## Reproduction

See [Phase 16](phase16-posix.md) for the builds, native regression tests
and API limitations. The recorded run used these commands in separate
terminals with independent temporary 1 GiB guests.

```sh
python3 xtask/tests/open_posix.py aarch64 --full --run --guests 4
python3 xtask/tests/open_posix.py x86_64 --full --run --guests 3
```

After both runs finish, run `python3 xtask/tests/posix_report.py`.
The report checks coverage against upstream discovery and rejects missing
or stale result keys. Raw report.json and results.json files are under
target/posix-upstream/full/ARCH and target/posix-upstream/full/extra/ARCH.
Host load can affect timing. Use --reuse --run --resume only with unchanged
binaries, selection and media.

The native regression suite and packaged Workbench passed on both targets.
The x86 desktop booted through UEFI and BIOS. The offline QEMU checks passed
152 kernel tests and 301 userspace tests. The host sandbox denied the HTTP
listener for network-enabled checks.
