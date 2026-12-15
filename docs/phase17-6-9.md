# Phase 17.6–17.9 graphics results

The most visible change is in scaled content. The compositor now keeps its
resampling buffers across frames. Nearest-neighbor enlargement samples repeated
rows once, and bilinear scaling can write opaque rows without blending them
against the destination. The [SDK drawing API](../libs/sdk/README.md#drawing-a-batch)
offers the same path to native apps.

## Release benchmarks

Median CPU time in microseconds on the same ARM64 Mac, three sequential runs
per build. Lower is better. The baseline includes 17.1–17.5 and the new opening
benchmark. [Raw samples](phase17-6-9-benchmarks.json) include the other workloads.

| Workload | Before (µs) | After (µs) | Time change |
|---|---:|---:|---:|
| blit_scaled bilinear 1920x1080 -> 1280x720 | 1709.1 | 1540.5 | -9.9% |
| blit_scaled bilinear 960x540 -> 1920x1080 | 2005.6 | 1435.8 | -28.4% |
| blit_scaled nearest 960x540 -> 1920x1080 | 2376.4 | 525.3 | -77.9% |
| 1280x800 open 800x540 (8 ticks) | 7619 | 5788 | -24.0% |
| 1920x1080 Engine::new (wallpaper + cursors) | 1427 | 1426 | -0.1% |
| 1920x1080 full composite (5 windows, panel) | 411 | 413 | +0.5% |
| 1920x1080 small commit 200x20 (copy + composite) | 1.5 | 1.5 | +0.0% |
| 1920x1080 window drag frame (685936 px damaged) | 146 | 147 | +0.7% |
| 1920x1080 open 800x540 (8 ticks) | 7650 | 5850 | -23.5% |
| 1920x1080 idle tick + deadline + frame_due | 0.009 | 0.009 | +0.0% |

Run `cargo run --release -p yarixos-wm --example bench` and
`cargo run --release -p yarixos-gfx --example bench` separately. Each opening
sample takes the median of nine openings. It sums render time over the first
eight 16 ms ticks, excluding setup and client painting. The opening now reaches
native size before the fade finishes, so the result includes both the curve
change and the scaling improvements. Full redraw and drag times moved by less
than 1% in these runs. These timings exclude device transfers and display latency.

## Presentation and motion

VirtIO-GPU 2D keeps individual dirty transfers and shares a final flush when
the bounding area is at most 112.5% of the summed dirty area. Eight adjacent
rectangles therefore require nine commands instead of sixteen. Two distant
rectangles still require four. These are command counts derived from the
submission path. The guest test checks both decisions and waits for completion
of the dense batch. The available QEMU device supports 2D presentation.
Rasterization still runs on the CPU. No VirGL or 3D speedup was measured.

Native toolkit scroll containers respond immediately and ease toward the
accumulated wheel target over 96 ms. Reversals start from the visible position.
Reduce Motion and classic 3.x widgets retain direct scrolling. Apps that
implement their own scrolling keep their own behavior.
