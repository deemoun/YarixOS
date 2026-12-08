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

## Keep the window responsive

Use `Context::background(work, complete)` for blocking filesystem calls, process launches, network requests, and expensive computation. Move owned inputs into the worker. The event loop waits on the worker’s termination handle alongside input and frame events. Its completion callback creates a message for `App::update`, where the app applies the result to its widgets. Keep the returned source ID if the view may need to cancel delivery. Cancellation lets the worker finish in the background.

## Launch another app

Use `yarix_sdk::launch::app("com.yarixos.calendar")` to start Calendar. To open a document in an app that accepts a filename, call `yarix_sdk::launch::open_with(id, path)`. Both return a process handle or an error. Relative document paths resolve against the caller’s working directory and travel as a single argument.

The ID is the bundle’s `app.json` ID. System bundles take precedence over installed bundles. Duplicate IDs within the selected directory return `ALREADY_EXISTS`. To list an ID at a specific position in the launcher, use an entry such as `Calendar, clock, app:com.yarixos.calendar` in `assets/etc/apps.conf`. ID launches receive no privileged startup handles.

## Tabs in desktop apps

Keep a `yarix_sdk::ui::TabSet<Page>` in your app state, where each `Page` owns the document or navigation state for one tab. Build the strip with `b.tabs(&labels, tabs.active()).on_select(Msg::SelectTab)`. Handle a selection with `tabs.select(index)` and display the selected page.

Use `tabs.open(page)` to insert a tab beside the active one, `tabs.cycle(forward)` to switch, and `tabs.close()` to remove the current tab. Closing the final tab returns `None`, so the app can keep its window open or run its normal close handler. After each change, update the strip with `ui.set_items` and `ui.set_selected`. In your key handler, `TabAction::shortcut(key, modifiers)` maps Ctrl+T, Ctrl+W, Ctrl+Tab and Ctrl+Shift+Tab to these actions.

## Static C command-line programs

With Clang and the project's pinned Rust toolchain installed, run from the checkout:

```sh
mkdir -p Shared
sdk/c/cc sdk/c/examples/copy.c -o Shared/copy
./run.sh
```

Place an input file named `input.bin` in `Shared/`. In the guest shell:

```sh
cp /shared/copy /data/copy
/data/copy /shared/input.bin /data/output.bin
```

The example creates a new destination and returns status 1 if it exists.
The compiler driver links a single freestanding C translation unit with the
static ARM64 runtime. The headers cover `open`, `read`, `write`, `close`,
`lseek`, `dup`, `dup2`, and thread-local `errno`. The process has 128 descriptor
slots, including inherited standard streams. Duplicates share the open file
position and buffered channel input. Paths use UTF-8 and resolve against the
inherited working directory. Filesystems choose creation permissions.

Run `python3 sdk/c/tests/smoke.py` to build the example and descriptor tests
and run them in QEMU with a temporary data disk and shared folder.

### Directories and paths

Build the sample directory lister on the host:

```sh
mkdir -p Shared
sdk/c/cc sdk/c/examples/ls.c -o Shared/ls
```

In the guest shell:

```sh
cp /shared/ls /data/ls
/data/ls /data
/data/ls /shared
```

With no argument the example lists the current directory. It skips hidden names
and prints one entry per line in filesystem order. The SDK provides
`opendir/readdir/closedir`, `stat/fstat`, `chdir/getcwd`, `mkdir`, `rename`,
`unlink` and `rmdir`. Each directory stream owns its current entry, valid until
the next read or close. Clear errno before readdir to distinguish EOF from an
error. Listings omit the synthetic entries `.` and `..`; both work in paths.
Working directories are tracked by pathname. Rename works within a mount and
returns EXDEV across mounts. The SDK's stat header exposes the device, inode,
type and mode, link count, byte size and modification time in seconds.

### Terminal input, pipes and child processes

C terminal programs can save their current settings with `tcgetattr`, apply
`cfmakeraw` and `tcsetattr(TCSANOW)`, and restore the saved settings on exit.
The supported native mode is noncanonical input without echo. VMIN can be 0
or 1 with VTIME 0. ISIG selects the shell's interrupt handling or a raw Ctrl-C
byte. Other mode requests return ENOTSUP. These settings belong to the SDK
process and use the terminal control channel supplied by its launcher.

Use `poll` for input, writable streams, hangup and deadlines (milliseconds).
YarixOS additionally reports a window-size change as POLLPRI on a terminal
descriptor. Read the latest grid and pixel dimensions with TIOCGWINSZ to
acknowledge it. Regular files are immediately ready; redirected input is not
a tty. The kernel supports up to 64 wait items, including the terminal
control channel when needed.

`pipe` creates read and write descriptors. To start a program, call
`posix_spawn` with its path, argument vector and environment (use `environ`
to inherit yours). File actions support ordered open, close and dup2.
Descriptors survive launch unless closed by an action or marked close-on-exec
with O_CLOEXEC or F_SETFD. Nonstandard fd numbers are restored in C SDK
children. The startup ABI transfers up to 16 handles including standard
streams. The spawn API supports default attributes; process groups, job
control and forwarding terminal resize events to grandchildren are outside
this subset.

`waitpid` accepts a direct child's PID or -1 for any direct child, with blocking
wait or WNOHANG. Use WEXITSTATUS for the exit code. See
[sdk/c/tests/processes.c](../sdk/c/tests/processes.c) for a pipeline with
separate output and error streams. Run `python3 sdk/c/tests/smoke.py` for
the QEMU checks, including a terminal resized while the C program is waiting.

### Buffered C streams

The SDK includes a small single-threaded stdio implementation for CLI ports:
16 streams, 4 KiB buffers, stdin/stdout/stderr, open/close, block (fread/fwrite), character and line
I/O, seek/tell, EOF and error flags, and integer/string formatted output.
For bounded formatting, snprintf and vsnprintf return the length before truncation.
A zero-sized buffer can be NULL for a length query.
Normal return from main and exit flush pending output. Use fflush or fclose
to check for a write error before returning success. Floating-point formats
are outside this subset. The QEMU smoke test uses a host `xxd` on PATH as the
reference for the guest port.
