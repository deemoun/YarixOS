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
freestanding C++17 subset and a C entry point. For STL and exceptions, use the
[optional C++ driver](#native-c-and-shared-libraries). Standalone C builds strip
debug info when YARIX_ARCH is set. Set YARIX_DEBUG=1 to keep it.

### Native POSIX subset

- Include `pthread.h` for create, join, detach, identity, thread-specific
  keys, stack size, normal, recursive and error-checking mutexes, once
  initialization and condition variables. Timed locks and condition waits
  use absolute CLOCK_REALTIME. Rebuild consumers for the new mutex layout.
  Worker cancellation is deferred to explicit checkpoints and semaphore wait
  loops. See [Phase 14](phase14-posix.md) for cancellation limits.
- Place process-shared mutexes, conditions and unnamed semaphores in a
  MAP_SHARED mapping. Use shm_open/shm_unlink for named storage, and
  sem_open/sem_close/sem_unlink for named semaphores.
- posix_openpt opens /dev/ptmx. Use grantpt, unlockpt and ptsname_r
  before opening /dev/pts/N. Another process with the same UID can open
  the unlocked slave by name while the master is alive. /dev/tty
  resolves an attached controlling PTY.
- `openpty` in `pty.h` allocates a raw, anonymous, bidirectional pair.
  Pass NULL for the name. The pair shares window size and terminal flags.
  Use forkpty or login_tty to start a controlling session. The native SDK
  supports getsid, setsid, tcgetsid, tcgetpgrp and tcsetpgrp. ICANON handles
  newline, erase and EOF. ECHO runs during slave reads. ISIG sends interrupt
  and stop events to the foreground group on Ctrl-C and Ctrl-Z.
  See [terminal and mapping measurements](phase13-4-performance.md).
- Use `setenv` and `unsetenv` before starting threads. They replace the
  environment vector, so fetch pointers again after a change. `posix_spawnp`
  searches the caller's PATH. Pass the updated `environ` to the child.
  Single-threaded native C applications can use `fork`, `execve`, `execv`,
  `execvp` and `_exit`. Use `posix_spawn` for direct launches from threaded
  applications. `wait` and `waitpid` collect direct children once.
- `time.h` exposes clocks, time and nanosleep. `signal.h` exposes
  kill, killpg and raise for signal 0, HUP, INT, KILL, USR1, USR2, PIPE, TERM, CHLD, STOP, TSTP, WINCH and CONT.
  Use kill(0, sig) for the current group. kill(-1, sig) is unsupported.
  Use WIFSIGNALED and WTERMSIG with waitpid. Native identity follows
  the guest user, with primary GID equal to UID.
- `sched_yield()` yields the current thread to the native scheduler.
- `pipe2` and `socketpair(AF_UNIX, SOCK_STREAM, 0, pair)` use kernel
  channels. Both support close-on-exec and nonblocking flags. These
  are local endpoints. Normal sandbox restrictions on channel creation
  still apply.

### POSIX regression checks

See [native process benchmarks and regression coverage](phase13-processes.md) for ARM64 and x86_64.

Build both release images, then run the native C, interactive shell and LinuxRun
checks with a disposable guest disk. These are project regression tests.
They do not measure overall POSIX conformance.

```sh
set -e
for arch in aarch64 x86_64; do
    sdk/install "$arch"
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/sdk_compat.py "$arch"
done
```

See the [Open POSIX results](posix-results.md) for upstream interface tests,
coverage gaps and reproduction commands.

The LinuxRun process probe checks creation with SIGCHLD, parent identity,
exec of the Linux shell, normal and signal exit status, WNOHANG, and thread
signal masks. LinuxRun supports a subset of Linux clone and wait options.
ARM64 already commits anonymous pages on fault. x86_64 LinuxRun now
shares a read-only zero page across anonymous private mappings until a
write by the application or kernel needs a private frame. File-backed
paging and writable Linux MAP_SHARED remain incomplete.

### Native startup linking

The native loader can map a version-matched system library at process
startup on ARM64 and x86_64. The first consumer is the shared Qt runtime
for FeatherPad and FocusWriter. The client and provider are fixed-address
ELF64 images built together. Each process keeps private writable segments,
runs its own constructors and shares the provider's read-only code. See
[the native link contract](../ports/qt/shared/README.md) and the
[Phase 9 measurements](phase9-performance.md).

### Native dynamic libraries (Phase 9.3 and 9.4)

Use the same YARIX_ARCH (aarch64 or x86_64) for the library, client and
guest. The following commands produce a versioned library and a client
that uses an ordinary C function call.

```sh
export YARIX_ARCH=aarch64
mkdir -p target/native-example
cd target/native-example
printf '%s\n' 'extern int square(int); int main(void) { return square(7) != 49; }' > check.c
../../sdk/c/so ../../sdk/c/examples/mathlib.c -o libmath.so.1
../../sdk/c/cc check.c -o check libmath.so.1
cd ../..
```

The SDK uses the output basename as the SONAME. Pass additional library
files after the output name of sdk/c/so for DT_NEEDED dependencies.
For sdk/c/cc, pass either ordinary objects and archives or SDK libraries.
In library mode the host needs Python 3 to generate tail-call stubs and a
bounded ELF note. The SDK resolves imported C functions before main.
Use dlopen, dlsym, dlerror and dlclose for optional features. RTLD_NOW
and RTLD_LAZY both resolve imports at load time. Add RTLD_NOLOAD to
acquire a reference only if the library is already loaded.
RTLD_LOCAL is the default. RTLD_GLOBAL exposes a library and its dependencies
to RTLD_DEFAULT and the handle returned by dlopen(NULL, RTLD_NOW). The
global scope contains promoted DSOs only. Symbols from the statically
linked main executable are unavailable. Promotion lasts until unload.
Each open keeps the dependency graph live until the matching close.
Stop all callers before releasing their pointers.

The loader supports native ELF64 ET_DYN libraries with a read-only code
segment, optional private writable tail, SysV symbol hash and RELA
relative, absolute, global data and jump slot relocations. It rejects
cycles and caps the graph at 12 libraries, 8 MiB per file and 8 MiB of
private data per library. Symbols bind when a library opens. TLS,
constructors, GNU symbol versions and arbitrary Linux DSOs fall outside
this profile. LinuxRun keeps its own dynamic linker. Qt retains the
fixed startup contract above.

For system-wide use, stage the matching library under assets/lib and
rebuild the image. An unrestricted client can open the basename or its
absolute /lib path. Use ldd PATH to inspect startup imports or direct
library dependencies without running code.

For sandboxed deployment, sign the library and executable separately
with the ypkg example using these two manifest lines in separate files.

```text
math 1 none 8 100 0 - library
check 1 none 64 100 0 math@1
```

A library package named math must supply libmath.so.MAJOR with a positive
major version. The package version after the name is an independent,
monotonically increasing release number. Publish math.ypkg and check.ypkg
in the same signed-package catalog. After ypkg update, ypkg install check
resolves the dependency. Use ypkg why NAME to trace installed dependents,
ypkg libs check to inspect the set and
ypkg run check to launch. Each launch transfers immutable snapshots of
the declared libraries. This requires no package-cache access for the app.
The loader maps them on demand, with private writable data per process.
Identical live package snapshots can share frames. Weak cache entries
retain no payload once unused.

Upgrades preserve SONAME and exported names. A function signature change
still needs a new ABI and coordinated migration. Removing a required
library fails. Rollback restores the previous transaction for future
launches. System Monitor and /proc/PID/status show fixed and dynamic
library counts. No new daemon is required.

Run xtask/tests/native_dso.py ARCH SEED only on disposable images with
the corresponding public key in /etc/ypkg.pub. Keep the private seed
outside all guest shares. Rebuild release images without the fixture. Verify the rebuilt images
with python3 xtask/tests/release_keys.py /path/to/test-public-key.
See the [Phase 9.3 and 9.4 measurements](phase9-4-performance.md).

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
streams. The spawn API supports default attributes and POSIX_SPAWN_SETPGROUP.
Interactive sh supports Ctrl-Z, jobs, bg and fg. The desktop and serial
shells use a separate control channel. Native PTY clients query the current
size with TIOCGWINSZ. Automatic SIGWINCH delivery remains unsupported.

`fork()` returns zero in the child and the child's PID in the parent.
The native kernel shares private writable pages until a write, preserving
the calling thread's general registers, FP state, TLS and descriptor numbers.
Confined callers and processes with multiple live threads cannot fork or
replace their image. Forking inside an asynchronous handler is unsupported.
Use `_exit` after a failed exec in a child to avoid flushing the parent's
copied stdio buffers.

`execve` stages a native image before changing the active address space.
Successful replacement keeps the process ID, process group and parent wait
handle. C SDK programs also pass non-CLOEXEC descriptors, direct child wait
handles, ignored dispositions and the signal mask to the new image. These
handles share the startup limit above. Caught dispositions reset. `execvp`
uses PATH and does not interpret unrecognized executables as shell scripts.
See [fork_exec.c](../sdk/c/tests/fork_exec.c) for a runnable example.

Native children inherit their parent's process group. Use POSIX_SPAWN_SETPGROUP
with posix_spawnattr_setpgroup to create a group (0) or join a live group
owned by the same user before the child runs. getppid, getpgrp, getpgid and
setpgid are available. A parent may change a forked child's group until
the child executes another image. Spawned children have already crossed exec.
waitpid accepts a child PID, -1 for any child, 0 for the caller's group or
a value below -1 for a specific group, with blocking wait or WNOHANG.
WUNTRACED and WCONTINUED request stop and resume notifications without
reaping the child. Inspect WIFSTOPPED, WSTOPSIG and WIFCONTINUED before
reading WEXITSTATUS. Remote signals check each target's permissions. See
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

## Native C ports

Phases 9.5 and 9.6 add a per-architecture static C SDK. Install the host
Rust llvm-tools-preview component and the same target toolchain used by
the OS. Clang, Python 3 and pkgconf run on the host. From the repository
root, build an SDK and configure a CMake project as follows.

```sh
arch=aarch64  # or x86_64
sdk/install "$arch"
sdk="$PWD/target/sdk/$arch"
"$sdk/bin/yarix-cc" -Os -s hello.c -o hello
"$sdk/bin/yarix-pkg-config" --modversion yarix
cmake -S path/to/project -B "target/project-$arch" -G Ninja \
  --toolchain "$sdk/yarix.cmake" -DCMAKE_BUILD_TYPE=MinSizeRel
cmake --build "target/project-$arch"
```

Move the entire SDK directory together. Keep separate CMake build trees per
target. The driver links native static ELF files with section garbage collection.
The installed drivers also support [C++ and shared libraries](#native-c-and-shared-libraries). Configure
checks compile static archives, so always link and run a client in the guest.
The wrapper searches the SDK's lib/pkgconfig and any target-only directories
in YARIX_PKG_CONFIG_PATH. Set YARIX_PKGCONF to select a host pkgconf binary.

The [native CLI ports](../ports/native-cli/README.md) exercise string and
token parsing, allocation overflow checks, in-place sorting, binary search,
stream pushback and large integer formatting. pkgconf uses the SDK's
strlcpy and strlcat. The C runtime also supplies strsep, posix_memalign,
asprintf and emulated _Thread_local storage. The SDK also exposes getline,
getdelim, pread, pwrite and private file and anonymous mappings. Handle short
I/O. Private file changes stay local to the mapping. For shared mappings see the next section. Collation is bytewise.
This is a POSIX subset. See [measurements](phase9-6-performance.md).

## Shared files and threading

Phases 10.1 and 10.2 extend the native SDK on ARM64 and x86_64.
Build the [optional SQLite, Lua and posixcheck programs](../ports/native10/README.md)
to exercise these paths.

- Private anonymous memory commits on demand. The x86_64 sandbox
  retains the charged allocation path. Private page-aligned, whole-page
  ranges of immutable system files can use copy-on-write image backing.
  Other private files are staged one page at a time. Zero pages need no
  write into the destination on ARM64.
- MAP_SHARED on a readable file requires a page-aligned offset. Writable
  views require a writable descriptor. Overlapping ranges of the same
  disk file share backing pages even across separate opens. Each view
  retains its write ceiling and keeps the file alive after close.
  Unmap a shared view in full. Partial shared unmaps return ENOTSUP.
- Synchronize writers. MS_SYNC merges local edits with the file and requests
  file sync. MS_ASYNC currently performs immediate writeback without the
  durability request. Both refresh unmodified bytes. A subrange can flush
  the whole view. A writable view stores a byte-for-byte baseline to detect
  edits. Matching aliases reuse it. Read-only files need no baseline.
- Fork preserves shared anonymous and file mappings. The native
  writable-volume cache keys pages by filesystem, inode and page offset.
  Ordinary native descriptor writes update live cache pages. Use msync
  before relying on the contents through ordinary file reads from other
  processes. Synchronize concurrent edits to avoid lost updates.
  Writes past EOF do not extend the file. Size the file before mapping.
  Check MS_SYNC errors explicitly before exiting.
- mprotect supports data protections including PROT_NONE, read-only and
  read-write. Executable upgrades are rejected. On x86_64 a protection
  request must fit a single native data mapping.
- madvise accepts NORMAL, RANDOM and SEQUENTIAL as validated hints.
  WILLNEED requests population. DONTNEED discards unlocked private
  anonymous pages. mlock and munlock round the range to page boundaries.
  Memory is nonpageable and the SDK prevents explicit discard of locked
  ranges. Locks do not survive fork. See [VM and loader tests](phase14-vm-loader.md).
- pthread barriers are reusable within one process. Workers inherit the
  signal mask. The SDK supports signal, raise, pthread_sigmask, sigpending,
  sigaction and sigprocmask for HUP, INT, USR1, USR2, PIPE, CHLD, TSTP,
  WINCH, CONT and TERM.
  Handlers support sa_mask, SA_NODEFER, SA_RESETHAND and limited SA_RESTART. Blocked
  signals coalesce until unblocked. SIGKILL cannot be caught or blocked.
  External handlers run via a user trampoline with a kernel-owned return
  frame. Repeated pending signals can coalesce. Use only async-signal-safe
  operations in handlers. Delivery during blocked I/O, nested signals and
  thread selection are limited. Real-time signal queues remain unsupported.
  See [Phase 15](phase15-posix.md) for interval timers, signal stacks,
  thread scheduling, message queues and fixed mappings. See [async_signal.c](../sdk/c/tests/async_signal.c).
- clock_nanosleep accepts relative and absolute monotonic or realtime
  deadlines. Realtime deadlines are converted once to a relative interval.

See the [Phase 10 measurements](phase10-performance.md).

## Native C++ and shared libraries

Phases 10.3 and 10.4 add an optional C++17 driver and a shared-library
profile for the installed C and C++ drivers. The C-only install remains
available. No C++ runtime library is added to a default guest image.

Prepare the pinned musl 1.2.5 sources and LLVM source directories from
ziglang 0.16.0 under target/qt-sources. The existing ports/qt/fetch-sources.sh
fetches these and other desktop sources. Only musl, ziglang/lib/libcxx,
ziglang/lib/libcxxabi and ziglang/lib/libunwind are needed to build this SDK.
Use the native C prerequisites plus clang++, llvm-objcopy and make. The host
build reuses the desktop port build scripts without building Qt. The generated
runtime cache lives under target/sdk-runtime. Set YARIX_REBUILD_CXX=1 to
rebuild after changing the runtime sources or configuration.

```sh
arch=aarch64 # or x86_64
sdk/install "$arch" --cxx
sdk="$PWD/target/sdk/$arch"
"$sdk/bin/yarix-c++" -Os -s ports/native-cxx/check.cpp -o cxxcheck
cmake -G Ninja -S path/to/project -B "target/project-$arch" \
    --toolchain "$sdk/yarix.cmake" -DCMAKE_BUILD_TYPE=MinSizeRel
cmake --build "target/project-$arch"
```

Use the C++ driver for the final link of any program containing C++ objects.
Normal main, static constructors, destruction, exception unwinding, RTTI,
strings, containers, algorithms and input file streams are exercised by the
[guest tests](../ports/native-cxx/README.md). This is a selected libc++
runtime. Full std::filesystem and the entire hosted C++ library are unverified.
The C++ runtime uses the musl pthread type layout. Do not exchange native
C SDK pthread objects directly with C++ translation units.

### Shared library profile

Use CMake add_library with SHARED and an integer SOVERSION, or pass -shared
and an output basename such as libscore.so.1 to the driver. Link a client
with the provider's ELF path, or with -L and -l when the unversioned symlink
exists. The driver prefers static archives within a search directory. It
generates an import note and function stubs and binds them before C++
initialization. The loader also exposes dlopen with RTLD_NOW, dlsym,
dlerror and dlclose through dlfcn.h. Dependency resolution uses trusted
/lib images or executable handles supplied by the signed package manager.

Use exported C functions for the interface. Keep C++ objects and exception
handling inside the executable. Providers must be self-contained PIC code
or depend on other compatible providers. No ELF TLS, global constructors,
cross-library exceptions or imported data are supported in these DSOs.
This profile does not load arbitrary Linux libraries. The trusted host image
builder accepts YARIX_SDK_LIB_DIR/<arch> and checks the ELF machine, library
format and SONAME. Leave it unset for ordinary releases.

See [benchmark results](phase10-4-performance.md).

## Phases 10.5 and 10.6

The C SDK supports guest-local abstract Unix stream sockets. Set sun_family
to AF_UNIX and the first sun_path byte to zero. Pass the offset of sun_path
plus one plus the binary name length to bind or connect. Names may contain
embedded zeros. Use listen and accept or accept4 for servers and read and
write for traffic. The channel queue sets the effective backlog. Pathname
sockets and datagram sockets are unsupported.

select uses the same event-driven waits as poll. FD_SETSIZE is 128 with at
most 64 wait items per call, including terminal control when needed.
Timeouts round up to milliseconds. posix_spawnp searches the caller's PATH
and accepts the same file actions as posix_spawn.

Install with `sdk/install aarch64 --cxx` or substitute `x86_64`.
The installed toolchain includes a Meson cross file for Meson 1.3 or newer
and a wrapper for generated Autoconf configure scripts. For example,

```sh
sdk="$PWD/target/sdk/aarch64"
meson setup build-guest source --cross-file "$sdk/yarix.ini"
ninja -C build-guest
mkdir -p build-autotools
(cd build-autotools && "$sdk/bin/yarix-configure" ../other-source/configure)
```

Use YARIX_PKG_CONFIG_PATH for target .pc directories and YARIX_PKGCONF
for the host pkgconf executable. The wrapper sets the build and host
triples, compiler and archive tools. Pass custom flags as YARIX_CFLAGS,
YARIX_CPPFLAGS, YARIX_CXXFLAGS, YARIX_LDFLAGS and YARIX_LIBS.
Cross builds still need project-specific checks for unavailable APIs.
See the [Git and nano build](../ports/unix/README.md) and
[measurements](phase10-6-performance.md).

## Phases 11.1 and 11.2

The installed SDK and C driver select the extended stat layout through
`__YARIX_STAT_V2`. New entry points preserve the old stat prefix and avoid
writing extra fields into a prebuilt caller's smaller buffer. Rebuild all
objects that exchange a stat structure together.

- stat, fstat and lstat report owner, group, link count, allocation in
  512-byte units, a 4096-byte preferred block size, creation time and
  nanosecond modification time. YarixFS currently has no separate access
  or inode-change clock. atime mirrors mtime and ctime uses the later of
  creation and modification. futimens writes mtime only and requires a
  writable descriptor. It accepts UTIME_NOW and UTIME_OMIT.
- open with O_CREAT and mkdir apply the requested low nine bits and
  process umask during creation. chmod, fchmod and chown use filesystem
  permission checks. Pass -1 to chown to preserve an owner or group.
  access checks the primary group. Supplementary-group checks still
  depend on the actual filesystem operation.
- link, symlink, readlink and lstat use the volume-local storage interface
  on /data. File symlinks may dangle. Directory symlinks, paths escaping
  the volume, reserved paths and tab-delimited source names are unsupported.
  Restricted processes may be denied the storage interface. readlink
  returns the copied byte count without adding a terminator.
- flock supports shared and exclusive whole-file locks on data files.
  Duplicates share the open file description. The last close releases
  ownership. Request LOCK_NB for EAGAIN on contention. Blocking requests
  sleep until the conflicting lock is released. Byte-range locks are not implemented.
- rewinddir resets the kernel position and discards buffered directory
  entries. mkstemps preserves the specified suffix.
- The optional runtime built by `sdk/install aarch64 --cxx` includes musl
  Unicode classification, case conversion, UTF-8 conversion and display
  widths. Substitute x86_64 for Intel/AMD. Native C ports can use
  `-idirafter "$sdk/cxx/musl-headers/include"` and link
  `-lc -lqt_c -lpthread`. These are static archives. Only referenced
  objects are linked. C.UTF-8 provides bytewise collation.

See [native applications and test commands](../ports/unix/README.md)
and [measurements](phase11-2-performance.md).

## Bundled Git and Midnight Commander tools

The [workbench guide](../ports/workbench/README.md) covers both architectures,
local Git workflows, terminal controls and transport limits. This uses the
LinuxRun ABI separately from the static SDK.
