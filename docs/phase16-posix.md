# Phase 16 native POSIX work

This describes the native C SDK on ARM64 and x86-64. LinuxRun retains its
own ABI. Build the kernel and SDK together when testing queued signals.
The [upstream results](posix-results.md) and the native regression suite
measure different things. Neither establishes POSIX certification.

## 16.1 Signals

The native set represents signals 1–15 and 17–31. Both kernels retain
the first sender and optional sigval for each pending standard signal.
SIGNAL_QUEUE uses the same destination and UID checks as ordinary delivery.
The userspace trampoline receives the number, PID, UID, value and queued
flag. SA_SIGINFO selects the three-argument handler, including when the
handler uses an alternate stack. Its context pointer is null. Automatic
fault conversion, extended fault details and queued real-time signal
ranges are outside this implementation. If the trampoline interrupts a
libc signal lock, the deferred fallback tries to save the first sender without waiting. Concurrent contention on that same slot can lose metadata.

Use sigwait, sigwaitinfo or sigtimedwait to consume a selected pending
signal. Block the set before creating a producer to avoid a race with
ordinary disposition. sigsuspend temporarily changes the mask. The XSI
helpers sighold, sigrelse, sigset, sigignore and sigpause are available.
Process signals on x86 target the process leader. pthread_kill addresses
a particular native thread in the calling process. Each thread holds its
own interrupted frame. Timer workers use the creating thread for signal
notifications when it is still alive.

## 16.2 C and pthread interfaces

Calendar conversion uses Gregorian cycles and handles negative epoch
seconds. Local time uses the configured fixed UTC offset. There is no
timezone rule database. The reentrant variants use caller storage.
The SDK exposes the native stack minimum, timer and asynchronous request
limits through sysconf. Unsupported recognized options can return -1
without changing errno.

Reader/writer locks use a count or an exclusive sentinel.
The spin lock API parks contending threads on a futex. These locks have
no writer preference. Process-shared barriers and locks require shared
backing with a common futex key. A condition variable reserves the low bit of its
sequence for the chosen clock. Signal, broadcast and cancellation advance
the sequence without changing that bit.

## 16.3 Process creation

The native PC copy-on-write path accepts a worker as caller and copies
its saved registers, FP state, TLS base and errno cell. Only the calling
thread continues in the child. Both ports retain sandbox restrictions.
The regression forks inside a pthread, exits the child with a known code,
then checks waitpid and joins the parent worker. Use async-signal-safe
operations between fork and exec in a multithreaded application. Active
AIO jobs and timer worker state cannot be reused by the child.

## 16.4 Time and interruptible waits

FUTEX_WAIT argument four equal to one opts a wait into signal interruption.
Ordinary mutex waits use zero. The SDK checks the sleep word after
delivery and reports EINTR with a remainder for interrupted relative
sleeps. alarm uses a process-local one-shot native timer. clock_settime
validates the clock and nanoseconds. Valid realtime writes return EPERM
because the SDK has no wall-clock administration capability.

## 16.5 Asynchronous file I/O

The SDK runs up to 128 queued or active operations per process on one
on-demand worker. Positioned reads and writes preserve the shared file
offset. Sync requests run in submission order. Keep each aiocb, descriptor
and buffer live until completion. Check aio_error then call aio_return
once. aio_suspend accepts a relative timeout. aio_cancel can cancel queued
jobs. An operation already in a blocking call can return AIO_NOTCANCELED.
lio_listio supports waiting and asynchronous lists, null entries, LIO_NOP
and group notification. Only priority delta zero is accepted. This is
file I/O. The underlying pread and pwrite constraints still apply.

## 16.6 Accounts and shared memory

pwd.h and grp.h expose root, system, user and nobody with primary group
IDs matching the native accounts. Changes of credentials and general
directory services are outside this API.

The System V subset uses a per-user namespace on /data, supports ftok,
shmget, shmat, shmdt, IPC_STAT and IPC_RMID, and tracks up to 64 local
attachments. IPC_PRIVATE selects a random ID. Named keys use their low
31 bits, so IDs may collide or be reused. Remove objects explicitly.
Removing an object keeps existing mappings alive. Fixed attachment
addresses and IPC_SET are unsupported. The metadata subset does not
include system-wide attachment counts.

## 16.7 Scheduling

The scheduler accepts the caller or a peer PID. The peer path applies
identity and sandbox checks. The native RR interval is 10 ms at default
settings. Nonzero real-time policies retain the privileged kernel check.
pthread_getschedparam and pthread_setschedparam address a live sibling
by a complemented native TID. pthread_create registers the worker and
applies the inherited or explicit policy before returning to the creator.
Nonzero policies require an authorized account. The native
scheduler does not guarantee hard real-time deadlines.

## 16.8–16.9 Regression and upstream testing

Build release media and run from the repository root.

```sh
cargo xtask build --release
./build-x86.sh --native --both
for arch in aarch64 x86_64; do
    sdk/install "$arch"
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/workbench.py "$arch" --image
done
cargo xtask test --timeout 900
python3 xtask/tests/open_posix.py both --full --run --guests 3
python3 xtask/tests/posix_report.py
```

Use --no-net for an offline kernel and userspace run if the host blocks
HTTP listeners. The upstream default remains one disposable guest at a
time. --guests runs independent batches with their own disks. A lock
serializes result snapshots. The 1,000-process shm_open stress probe
gets its own disposable guest to contain any surviving descendants. Increase concurrency only if the host has
enough CPU and RAM. Timing tests can be sensitive to host load. Use
--reuse --run --resume only with identical binaries and media.
