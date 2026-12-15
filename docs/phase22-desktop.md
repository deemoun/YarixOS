# Desktop recovery and responsiveness

## What to test

Build the ARM64 debug image first. Run each command separately. The QEMU
scripts use disposable data disks. No personal desktop volume is needed.

```sh
cargo xtask build
python3 xtask/tests/stability_reopen.py
python3 xtask/tests/recovery20.py
python3 xtask/tests/stability20.py
python3 xtask/tests/desktop_bench.py
```

- **Notifications and tasks** — The reopen test also opens Notification Center
  with Super+N and the Processes tab with Ctrl+Shift+Esc. The notification
  list filters the existing event stream. Dismissal lasts for that view only.
- **Session restore** — The recovery test moves to workspace 2, starts Editor,
  types a draft, waits for the checkpoint and cuts power. It boots a second
  guest from that disk and checks the workspace, window title and draft.
- **Crash recovery** — The reopen test uses a temporary launcher entry that
  deliberately crashes Counter. It checks two new PIDs and the restart limit.
  The stability test checks a saved crash report, Wait, a second stall,
  Force close and a responsive shell.
- **Responsiveness** — Launcher discovery runs on the desktop worker. The
  compositor serves up to 32 messages per client and 64 total per dispatch.
  The next pass resumes after the last served client. Input runs first and
  outgoing messages can still drain when the read budget runs out.

## Reading the benchmark

The benchmark boots separate 512 MiB Cortex-A72 QEMU guests with VirtIO 2D.
Each opens four Counter windows and Editor, then sends 50 keypresses spaced
120 ms apart. The second guest also runs a CPU-bound shell child. The harness
checks the job list at the end and discards the guest on exit.

Each JSON record reports complete compositor measurement intervals. The key
average is weighted by the number of samples in each interval. The maximum
is the slowest recorded key-to-present interval, measured inside the guest.
It excludes physical display latency. The worst render p95 is the highest
interval p95. The over-budget count includes renders exceeding 16.67 ms.
A key can fall outside the completed intervals. Frame counts reflect the
typing workload, so they do not measure maximum game FPS.

Run without competing VMs. Compare several repetitions on the same host
before drawing conclusions. Guest timer behavior changes under CPU load.

## Checkpoint format

The per-user session file stores a decimal mask after the session2 tag.
Bits 0–6 identify the fixed app list, bits 8–21 store two bits per app for
the workspace, and bits 24–25 store the active workspace. Other bits must
be zero. A session1 mask is read with all windows on workspace 1. The
checkpoint stores no executable paths or arguments. Draft files are separate.
