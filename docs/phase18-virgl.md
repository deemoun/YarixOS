# Phase 18.1 — Offscreen VirGL copy probe

For the current persistent texture cache, triangle path and Mac test, see
[Phase 19](phase19-graphics.md). The sections below describe the original Phase 18 implementation.

Use the kernel argument `virgl=probe` to request the VirtIO GPU VirGL feature
at boot. Default boots leave the feature disabled. The experiment runs once
after display setup, before the driver registers the display. Desktop drawing
continues on the CPU in all cases.

On an advertising device, the driver creates an isolated context and two
32×16 BGRA textures. It uploads a pattern to the first texture, submits a
fenced region copy to the second, downloads it and checks every pixel.
The probe releases its context and resources. A failed resource release
leaves the corresponding DMA page pinned. No app can submit command streams.
The probe uses the existing synchronous queue waits, so a device that stops
responding can stall this opt-in boot.

## Testing

Run from the repository root with the ARM64 build prerequisites installed.

```sh
cargo xtask build
cargo build -p yarix-fs --example yarix-fs
cargo test -p xtask --test virgl
python3 xtask/tests/graphics18.py
python3 xtask/tests/graphics18.py --gl
```

The Rust test simulates the transport, including command rejection and a
one-bit readback error. The first guest run requires the ordinary 2D device
to report fallback. The second requires QEMU with virtio-gpu-gl-pci,
egl-headless and a working host EGL renderer. Both guest runs check the
desktop FPS overlay and run the CPU graphics benchmark on a disposable disk.

A successful GL run must print `virgl: texture copy verified`. Even that
result cannot distinguish a host software GL implementation from hardware.
The development Mac passed the simulated test but lacks the GL device and
EGL display backend. Real VirGL execution is pending.

Protocol references: [VirtIO GPU structures](https://github.com/torvalds/linux/blob/master/include/uapi/linux/virtio_gpu.h)
and [VirGL command layout](https://android.googlesource.com/platform/external/virglrenderer/+/4db8d640b7c6df2729416bfaf0ee974f0dd837f2/src/virgl_protocol.h).

## Phase 18.2–18.5 — Experimental device operations

Use `virgl=on` to request execution. The driver checks the copy operation
first, then checks nearest enlargement (bit 1), bilinear enlargement (bit 2)
and source-alpha blending (bit 3) against known pixels. Only passing bits
are advertised. A job error disables further device submissions until reboot.
A plain boot uses CPU drawing. The earlier `virgl=probe` option still
performs just the copy probe.

- **18.2** supports scaling and compositing animated window snapshots.
  The compositor still owns occlusion, shadows, stationary layers and scanout.
- **18.3** provides scaling, alpha blending over opaque pixels and overlapping
  scroll copies. Terminal tries device copies for fully visible scrolls.
  Full-width fallback scrolls use one overlapping memory move.
- **18.4** exposes [device operations](../libs/sdk/README.md#optional-device-operations)
  on ordinary application surfaces. Syscall 108 takes packed BGRA buffers.
  Each axis is limited to 2048 pixels and each buffer to 1,048,576 pixels.
  The kernel serializes jobs, builds the command packets and discards both
  textures after readback. This first implementation lacks persistent device
  allocations, asynchronous app queues and direct sampling of window VMOs.
- **18.5** accelerates CPU triangle coverage by skipping spans outside the
  projected triangle and avoiding perspective division for constant depth.
  `game3d --upscale` halves both render dimensions and uses device scaling
  where available. The default remains native size. Depth testing, texture
  sampling and triangle rasterization still run on the CPU.

The graphics18 guest script now boots with `virgl=on` and runs both game
modes. With `--gl` it requires mask 0xe and a successful device transfer
from the game. The default test exercises the 2D fallback. The simulated
device also covers both filters, blending, rejection and damaged readback.
The [measurements](phase18-performance.md) cover CPU execution only.
