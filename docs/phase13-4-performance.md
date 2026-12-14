# Phase 13.3 and 13.4 on ARM64 and x86_64

## What changed

Native PTY endpoints share window size, mode flags, controlling session and
foreground process group. The control record has four 64-bit atomic fields.
The C API adds forkpty, login_tty, getsid, setsid, tcgetsid, tcgetpgrp and
tcsetpgrp. Use ICANON for lines, ISIG for interrupt and stop, and ECHO to
echo input as the slave reads it. The default remains raw.

Interactive sh starts external pipelines in a process group. Press Ctrl-Z
to stop a foreground job, run jobs to find its PID, then use bg or fg with
that PID. With no argument they select the most recently added job. The
desktop and serial shell use a control channel. The x86_64 console now runs
the same relay as ARM64, which adds one shell process to that configuration.

Native MAP_SHARED mappings keep their backing across fork. Independently
spawned processes opening the same file read-write can see edits to the
same mapped range before msync. The cache stores weak references keyed by
filesystem, inode, offset and length, capped at 256 live ranges. Private
anonymous mappings can use the zero page on both architectures. The
x86_64 sandbox retains its charged allocation path.

## Measurements

The before and after runs use the same 768 MiB QEMU guest configuration
per architecture. Each batch times 21 posix_spawn calls from just before
launch to the first timestamp in child main. The summary takes the median
of three batch medians. MemFree comes from guest /proc/meminfo after 63
launches and includes the entire guest. The fork probe holds a child alive
before and after writing one byte per page in a 1 MiB buffer. Times on
x86_64 advance in 10 ms ticks, so a one-tick difference is inconclusive.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| Spawn to main (ms) | 4.796 | 4.826 | 20 | 20 |
| Guest free before first batch (KiB) | 544,760 | 544,740 | 89,880 | 89,300 |
| Guest free after third batch (KiB) | 544,648 | 544,612 | 89,500 | 88,940 |
| Fork to child return (ms) | 0.418 | 0.418 | <10 | <10 |
| Clean fork cost (KiB) | 40 | 40 | 76 | 80 |
| Additional dirty cost (KiB) | 1,024 | 1,024 | 1,028 | 1,028 |

ARM64 startup increased 30 µs (0.63%). Free memory after the third batch
fell by 36 KiB on ARM64 and 560 KiB on x86_64. The x86_64 change includes
the console relay. The benchmark cannot isolate its individual cost.

| Guest | Spawn batch medians (µs) | Fork samples (µs) |
|---|---|---|
| ARM64 before | 4906, 4796, 4784 | 1254, 418, 212 |
| ARM64 after | 5128, 4826, 4796 | 1270, 236, 418 |
| x86_64 before | 20000, 20000, 20000 | 0, 0, 0 |
| x86_64 after | 20000, 20000, 10000 | 0, 0, 0 |

The new 4 MiB anonymous mapping probe measured 0 KiB on ARM64 and 12 KiB
on x86_64 before touching pages. Writing one byte per page consumed an
additional 4096 and 4116 KiB, respectively. Guest-wide samples include
allocator and scheduling noise. Zero fork samples mean below timer resolution.

The full ARM64 run passed 152 kernel and 301 userspace checks. After the
final shell changes both release images passed the native POSIX suite
(including Ctrl-Z on a pipeline), SDK compatibility and offline Git,
Directory Navigator and Midnight Commander workflows.

## Scope and limitations

- No general disk fault handler. File mappings read their contents at map
  time. The SDK retains a byte baseline for writeback. Use msync(MS_SYNC)
  to check persistence and coordinate with ordinary file I/O.
- Independent read-only opens and different file ranges do not get the
  same immediate visibility guarantee. Partial unmaps of shared file views
  and incompatible local overlaps remain unsupported.
- The PTY line editor runs in the native SDK. Pending edited input is local
  to the reader. There is no automatic SIGWINCH, SIGTTIN or SIGTTOU.
  Shell builtins executed in the shell itself cannot be suspended as jobs.
  Background commands launched with detached input keep that input on fg.
- These are native ABI changes. LinuxRun has its own syscall implementations.

## Reproduction

Build release images and install the matching SDK first. Run these commands
from the repository root with each architecture in turn.

```sh
for arch in aarch64 x86_64; do
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/sdk_compat.py "$arch"
    python3 xtask/tests/workbench.py "$arch" --image
    python3 xtask/tests/process_bench.py "$arch" --fork
done
cargo xtask test --timeout 900
```
