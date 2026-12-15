# Desktop SDK

In a workspace app, add `yarix-sdk.workspace = true` to dependencies.
Use `yarix_sdk::prelude::*` for the window and UI, `yarix_sdk::dialogs` for
file and message dialogs, and `yarix_sdk::args()` for startup arguments.
The examples below use the app's cloned `Context<Msg>` named `cx`.

## Background work and launching

| API | Completion message payload |
| --- | --- |
| `cx.task(work, done)` | `yarix_sdk::Result<T>` for a fallible worker |
| `cx.launch_app(id, document, done)` | `yarix_sdk::Result<u64>` containing the launched PID |
| `cx.open_file(path, done)` | PID of the default handler |
| `media::Kind::Video.open(&cx, path, done)` | `media::Result` for launching Player |
| `media::Kind::Audio.open(&cx, path, done)` | `media::Result` for launching YarixAmp |
| `media::probe(&cx, path, done)` | `media::Result<media::Info>` with source properties and tags |
| `media::convert_mp3(&cx, source, dest, rate, done)` | `media::Result` after writing and syncing a new file |

Each call returns a scheduling result immediately. Handle failure there because
no message will arrive. On success the event loop delivers the callback's message
to App::update. Cancelling the SourceId suppresses delivery while the work
finishes. Use `None` for launch_app's document to launch without a file.
For pickers, pass `media::Kind::Video.picker()` or `media::Kind::Audio.picker()`
to Dialogs::file. Both use the same formats as the runtime.

## Audio inside your app

Keep a Playback handle as a field. Use a generation number if the user can
replace tracks while the previous worker is finishing.

```rust
use yarix_sdk::{Context, Result, media::{self, Playback, eq::Mix}};

#[derive(Clone)]
enum Msg {
    Finished(u64, media::Result),
}

fn start(cx: &Context<Msg>, path: &str, generation: u64) -> Result<Playback> {
    Playback::start(cx, path, 0, Mix::default(), move |result| {
        Msg::Finished(generation, result)
    })
}
```

The third argument is the starting second. Dropping the handle requests stop,
including when paused. Use set_paused and set_mix for live changes. Read
state() on a visible timer for the stereo peaks, elapsed frames and total
seconds. A duration of zero means unknown. Ignore Finished messages from
older generations. See user/yarixamp for a complete implementation.

Mix uses volume 0–100 and ten gains in dB, limited to ±12. Assign gains from
`media::eq::PRESETS`, or set individual bands in `FREQUENCIES` order. Bypass
retains the gains. Boosting loud recordings can saturate the output. Lower
the volume for headroom. MP3 conversion takes the source audio before mixing.
Use DEFAULT_MP3_RATE for 320 kbps or choose a value from MP3_RATES.

For analysis, run `media::decode` on a worker. The callback borrows a reusable
interleaved stereo i16 buffer at 48 kHz, with total duration in microseconds.
Return an error to cancel. Keep a single eq::Equalizer across blocks for DSP.
For generated sound, audio::play blocks for up to one second of PCM and
audio::BufferedOutput offers a bounded queue that drops excess samples.
Open and drop BufferedOutput on a worker because shutdown drains the queue.

Video playback uses the native Player window. The probe reports dimensions,
codec names, sample rate, channel count, duration, title, artist and album.
Album covers do not count as video streams. See user/player-open for usage.

## Simultaneous music playback

Playback uses `audio::Output` to send stereo samples to the desktop mixer.
For continuous PCM, open one Output per producer on a worker, call write
with 960 interleaved stereo frames (1,920 samples) per 20 ms period, and
call drain at natural EOF. Keep partial periods for the last block. A full
queue sleeps until the mixer acknowledges playback. Do not call write or
drain on the UI thread. An Output opened without desktop services falls
back to synchronous device playback.

The desktop supports eight concurrent streams. It mixes corresponding
left and right samples with a wide accumulator and limits loud combined
peaks. Each producer queues at most five periods on ARM or eight on x86.
A stalled or paused producer contributes no samples and never holds up
other tracks. The legacy audio::play call still addresses the device
directly for short clips.

## Games

Reuse `yarix_sdk::game` for native Rust games. It exposes the existing
`yarixos_gfx::game` software renderer alongside the compositor-backed
`GameWindow`. The C small3dlib port retains its own fixed-point API in
[retro3d.h](../../sdk/c/include/yarix/retro3d.h).

```rust
use yarix_sdk::game::{Color, Event, GameWindow, Sprite, Rect};

fn play() -> yarix_sdk::Result<()> {
    let mut window = GameWindow::open("Demo", "Demo", 800, 600)?;
    let gem = Sprite::new(&[b".x.", b"xxx", b".x."], |p|
        Color(if p == b'x' { 0xff38d4bd } else { 0 })
    ).unwrap();
    let mut x = 0.0;
    loop {
        while let Some(event) = window.poll()? {
            if matches!(event, Event::CloseRequested { .. }) {
                return Ok(());
            }
        }
        window.frame(true, |canvas, dt| {
            x = (x + 90.0 * dt) % canvas.bounds().w as f32;
            canvas.clear(Color(0xff101925));
            gem.draw(canvas, Rect::new(x as i32, 60, 48, 48));
        })?;
    }
}
```

- Drain events before calling frame. F11 toggles fullscreen and Escape
  requests close. Use poll_with_escape for a pause menu and toggle_fullscreen
  for a menu action. Reset held inputs on focus loss. Games needing relative
  input can request capture on focus gain and release it on exit.
- Pass false to frame for static scenes. Call redraw on state changes.
  The loop sleeps when idle and limits elapsed time to 75 ms after stalls.
  The default cap is 60 FPS. Use set_fps(0) for benchmarks.
- Build sprites once. For indexed pixel art the renderer stores colored
  horizontal runs. Use Canvas::blit for detailed image sheets. For a grid
  shooter use cast_grid once per column and pass that depth slice to
  Sprite::billboard. Draw billboards back to front. For textured triangle
  meshes reuse Renderer and Vertex.
- Use GridCamera::project for forward and lateral coordinates. WorldBuffer::draw
  reuses a reduced-resolution surface and scales it to the window. At 100% it
  draws directly. Draw HUD elements on the destination after the world.
- Render to the supplied canvas and reuse buffers across frames. Keep file
  loading and audio playback on workers. Vibe Strike uses audio::Output.

Run `game3d --2d` for the sprite demo or `game3d` for textured triangles.
Append `--bench` to either for a one-second presentation benchmark.
See [Game 3D](../../user/game3d/src/main.rs) and
[Vibe Strike](../../user/vibestrike/src/main.rs) for full examples.

## Drawing a batch

Keep a `yarix_sdk::gfx::Software` instance in the app to reuse scaling buffers.
For example, inside a paint handler with a canvas widget named `id`:

```rust
use yarix_sdk::gfx::{Color, Draw, Point, Rect, submit};

ui.draw_canvas(id, |target| {
    let tile = Rect::new(0, 0, 32, 32);
    submit(&mut self.renderer, &mut target.canvas, &[
        Draw::Fill(tile, Color::WHITE),
        Draw::CopyWithin(tile, Point::new(32, 0)),
    ]);
});
```

Commands run in order and honor the canvas clip. Blit and Scale borrow their
source views until submit returns. A custom Backend can decline an operation
before modifying the canvas. The CPU then draws it in place. The return value
counts those fallbacks. Software uses native CPU span routines where available.

## Optional device operations

Call `yarix_sdk::accelerator()` once and keep the returned
`Option<gfx::Accelerator>` with the window. With `virgl=on`, a verified
device can scale a packed surface, blend over an opaque canvas, or move
an overlapping rectangle on the same canvas. Each method returns false
without changing the target if it cannot finish the operation.

```rust
use yarix_sdk::gfx::{Accelerator, Filter, Surface};

fn resize(device: &mut Option<Accelerator>, source: &Surface<'_>, target: &mut Surface<'_>) {
    let filter = Filter::Bilinear;
    if !device.as_mut().is_some_and(|d| d.scale(source, target, filter)) {
        let bounds = target.bounds();
        let mut canvas = target.canvas();
        canvas.clear(yarix_sdk::gfx::Color::TRANSPARENT);
        canvas.blit_scaled(&source.view(), source.bounds(), bounds, filter);
    }
}
```

The device path stages the pixels and reads back the result synchronously.
It can cost more than CPU drawing. Use a worker for expensive offscreen
jobs. The surfaces remain CPU-owned and no raw GPU commands are exposed.

## Triangle drawing and the render worker

`accelerator()` can return a device that supports only a subset of operations.
Call `device.triangles(&vertices, &mut surface)` with three vertices per
triangle, each `[x, y, z, w, red, green, blue, alpha]` in clip space with
positive w and premultiplied colors. The top row is y = −1 in normalized
device coordinates. A false return leaves the surface untouched.

`yarix_sdk::RenderQueue::new(draw)` keeps a closure on one worker thread.
Move owned frame data into `submit`. A busy queue returns the input to the
caller. Use `collect(false)` at frame boundaries or `collect(true)` to wait
for outstanding work. An idle queue returns immediately. Submit the next
frame before presenting the completed one. Dropping the queue stops and
joins the worker. See [the rotating cube](../../user/game3d/src/triangles.rs).
