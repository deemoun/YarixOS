# Phase 18.2–18.5 performance

The available QEMU build lacks both the VirGL device and EGL headless output.
All timings here use CPU rendering. The simulated transport checks protocol
behavior and contributes no performance numbers.

## Game in ARM64 QEMU

Median of three one-second reports in the 880×660 demo window. The guest
uses the debug image, Cortex-A72 TCG and the same plain VirtIO 2D display.
The baseline is the previous game renderer, after the driver and compositor
hooks were installed but with device operations unavailable.

| Game mode | Runs (FPS) | Median |
|---|---|---:|
| Previous native resolution | 27, 26, 27 | 27 |
| Updated native resolution | 32, 31, 31 | 31 |
| Updated half width and height, bilinear enlargement | 42, 43, 43 | 43 |

Native performance improved by 14.8% in this sample. The optional mode
shades one quarter as many pixels and sacrifices detail. These short runs
represent one demo, with no guarantee for other games or physical hardware.

## Host CPU timings

Medians in microseconds on the same ARM64 Mac. Negative time change is faster.
Three release runs per version. The desktop and scale benchmarks alternated
the saved binaries to reduce drift. The scene workloads ran three times
before editing and three times after. Each scene run takes the median of
nine batches of 60 operations. Solid and textured tests include clearing
the 800×600 depth and color buffers and drawing one constant-depth triangle.
Scroll moves 784 rows of a 1280×800 buffer up 16 pixels.

| Workload | Before (µs) | After (µs) | Time change |
|---|---:|---:|---:|
| blit_scaled bilinear 1920x1080 -> 1280x720 | 1544 | 1535.9 | -0.5% |
| blit_scaled bilinear 960x540 -> 1920x1080 | 1442.7 | 1438.3 | -0.3% |
| blit_scaled nearest 960x540 -> 1920x1080 | 524 | 523.8 | -0.0% |
| 1920x1080 Engine::new (wallpaper + cursors) | 1405 | 1422 | +1.2% |
| 1920x1080 full composite (5 windows, panel) | 419 | 423 | +1.0% |
| 1920x1080 small commit 200x20 (copy + composite) | 1.5 | 1.6 | +6.7% |
| 1920x1080 window drag frame (685936 px damaged) | 149 | 148 | -0.7% |
| 1920x1080 open 800x540 (8 ticks) | 5990 | 5976 | -0.2% |
| 1920x1080 idle tick + deadline + frame_due | 0.009 | 0.009 | +0.0% |
| solid | 212.597 | 107.766 | -49.3% |
| textured | 360.389 | 276.777 | -23.2% |
| scroll | 82.913 | 61.252 | -26.1% |

The desktop measurements are close. The small commit increased by one
reporting increment (0.1 µs). There is no demonstrated desktop speedup.
See [all runs](phase18-benchmarks.json).

## Reproduce

Run these separately on each revision with the same benchmark sources.

```sh
cargo run --release -p yarixos-gfx --example scene18
cargo run --release -p yarixos-gfx --example bench
cargo run --release -p yarixos-wm --example bench
cargo xtask build
cargo build -p yarix-fs --example yarix-fs
python3 xtask/tests/graphics18.py
```

The guest script also checks the display overlay. For strict VirGL
verification on an EGL-capable host, add `--gl`. For a plain game
measurement without the overlay, run `game3d --bench` and
`game3d --bench --upscale` in the guest.
