# YarixOS desktop SDK

A native desktop app is a Rust executable with its own process. Depend on
`yarix-sdk` and import `yarix_sdk::prelude::*`. The [Counter example](../user/counter/src/main.rs)
opens one window, keeps a number in application state and updates a label when the user
activates a button. Run `./run.sh` and select **Counter** in the launcher to try it.

## Cross-compile a standalone program

Use the pinned stable Rust toolchain, Clang and rust-lld. Set `YARIX_ARCH`
to `aarch64` (also `arm64`) or `x86_64`. The x86 drivers use the same
freestanding target selection as the image build. All build tools run on
the host. No compiler or background service is added to the guest.

```sh
export YARIX_ARCH=x86_64
sdk/c/cc sdk/c/examples/copy.c -o Shared/copy
sdk/c/cc sdk/c/examples/worker.cpp -o Shared/worker
sdk/rust/build sdk/rust/hello.rs -o Shared/hello
```

Copy the matching binary to the guest with `cp /shared/hello /data/hello`,
then `chmod 755 /data/hello` and run `/data/hello`. The Rust helper
builds one no_std source file using the local runtime. For a full Cargo
project use the application layout below. The C++ example uses a
freestanding C++17 subset and a C entry point. A hosted standard library
and exception runtime are outside this SDK. Standalone C builds strip
debug info when YARIX_ARCH is set. Set YARIX_DEBUG=1 to keep it.

### Native POSIX subset

- Include `pthread.h` for create, join, detach, identity, thread-specific
  keys, stack size, normal mutexes, once initialization and condition
  variables. Timed condition waits use absolute CLOCK_REALTIME. Contended
  waits sleep on kernel futexes. Recursive and process-shared locks,
  cancellation and custom signal handlers are unsupported.
- `time.h` exposes clocks, time and nanosleep. `signal.h` exposes
  positive-PID kill and raise for signal 0, HUP, INT, KILL and TERM.
  Use WIFSIGNALED and WTERMSIG with waitpid. Native identity follows
  the guest user, with primary GID equal to UID.
- `pipe2` and `socketpair(AF_UNIX, SOCK_STREAM, 0, pair)` use kernel
  channels. Both support close-on-exec and nonblocking flags. These
  are local endpoints. Normal sandbox restrictions on channel creation
  still apply.

### Optional native libraries

Build a self-contained position-independent C library for the target
architecture. Add it to the immutable system image and rebuild that
architecture. Keep the same architecture for the caller.

```sh
mkdir -p assets/lib
sdk/c/so sdk/c/examples/mathlib.c -o assets/lib/math.so
sdk/c/cc sdk/c/examples/plugin.c -o Shared/plugin
```

Run the example with `/data/plugin /lib/math.so` after copying it and
setting the executable bit. The native loader accepts the SDK's single
read/execute segment format under /lib. It resolves exported functions
with dlopen(RTLD_NOW), dlsym, dlerror and dlclose. Repeated opens in
one process reuse a mapping. Close only after all callers have finished.
No imports, writable data, relocations, constructors, TLS or automatic
startup linking are supported. Linux ELF programs use LinuxRun's separate
dynamic linker. Native sandboxes do not grant /lib access by default.

### Managed Linux CLI packages

Use `linuxrun --compat` to list known programs and their presence in
the image. `linuxrun --missing` shows recent ENOSYS and EACCES entries
from the boot log, including optional libc probes. Presence alone
does not guarantee all app features work.

To sign a Linux executable with the [package tools](../README.md#signing-and-publishing-native-packages),
append the word `linux` after the dependencies in its manifest.

```text
worker 1 read,threads 96 80 30 - linux
```

Both executable and PIE ELF files are supported for the matching CPU.
Use a static binary or an interpreter and libraries in the guest runtime.
The Linux CLI permission ceiling permits read access and shared-process
workers. Set `ypkg permit worker threads on` to enable workers at the
next launch. The kernel rejects fork, exec, GUI, networking and writable
paths in this profile. HOME and YARIX_APP_DIR point to the selected
scope. The loader gets /linux/lib without the desktop preload.

### Compatibility checks

With release images and the host yarix-fs example built, run
`python3 xtask/tests/sdk_compat.py aarch64` and repeat with `x86_64`.
This compiles and runs the native probes and a dynamically linked
Linux pthread program. For the optional signed tests, build disposable
images with a test public key and pass `--seed /path/to/test-seed`.
The seed stays on the host. For `--plugins`, build the mathlib example
for both targets into assets/lib/test-aarch64.so and
assets/lib/test-x86_64.so before building both test images.
Remove the fixtures and test public key before building release images.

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
checkout as the guest and targets ARM64 and x86-64 userspace.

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
chmod 755 /data/copy
/data/copy /shared/input.bin /data/output.bin
```

The example creates a new destination and returns status 1 if it exists.
The compiler driver links a single freestanding C translation unit with the
static runtime for the selected CPU. The headers cover `open`, `read`, `write`, `close`,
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

## Installing applications in a running guest

Open **Application Installer** from the desktop launcher, or open a Debian package
from Files. Enter a trusted source path and confirm with Y. The native shell also
supports these commands (replace the sample paths with your own).

```sh
appctl inspect /shared/Example.app
appctl install /shared/Example.app
appctl install /shared/hello
appctl inspect /shared/dbus-bin.deb dbus-send
appctl install /shared/dbus-bin.deb dbus-send
appctl list
appctl run deb.dbus-bin
appctl configure deb.jq file .
```

A native directory bundle needs an app.json and a matching guest executable.
Bare ELF files and Debian programs use the Linux terminal launcher. For packages
with several programs the optional last argument selects which one to register.
Without it, the first ELF program in archive order wins. Installation stages a
copy on the data disk, then renames it into /data/Applications. Existing paths
are refused. Inspection uses temporary space on that same disk.

The Debian importer accepts uncompressed, gzip and XZ tar members, up to
48 MiB per package and 64 MiB per decompressed member archive. It extracts ELF
programs from bin and usr/bin and shared libraries from lib and usr/lib.
It skips maintainer scripts and distro configuration. Place matching library packages beside the application package. The installer
resolves ELF library names recursively and stages private copies before publishing the app. Library-only packages go into /data/LinuxPackages. The importer
checks ELF dependencies by filename against the app, /linux/lib and installed
libraries, copying additional dependencies into the bundle. This does not verify
symbol versions, dynamically loaded plugins or syscall coverage. Packages
requiring system services, an X server or system-wide resources may fail.
Use trusted inputs only. The installer does not authenticate package signatures.

### Running installed Linux tools

The first Start menu launch offers **Choose a file**, **Run with arguments**
and **Start interactively**. The launcher remembers the choice. Enter each
argument on a separate line. File mode appends the chosen document as one
argument and adds the tool to the Files context menu. For jq, enter a single
dot as its filter. Use `appctl configure deb.jq` to change the preference.
Older bundles gain their shell command when you configure them.

New Linux Shell sessions search installed commands after /linux/bin. Each
command sets its own library path and preserves the caller's arguments,
working directory, environment and streams. For example, run
`cat /Applications/Calculator.app/app.json | jq -r .name`.

## Drawing a 3D frame

The yarixos_gfx::game module renders indexed triangles on the CPU. Keep one Renderer
per target and reuse it across frames. Use camera coordinates with +Z forward,
+Y up, a vertical field of view of 90 degrees and a near plane at 0.05.
The optional texture replaces the flat color. Sampling uses perspective-correct
normalized UVs, with zero-alpha texels discarded. Use opaque textures or cutouts.

```rust
use yarixos_gfx::{Color, game::{Renderer, Vertex}};
let mut scene = Renderer::new(480, 360);
let vertices = [[-1., -1., 3.], [1., -1., 3.], [0., 1., 3.]]
    .map(|position| Vertex { position, uv: [0., 0.] });
scene.begin(Color(0xff101925));
scene.draw(&vertices, &[[0, 1, 2]], Color(0xff38d4bd), None);
let image = scene.view();
```

Blit the resulting View to a window canvas and commit its damage region.
See user/game3d/src/main.rs for frame callbacks and controls. Run game3d
to see the textured cube, Space to pause or resume, Esc to close.
The command game3d --bench reports frames submitted over about one second.
This measures the guest window loop including scheduling and presentation
backpressure. It is not a GPU throughput measurement.
