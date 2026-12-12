# small3dlib on YarixOS

Launch **Vibe Racer** or run `viberacer`. Drive through the turquoise
gates to build a streak. Missing a gate resets the counter.

| Input | Action |
| --- | --- |
| A / D or left / right | Steer |
| W or up | Boost |
| Space | Pause or resume |
| R | Reset |
| F11 | Toggle fullscreen |
| Esc | Exit |

![Vibe Racer running on the ARM64 desktop in QEMU](racer.png)

## Using the port

Vibe Racer renders at 960×600. The [C adapter](../../sdk/c/include/yarix/retro3d.h) owns one window and
one renderer per process. It defaults to a 320×200 ARGB surface, a full depth buffer
and near-plane clipping. Override both S3L_RESOLUTION_X and S3L_RESOLUTION_Y
before inclusion to change the internal resolution. The adapter scales with
nearest-neighbour sampling and letterboxes the result. It waits for frame
completion and a 33 ms deadline, and sleeps when unfocused.

1. Include the header in one C translation unit. Define S3L_PIXEL_FUNCTION
   first. The callback writes opaque pixels into retro_pixels[y][x].
2. Initialize indexed meshes with S3L_model3DInit and S3L_sceneInit. Keep
   the vertex and index arrays alive. Positions use 512 units per world
   unit and a full turn spans 512 angle units. The camera faces positive Z.
3. Call retro_run with a short UTF-8 title (up to 64 bytes), frame callback
   and optional input callback. The frame callback receives elapsed milliseconds
   capped at 100. Clear the background, advance the scene, call S3L_drawScene
   and draw any HUD. The adapter already calls S3L_newFrame.
4. Handle [YarixEvent](../../sdk/c/include/yarix/window.h) in the input
   callback. Clear held keys on focus loss. Set retro_paused to sleep between
   inputs. Esc and F11 are built in. Keep disk reads out of the frame callback.

[racer.c](racer.c) demonstrates shared mesh storage, a moving camera,
per-face materials, keyboard controls and gate collision scoring. The port
provides software rendering and platform integration. Bring your own game
logic, level loader and assets. Games that require OpenGL need a rendering
adapter or a software rendering path.

## Build and test

From the repository root, compile a standalone guest ELF with
`YARIX_C_FEATURES=window sdk/c/cc ports/small3dlib/racer.c -o /tmp/viberacer`.
The shared tool list in xtask/src/userland.rs builds and installs the demo
for both native images. To verify the packed binaries, run

```sh
cargo xtask build --release
python3 xtask/tests/viberacer.py aarch64
./build-x86.sh --native --both
python3 xtask/tests/viberacer.py x86_64
```

## Upstream

Miloslav Ciz, [small3dlib 0.905d](https://github.com/viteo/small3dlib/blob/master/small3dlib.h),
CC0 1.0. The unmodified header lives in sdk/c/include/yarix/small3dlib.h.
Its Git blob ID is `f2cabd8be938adc43872c48f0567a4efea2b357b`.
The adapter and example are separate so the upstream file can be replaced.
