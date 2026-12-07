# YarixOS desktop SDK

A native desktop app is a Rust executable with its own process. Depend on
`yarix-sdk` and import `yarix_sdk::prelude::*`. The [Counter example](../user/counter/src/main.rs)
opens one window, keeps a number in application state and updates a label when the user
activates a button. Run `./run.sh` and select **Counter** in the launcher to try it.

## Make your first app

1. From the repository root, run `cp -R user/counter user/myapp`. Change both occurrences
   of `counter` in the copied Cargo.toml to `myapp`.
2. Edit the title and app name in `WindowOptions`. Add the line `My App, info, /bin/myapp`
   to `assets/etc/apps.conf` to list the program in the launcher.
3. Run `cargo build -p myapp --target aarch64-unknown-none` for a quick compile check.
   Run `./run.sh` to rebuild the image and open **My App** in the guest. The build
   discovers programs under `user/` and installs each binary under `/bin`.

## How a window works

| API | Responsibility |
|---|---|
| `entry!`, `run`, `WindowOptions` | Start the process, configure the window and run its event loop. |
| `Ui::build` | Compose widgets in rows and columns. Bind a widget ID to update it later. |
| `App::update` | Receive an application-defined message from a button or another event source. Update application state and the affected widgets here. |
| `Context::every` | Schedule a recurring message through the event loop. |
| `yarix_sdk::dialogs` | Show standard file choosers and message boxes. |
| `yarix_sdk::audio::play` | Play a short stereo PCM clip on a worker thread (48 kHz, interleaved `i16`, up to one second). |
| `yarix_sdk::ui` | Access the complete native widget toolkit. |

The SDK uses the same toolkit and compositor connection as the built-in apps. The runtime
handles input delivery, repainting and desktop theme and scale changes. Keep handlers
short so the window stays responsive. This first SDK builds against the same YarixOS
checkout as the guest and targets its ARM64 userspace.
