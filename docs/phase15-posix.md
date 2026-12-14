# Phase 15 native C SDK and LinuxRun

Both native targets expose the same SDK interfaces. LinuxRun uses a separate
ABI for the packaged terminal applications.

## 15.1 Thread cancellation

Pair pthread_cleanup_push and pthread_cleanup_pop in one lexical scope.
Cancellation and pthread_exit run outstanding handlers in reverse order
before thread-specific destructors. A canceled pthread_once initializer
becomes eligible for retry. Deferred cancellation remains the default.
Condition, semaphore, queue and join waits register a futex word before
sleeping. A canceled condition waiter reacquires the mutex before cleanup.
A canceled joiner leaves the target joinable.

Use asynchronous cancellation only in code that can be interrupted at any
instruction. The kernel redirects the selected sibling to a non-returning
userspace callback at kernel exit. Interrupting an allocator, a mutex owner,
or an arbitrary C library call can leave the process inconsistent. Deferred
cancellation does not interrupt every I/O or sleep syscall.

## 15.2 Message queues

Use mqueue.h for per-user named queues, timed and ordinary send/receive,
attributes, notification, close and unlink. Highest priority wins, with FIFO
order among ties. Priorities range from 0 through 32767. Each queue holds
1–128 messages of up to 8192 bytes each. Defaults are 10 and 8192.
There are 64 descriptors per process and 64 blocked reader slots per queue.

A shared mapping under /data holds fixed-size slots. Publishing a sequence
number commits the payload. After owner death the next accessor can reclaim
the PID lock and reconstruct the count from published slots. This covers
process death with a surviving mapping. It does not guarantee power-loss
durability, detection of reused PIDs, or immediate wakeup of an existing
sleeper without another accessor. Unlink explicitly to remove backing.
Opening shared backing requires read/write access. Descriptor flags are
copied at fork. Serialize close with operations on that descriptor.

mq_notify accepts SIGEV_NONE, SIGEV_SIGNAL and SIGEV_THREAD. Registration
is one-shot. A local worker waits for a generation change. Function pointers
and signal numbers stay in the registering process. Close cancels a pending
registration on its descriptor. Custom thread attributes are not applied.

## 15.3 Signal stacks

sigaltstack records per-thread stack storage. SA_ONSTACK switches the C
handler to that storage on both ARM64 and x86-64. The trampoline still
requires a usable ordinary stack. This does not provide stack-overflow
recovery. Keep the buffer live until disabled. The minimum is 8192 bytes.

## 15.4 Process creation

Native fork uses copy-on-write and can run from the main thread while workers
exist. Only the caller continues in the child. ARM64 invalidates private
writable translations under the VM lock before publishing new layers.
The PC port serializes the snapshot on the boot CPU. [Phase 16](phase16-posix.md)
also permits worker callers. Sandbox restrictions remain. Runtime lock contention can return
EAGAIN. Use async-signal-safe operations in the child until exec or _exit.

pthread_atfork runs prepare hooks in reverse order and parent or child hooks
in registration order. The child inherits the calling thread's mask and
alternate stack and clears pending signals, timer and notification workers.

## 15.5 Memory

Opening /dev/zero through the SDK supplies zero reads, discarded writes and
anonymous mapping backing. MAP_FIXED stages the backing object before
replacing a page-aligned range in one kernel operation. Both ports preserve
the surrounding pages when a range splits a mapping. The SDK synchronizes
shared views before replacement or partial unmap. Serialize changes to
protection and concurrent access while replacing a mapping, since the
final mprotect can still be a separate operation. Tests cover a bad file
descriptor, partial replacement, unaligned lock ranges and MADV_DONTNEED.
The existing lock implementation populates pages and guards against discard.
There is no swap or mlockall implementation.

## 15.6 Clocks, timers and scheduling

clock_gettime supports realtime, monotonic, process CPU and current thread CPU
clocks. PC CPU accounting uses 10 ms ticks. The SDK supports up to 32 timers
per process on the realtime and monotonic clocks. A worker sleeps on a futex
until the earliest deadline or a schedule change. SIGEV_NONE, SIGEV_SIGNAL
and default-attribute SIGEV_THREAD are available. Blocked timer signals accumulate
on the creator's pending mask. Further expirations coalesce and increment
the overrun count. An unblocked timer signal can interrupt nanosleep and
return the remaining interval. Outside sleep, unblocked timer handlers
can run on the worker. Process-wide signal selection and separate pending
records for timers sharing a signal are still limited.

The scheduler accepts SCHED_OTHER at priority zero. Root outside a sandbox
can select SCHED_FIFO or SCHED_RR at priorities 1 through 99 on the calling
thread. Higher priorities lead each run queue. A preempted FIFO thread
retains precedence among equals. Round-robin peers rotate on a slice.
There is no cross-process policy control or hard realtime guarantee.

## 15.7 Terminal applications

LinuxRun sends the first byte with the terminal descriptor and queues the
rest as stream data. The packaged workbench test attaches to an existing
Screen session twice, runs commands and detaches with Ctrl-A D. Use
`screen -ln -r NAME` to skip utmp updates. For named -r and -ln -r attaches,
the launcher translates SIGHUP to success when the caller owns a matching
detached marker and the server PID is alive. Other signal exits propagate.
This is a launcher compatibility rule. A separate hangup with the same
marker state can also satisfy it.

## 15.8 Verification

Build current release media first. Run from the repository root.

```sh
for arch in aarch64 x86_64; do
    sdk/install "$arch"
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/workbench.py "$arch" --image
done
cargo xtask test --timeout 900
python3 xtask/tests/open_posix.py both --full --run
```

Use --no-net with xtask test when host loopback listeners are unavailable.
This skips network-dependent checks. For upstream tests, use --interface NAME
repeatedly for an isolated subset. With the same binaries and selection,
--reuse --run --resume continues an interrupted run. Results are replaced
atomically after each case. The guest uses /data as TMPDIR. Inspect the
outcome counts including unsupported, unresolved and timeout cases.
Building a probe alone does not demonstrate runtime conformance.

The full runner uses the pinned upstream discovery script in addition to
the original direct C interface selection. Use --extra to run only the
additional cases. See [the recorded results](posix-results.md) for details.
