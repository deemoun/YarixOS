# Phase 14.1–14.3 on ARM64 and x86_64

## Process lifecycle and signals

Native getppid reports PID 1 after the original parent exits. This does
not grant init a child handle or change authorization checks. A native
SIGCHLD handler opts the parent into child exit notifications. Use waitpid
to collect status. As with other ordinary signals, notifications may coalesce.
Broken pipe writes raise SIGPIPE. Ignore it or install a handler to observe
EPIPE. The SDK also handles SIGTSTP and SIGWINCH. A default terminal stop
is reported as SIGSTOP. SA_RESTART covers interrupted waitpid and ordinary
blocking channel I/O where no data has been transferred. Do not assume all
syscalls restart or that arbitrary library calls are safe inside handlers.

## Terminals and job control

Run `terminal --default-shell bash` and open Terminal. Run
`terminal --default-shell sh` to restore the native default. An explicit
`terminal /bin/sh` bypasses this per-account preference. The setting applies
to the desktop Terminal. SSH and serial logins keep the native shell.

Try `sleep 30`, Ctrl-Z, `jobs`, `bg`, `fg`, then Ctrl-C. The Bash launcher
forwards controls to the foreground process group. LinuxRun supports group
signaling for other members and wait events for stopped and continued
children. General Linux asynchronous handler delivery remains incomplete.

The native SDK exposes /dev/ptmx, /dev/pts/N and /dev/tty through its
descriptor table. Allocate a master with posix_openpt(O_RDWR | O_NOCTTY),
call grantpt and unlockpt, obtain the slave name using ptsname_r, then
open the slave while the master is still available. Use forkpty for a
controlling session. The kernel now publishes numbered slaves across exec. See
[filesystem and terminal updates](phase14-fs-terminal.md) for the
application tests and remaining limits.

## Threading and IPC

Rebuild C code that embeds pthread_mutex_t. Its new layout includes owner
and depth for recursive and error-checking locks. Ordinary uncontended
mutexes still take the atomic fast path. Timed locking uses absolute real
time. Put shared synchronization objects in MAP_SHARED storage. Waiters
on aliases of a shared word use the same kernel key. Private mappings
retain process-local keys.

Cancellation is cooperative for pthread_create workers. pthread_cancel
sets a request. pthread_testcancel and blocking semaphore wait loops check
it when cancellation is enabled. A blocked worker may need a wakeup.
Thread-specific destructors run on cancellation and join returns
PTHREAD_CANCELED. Asynchronous cancellation and cleanup handlers remain
unsupported.

shm_open and sem_open use separate per-UID file names under /data.
Use one leading slash and no further slashes. The ordinary filesystem
permissions and sandbox rules apply. Explicitly unlink objects when done.
Backings can persist across reboot. A concurrent sem_open can return
EAGAIN while the creator initializes the backing file. Shared file mapping
coherence requires matching ranges as described in [Phase 13](phase13-4-performance.md).

## Reproduction

After building the two release images, run the following from the repository root.

```sh
cargo test -p yarixos-ssh
for arch in aarch64 x86_64; do
    sdk/install "$arch"
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/sdk_compat.py "$arch"
    python3 xtask/tests/workbench.py "$arch" --image
    python3 xtask/tests/process_bench.py "$arch" --fork
done
```

## Measurements and verification

The baseline was a9ccc02. Each 768 MiB QEMU guest ran three batches of
21 spawns and three forks. Times and fork costs below are medians. Free
memory is guest-wide MemFree at the end of batch three.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| Spawn to main, ms | 4.750 | 5.032 | 20 | 10 |
| Free memory, KiB | 543,064 | 543,056 | 88,928 | 88,876 |
| Fork to child return, ms | 0.424 | 0.456 | <10 | 10 |
| Clean fork cost, KiB | 40 | 40 | 72 | 84 |
| Additional dirty cost, KiB | 1,024 | 1,024 | 1,028 | 1,028 |

ARM64 spawn time increased 5.9% in the first comparison. A second run on
the new image measured 4.907 ms (+3.3%) and the same free memory. The
x86_64 clock advances in 10 ms ticks. Neither one-tick change establishes
a speed difference.

Both guests passed the native POSIX, SDK compatibility and packaged
workbench suites. The host SSH tests passed with two ignored. The full
ARM64 run passed 152 kernel and 301 userspace tests on an intermediate
build. Later changes received targeted tests, including a fresh POSIX
run after the PTY alias fix.
