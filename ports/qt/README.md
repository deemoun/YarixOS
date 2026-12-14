# Raster windows for Qt ports

Native C and C++ applications can build with the `window` feature of the C SDK.
For example, from the repository root:

```sh
YARIX_C_FEATURES=window sdk/c/cc sdk/c/tests/window.c -o target/window-test-arm64
```

The example opens a compositor window, consumes its initial size, submits a
two-color image, waits for its presentation acknowledgment, and exits. Run the
result in the ARM64 guest. Each window owns its compositor connection. Service
each window on its owning thread. Use nonblocking event reads when integrating
with a toolkit dispatcher.

`rasterwindow.h` wraps that interface for Qt images. It expects a complete
RGB32 or premultiplied ARGB32 backing store sized to the current content area.
The stride comes from the image and may include row padding. Keep the latest
dirty image until presentation succeeds. Frame acknowledgment permits another
commit.

## Native shared Qt runtime

With both [FocusWriter](../focuswriter/README.md) and FeatherPad built for the
target, the ARM64 and x86_64 image builders automatically package two small
executables plus `/lib/libyarixqt.so.1`. Each application still has its own
process, manifest, resources, settings and writable memory. Both use the same
read-only code pages. There is no helper service. A single-editor build keeps
its standalone binary. Set `YARIX_STATIC_QT=1` on an image build for the
standalone versions of both editors. Recovery commands remain static.

Build each port as usual first. Keep the unstripped binaries and Ninja build
trees together. The final image step uses the same Clang, LLD, Ninja and Qt
archives that built the ports, plus Python 3. Rebuild both ports before
packaging after a Qt SDK upgrade. A shared client needs its matching runtime
and cannot be copied independently to an older system image.

See [the native link ABI and benchmark](shared/README.md) for details.

## FocusWriter 1.8.11

The optional [FocusWriter port](../focuswriter/README.md) uses the same native Qt
and Hunspell builds as FeatherPad. It adds formatted document editing to Files.

## FeatherPad 1.6.4

The upstream source in Shared uses Qt 6.5 or later with Core, Gui, Widgets,
Svg, PrintSupport and DBus, and Hunspell 1.6 or later. Its CMake build supports
`-DWITHOUT_X11=ON`. The static YarixOS platform plugin presents Qt raster windows through the native
compositor. Keyboard, pointer, focus and redraw events use a pollable native
descriptor. The platform draws menus, nested popups and tooltips over their
owning window. Qt sizes menus to the available content area and scrolls long
lists. This port runs as a native YarixOS executable. Qt windows follow the
compositor appearance live, including Classic menus and beveled controls.

Once the Qt Base, SVG and Hunspell builds are staged, run
`ports/featherpad/build.sh aarch64` or `ports/featherpad/build.sh x86_64`.
The image builder installs the matching executable as
`/Applications/FeatherPad.app/bin/featherpad` when present. Run
`python3 xtask/tests/featherpad_guest.py aarch64` or substitute `x86_64`
to verify two edit/save cycles in fresh instances and exercise all five menu
headings, a submenu, Select All, Save and Quit on an isolated data disk.

## Cross-build bootstrap

`ports/qt/fetch-sources.sh` fetches and checks the Qt Base and SVG 6.8.3
archives, Hunspell 1.7.2 and musl 1.2.5. Apply the checked-in
`qtbase-6.8.3.patch` to the Qt Base source with `patch -p1`. Copy `ports/qt/mkspecs/yarix-clang` into the
extracted Qt Base `mkspecs` directory. Run `ports/qt/prepare-sdk.sh` to build
the target startup code and SDK objects. Set `YARIX_CXX_HEADERS` to the
libc++ v1 headers before preparing and configuring the SDK. The current
SDK provides pthread creation, self-identification, join, detach and thread-specific
keys with teardown callbacks. The thread test in this directory checks worker
identity, return values and repeated destructor calls. Qt Base now generates
its build files for both targets. The guest runtime test in `libc-test.c` covers floating-point parsing,
formatted input and output, UTF-8 conversion, nonblocking pipes and replacing
a file via a flushed temporary file. It checks the reopened file byte for byte.
Both architectures build the static QtCore archive. The YarixOS QProcess
backend starts native children through spawn file actions and uses a pollable
child descriptor for exit notification. The runtime probe checks descriptor
readiness and collects the child's status in the guest.

After preparing the SDK, run `ports/qt/build-cxx-runtime.sh` with the same
`YARIX_ARCH` to build the LLVM C++ runtime and DWARF unwinder. Configure the
application in a fresh CMake build directory so it picks up the startup object
and linker script. The script builds the C++ facilities used by this port.
Build Qt and its plugins with emulated TLS throughout. An older CMake cache can retain native TLS flags and produce an executable that faults during QThread initialization.

Configure Qt Base with Ninja,
`--toolchain ports/qt/toolchain.cmake` (use the absolute path),
`-DBUILD_SHARED_LIBS=OFF`, `-DFEATURE_xcb=OFF`, `-DINPUT_opengl=no`, `-DFEATURE_opengl=OFF`, and
`-DQT_HOST_PATH=<matching Qt build tools>`. Use separate build directories
for the two guest architectures. Set `YARIX_ARCH=x86_64` for the x86 build
and use the same Rust target and flags as the x86 image builder. Qt's
architecture probe builds into `config.tests/arch/architecture_test` in each
build directory. It is an ordinary YarixOS executable.
