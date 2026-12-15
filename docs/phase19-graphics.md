# Phase 19 — VirGL on an Apple Silicon Mac

YarixOS submitted vertex data and fixed shaders to UTM's VirGL device.
The driver verified the red center and black corner of a rendered triangle
by reading the pixels back. The host reported **Apple Software Renderer**.
This verifies offscreen VirGL execution. Physical Apple GPU execution and
visible accelerated scanout remain unverified.

## Reproduce the Mac test

The test uses the QEMU 10.0.12 and OpenGL frameworks installed with UTM
under `/Applications/UTM.app`. It builds a temporary C entry point using
Clang and links against the installed frameworks. It does not modify UTM,
open network listeners or mount a persistent disk. The normal Homebrew
QEMU 11.1.4 on this host lacks the GL device.

```sh
cargo xtask build
python3 xtask/tests/virgl_macos.py
```

The test uses QEMU virt, ARM64 Cortex-A72 under TCG, 512 MiB RAM, an
880×660 guest window and a debug system image. Use `--runs 10` for a longer
sample. The launcher uses the UTM framework entry points, which can change
between UTM releases. A renderer string containing "Software Renderer" means
these measurements include software execution on the host.

## Measurements

Three one-second game reports per case. The first two pairs use the same
final executable, with the cache switched off and on. This isolates resource
reuse for the new triangle workload, which had no earlier VirGL implementation.

| Guest workload | Three runs (FPS) | Median FPS |
|---|---|---:|
| Device upscale, recreate every frame | 20, 20, 20 | 20 |
| Device upscale, retain textures | 21, 20, 20 | 20 |
| VirGL triangles, recreate every frame | 52, 53, 50 | 52 |
| VirGL triangles, retain textures | 54, 55, 55 | 55 |
| VirGL triangles, retained, async | 54, 55, 53 | 54 |
| CPU triangles, same solid cube | 49, 52, 51 | 51 |

The measured triangle improvement with reuse was 5.8%. The async result
was one FPS lower than synchronous rendering. These short runs do not
establish a sustained difference. The earlier textured game also measured
20, 20, 20 FPS with device upscaling before this phase. The solid cube
and textured demo are different workloads. The scaling path still pays
for a full upload and readback each frame.

## Device and API limits

- `virgl=triangles` selects the triangle pass. `virgl=blits` selects scaling
  and blending. Neither is enabled by default. `virgl-nocache` releases
  resources after each call for comparison. `virgl=probe` only checks copying.
- Avoid combined `virgl=on` on this Mac. Two mixed runs crashed in the
  host software OpenGL framebuffer blit path. The Mac script separates
  these modes. UTM also reported IOSurface creation failures. The tests
  use serial output and offscreen pixel checks. The host rejected the
  alpha blending probe, so that operation stays on the CPU.
- One kernel cache retains a pair of private resources, their DMA buffers
  and context across consecutive requests of the same dimensions and kind
  from one process. Replacement, process exit and device errors trigger
  cleanup. Memory is bounded to two 4 MiB guest buffers plus host storage.
  Different clients can evict each other. Input pixels are still uploaded.
- The [SDK](../libs/sdk/README.md) exposes `Accelerator::triangles` and
  `RenderQueue`. Up to 85 triangles per call use clip-space coordinates and
  premultiplied vertex colors. The pass clears to black and draws in order.
  Games still need the CPU renderer for depth-buffered, textured triangles.
  The queue runs one job on a worker with blocking notification. It overlaps
  the next draw with presentation. Each device syscall still waits for completion.
- In the guest, use `game3d --bench --triangles`, optionally adding
  `--async` or `--cpu`. Without `--bench` the demo keeps running.
  Check the reported backend before interpreting benchmark results.

## Checks

```sh
cargo test -p xtask --test virgl --test render_queue
cargo test -p yarixos-gfx --lib --test accelerator
cargo xtask test --no-net
```

## Ordinary Homebrew QEMU fallback

Separate ARM64 2D guest, same debug profile, using the existing textured
demo and the same guest harness before and after the changes. The GPU
feature was unavailable. These are chronological samples, without an
interleaved rebuild of the original image to control for host load.

| Mode | Before | After | After repeat |
|---|---|---|---|
| Native resolution | 39, 37, 38 | 32, 31, 32 | 32, 31, 30 |
| Half-resolution upscale | 44, 46, 44 | 39, 38, 38 | 36, 36, 37 |

The decline persisted on repeat. Its cause is unresolved. The new solid
triangle async path fell back to CPU correctly (51, 53, 53 FPS).
These figures should be compared within each row only.
