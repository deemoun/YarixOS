# Phase 17.1–17.5 graphics measurements

The largest gains were in translucent fills, shadows and cached text. On the ARM64 Mac,
the five-window desktop took 417 µs to composite at 1920×1080, down from
476 µs. The same desktop took 148 µs to render one drag step, down from
176 µs. These are CPU render times. Display refresh, input dispatch and
VirtIO transfer happen outside this host benchmark.

## Host results

Medians of three release runs per revision, in microseconds. Lower is
better. The original binaries were built from `e646b31` and preserved before
editing. The same machine ran all host benchmarks sequentially. After tuning the
ARM solid fill loop, the final release binaries were timed again against
the same three original samples. See [all samples](phase17-benchmarks.json).

| Workload | Before (µs) | After (µs) | Change in time |
|---|---:|---:|---:|
| Cached 14 px text, 74 characters | 8.0 | 4.7 | −41.3% |
| Window opacity 200/255, 1200×800 | 515.7 | 345.0 | −33.1% |
| Translucent fill, 1920×1080 | 542.2 | 241.9 | −55.4% |
| Cached shadow, 1200×800 | 314.8 | 177.5 | −43.6% |
| Drag, 1280×800 | 157 | 134 | −14.6% |
| Drag, 1920×1080 | 176 | 148 | −15.9% |
| Five windows and panel, 1280×800 | 374 | 322 | −13.9% |
| Five windows and panel, 1920×1080 | 476 | 417 | −12.4% |
| Source-over at 50% alpha, 1920×1080 | 466.9 | 466.2 | −0.1% |
| Vertical gradient, 1920×1080 | 159.1 | 155.2 | −2.5% |

Vertical gradient times varied from 138–176 µs before and 145–212 µs
after. The ranges overlap substantially. Three samples cannot establish
whether the difference is repeatable. The vertical gradient and opaque fill
paths are especially sensitive to memory throughput.

## ARM64 guest results

QEMU TCG, Cortex-A72, 512 MiB, debug image, desktop active. Each build ran
`gfxbench` three times in a fresh guest with a disposable disk. The median
score (one billion divided by the sum of each run’s pass times in ns, rounded down) rose from **98 to 99 scenes/s**. The workload spends most of its time
on antialiased lines and excludes text, window composition and presentation.
Small shifts here could be run-to-run noise.

| 320×240 offscreen pass | Before (µs) | After (µs) |
|---|---:|---:|
| Opaque fills | 301.264 | 296.356 |
| Alpha blends | 642.298 | 633.810 |
| Antialiased lines | 9,232.000 | 9,073.606 |

## Implementation

1. Boot with `cargo xtask run --append fps` for a small overlay showing the
   latest two-second sample of completed presents per second and p95 render
   time. Use `--append perf` for serial statistics alone. The log includes
   renders over 16.67 ms and frames staged behind a pending present. The
   meter updates on real damage so idle desktops can show a previous sample.
   The existing key-to-photon field estimates time from key input to the
   completion of a frame containing a subsequent client commit. Another
   client can commit first. This does not measure physical panel latency.
2. Release solid alpha fills and global-opacity blits use NEON or SSE2 with an AVX2
   variant when the target explicitly enables it. The baseline x86 OS build
   retains its existing CPU requirements. ARM debug builds keep packed
   integer math for solid fills. The explicit widening NEON path took
   1,113 µs per alpha pass under TCG despite being faster on native ARM.
   The x86 span tests ran as x86-64
   macOS binaries under translation using stable Rust 1.100.0. No x86 speed
   claim is inferred from the ARM results.
3. An opaque window covering a damage rectangle skips its own hidden shadow.
   Fully covered client interiors can copy directly from the client surface.
4. Scaled window snapshots are reused while their contents and dimensions
   remain valid. The glyph cache stores a 256-entry premultiplied ink table
   for longer runs and invalidates it on color, contrast or rendering changes.
5. The compositor renders directly when the display is ready. If a frame
   comes due during a present, it can render one pending frame independently.
   After PRESENT_DONE it copies only damaged rows into the mapped framebuffer.
   The extra buffer is allocated on demand (about 7.9 MiB at tightly packed
   1080p). Allocation failure falls back to waiting for the display. While
   both buffers are occupied, the engine suppresses the overdue frame timer
   and retains clock and keyboard deadlines.

## Reproduce

Run each example separately because Cargo uses the same example filename.

```sh
cargo run --release -p yarixos-wm --example bench
cargo run --release -p yarixos-gfx --example bench
cargo xtask build
python3 xtask/tests/graphics17.py
cargo test -p yarixos-gfx
cargo test -p yarixos-wm --test damage --test idle --test scale
```

The guest check also boots with the overlay and checks its pixels and
diagnostic output. Host tests compare staged damage against a full repaint
and exercise the blocked-frame deadline. Sustained 60 FPS, end-to-end input
latency under load and real PC graphics performance remain unverified.
