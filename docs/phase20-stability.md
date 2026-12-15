# Phase 20.1–20.5 · Desktop stability

## 20.1 · CPU rendering

The textured cube submitted all six faces, including faces the camera could
never see. The demo now rejects hidden faces before clipping and rasterization.
The test still draws the same rotating cube at the same resolution. It submits
less geometry, so this measures the demo's frame rate, not raw triangle throughput.
The change does not establish the cause of the earlier Phase 19 slowdown.

ARM64 QEMU TCG, Cortex-A72, ordinary VirtIO 2D, 512 MiB, debug image.
Three one-second runs per mode, one guest per build. Both guests used the
same boot arguments. The device did not expose VirGL.

| game3d | Before, FPS | After, FPS | Median change |
| --- | --- | --- | --- |
| Native | 32, 31, 31 | 43, 40, 40 | 31 → 40 (+29%) |
| Half-size render, bilinear upscale | 38, 38, 37 | 47, 47, 47 | 38 → 47 (+24%) |

Save kernel.bin and system.img from the baseline debug build together in a
separate directory, then run the following on the updated tree.

```sh
cargo xtask build
python3 xtask/tests/game3d_cpu.py /absolute/path/to/baseline debug
```

## 20.2 · Memory

Compare `yarix_sdk::allocation_stats()` before and after a repeatable operation
once all worker threads have settled. Live bytes count requested sizes. Live
blocks count outstanding allocations. Peak bytes and total allocations measure
high-water usage and churn. The fields are individually atomic. Sampling during
concurrent allocations can give an inconsistent snapshot.

The compositor samples connected processes roughly every ten seconds. Four
successive increases of at least 1 MiB each in private resident memory produce
a possible-leak warning with PID, bytes and handle count. Cache growth can
trigger this warning. Slow leaks can escape it. No process is killed for growth.

## 20.3 · Crash recovery

The desktop tracks connected GUI clients and pending launcher processes.
Exit codes -11 and 101 trigger fault and panic reports. A disconnected client
is tracked briefly to cover the interval between channel closure and process
termination. Reports use 16 slots by PID modulo 16 under
`/data/log/crash-0.txt` through `crash-15.txt`. A slot is replaced atomically.
These are process summaries, without a stack trace, arguments or document data.

The desktop shows one recovery prompt at a time. Additional crashes are logged.
Reopen is available for a known launcher command and starts a fresh instance
using the launcher's current grants. The dialog receives no process-control
handle. Shell-launched programs can be dismissed and restarted from the shell.

## 20.4 · Unresponsive windows

A key, button press or close request arms the check. The desktop examines
the peer queue on its existing two-second refresh. Five seconds without a
dequeue while input remains pending triggers a warning, typically within
five to seven seconds. Idle clients receive no probes. An app that continues
reading messages while its renderer hangs can escape detection.

Wait leaves the application alone. Another input can trigger a new warning.
Force close checks the client identity, PID and unread queue token again.
If the app has since consumed input the stale confirmation is ignored.

```sh
python3 xtask/tests/stability20.py
python3 xtask/tests/stability_reopen.py
```

The first test starts Counter in intentional panic and stall modes in a disposable
guest, reads back the report, chooses Wait, then Force close, and checks the
shell. The second test adds a diagnostic shortcut to a temporary copy of the
system image, launches Counter from the desktop, selects Reopen and verifies
that the same command runs again under a new PID. Neither restores unsaved edits.

## 20.5 · Interrupted saves

```sh
cargo test --release -p yarix-fs --test crash -- --include-ignored --nocapture
```

The random boundary and soak tests checked 69,396 and 105,702 simulated
crash images. The document replacement test alternates sizes across 16 saves,
cuts at every recorded operation under two write-loss models, checks the old
or new contents and filesystem integrity, then retries and remounts. All 384
retry checks passed. These results cover simulated devices that honor flushes. Physical power cuts remain untested.

## 20.6 · Desktop memory pressure

The compositor samples available physical frames at its existing desktop
refresh (normally two seconds) and before accepting each client. The warning threshold is 1/16 of usable
memory, clamped to 16–96 MiB. Critical pressure starts at 2%, clamped to
10–32 MiB. The desktop releases a 1 MiB reserve and requests a warning when pressure starts if at least 7 MiB is free. Critical pressure
pauses desktop launches and refuses new GUI connections except the warning helper.
Closing applications frees memory. The queue resumes once free memory clears
the critical threshold by 2 MiB. The normal state requires 4 MiB above
the warning threshold. No application is automatically killed.

This controls GUI admission. It cannot guarantee that a sudden allocation
succeeds or constrain memory use by existing programs and shell commands.
A warning itself needs enough memory to start a small helper.

## 20.7 · ARM64 panic diagnosis

The ARM64 kernel uses frame pointers. On panic it prints registers and up
to 24 return addresses from the mapped part of the active kernel stack.
Early bootstrap stacks get registers only. The normal QEMU launcher mirrors
serial output and saves panic blocks of at most 16 KiB on the host under
`target/panics/arm64-*.log`. Preserve the matching kernel ELF for symbolization.
The reports survive a guest restart. Cleaning the host build tree removes them.
The web launcher and physical boards need separate serial capture.

The following debug-only test deliberately stops before disk initialization.

```sh
cargo xtask run --headless --tcg --no-disk --no-net --append panic-test --timeout 12
```

## 20.8 · Desktop session

After changes settle, the desktop directory worker atomically saves a per-UID
application bitmask in `/data/AppSettings/session-UID.txt`. On startup it
reopens one instance per saved type still in the launcher. The list is Editor,
Files, Counter, Widgets, About, Settings and Calendar. No commands from the
file are executed. Restored launches receive no extra capability handles.
The mask does not store arguments, window positions or shell sessions.
Use the boot argument `no-restore` to skip loading the previous session.

## 20.9 · Editor checkpoints

Editor writes a recovery copy of changed text every five seconds, up to
4 MiB, in `/data/AppSettings/drafts-UID/`. The copy is plain text and
does not change the original document. A successful save or deliberate
discard schedules removal. Session restoration uses `editor --recover`.
Run that command manually to recover another available draft. The editor
skips drafts belonging to live processes and opens recovered text untitled.
Use Save As to choose its destination. The latest few seconds can be lost.
Other applications must implement their own document recovery.

## 20.10 · Endurance and regression tests

Build the debug guest and the yarix-fs host tool before running the scripts.
All guest tests use disposable volumes.

```sh
cargo xtask build
cargo build -p yarix-fs --example yarix-fs
python3 xtask/tests/pressure20.py
python3 xtask/tests/recovery20.py
python3 xtask/tests/endurance20.py --cycles 100 --output /tmp/yarix-baseline.json
python3 xtask/tests/endurance20.py --cycles 100 --baseline /tmp/yarix-baseline.json
```

The endurance test warms up three times, opens and closes Counter using
real desktop input and checks guest memory and process counts. It fails on
more than 2 MiB free-memory loss, more than 1 MiB kernel heap growth, extra
processes, more than one extra thread or a median launch regression over
20%. Compare runs under equivalent host load. To run a longer check use
`--hours 24 --cycles 10000`. Both are minimums.

The 100-cycle ARM64 TCG check took 52.27 seconds after warmup. Launch to
focused window measured 192.8 ms median and 196.33 ms p95. App memory stayed
at 8,464 KiB, free memory fell 16 KiB and kernel heap usage grew 40 KiB.
Both endpoint samples counted six processes and nine threads. This short
run does not establish 24-hour stability.

### Recovery checks

On a 355 MiB ARM guest, repeated Editor launches initially exhausted the
desktop's memory. After adding the admission check, the warning appeared at
15,756 KiB free and critical pressure at 8,636 KiB. Two additional attempts
were refused. Closing windows cleared pressure at 26,264 KiB and Counter
opened again. These are observed samples, not fixed thresholds.

The power-cut test typed text into a launcher-started Editor, waited for
the checkpoint, killed QEMU, and booted from a copy of that guest's disk.
The desktop reopened Editor with a modified untitled document. The test
also checked that the draft still contained the typed string after cancelling
a close request. The separate panic test captured five return addresses.
