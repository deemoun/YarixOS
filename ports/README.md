# Native application ports

`cargo build --locked -p dn --target aarch64-unknown-none` cross-compiles the
application and its dependencies. The regular YarixOS image build uses that
same guest binary for `/bin/dn`. Cargo fetches the locked unicode-width
release on first build. The two ported libraries are source dependencies in
this tree, so building them requires no Git checkout or host installation of DN.

| Local package | Published source | Modules used by the guest |
|---|---|---|
| directory-navigator | crates.io 1.1.21 | Terminal layout, panel geometry and the Tetris engine. The event loop supplies monotonic time. |
| turbo-vision | crates.io 4.2.0 | DrawBuffer, cells, colors and list-viewer state. The guest transport emits the cells to its terminal. |

The guest entry point is in `user/dn`. Upstream's complete App, View hierarchy,
Crossterm transport, plugins and host services are outside these guest builds.
For a version update, compare the selected modules against the new published
source and run the upstream layout and drawing tests with
`cargo test --locked -p directory-navigator -p turbo-vision --lib`.

## awk

The image installs a native ARM64 `/bin/awk`. Its parser, interpreter, formatter and
regular expression engine come from eawk 0.1.1, revision
`5f28fc86b3ce398a0a70d07c3c77b84ed4600ba5`. The YarixOS port uses `core`, `alloc`,
ordered maps and the native stream and file APIs. Selected double-precision routines
come from rust-lang/libm at `libm-v0.2.8`. Source and licenses are under `ports/eawk`.

Use `awk -F, -v limit=10 '$2 > limit { print $1 }' data.csv`, `awk -f report.awk`,
or a script starting with `#!/bin/awk -f`. The port accepts stdin, multiple data
files, and variable assignments between files. `system(cmd)` runs `/bin/sh -c` with the inherited streams and returns its exit status.
`cmd | getline x` reads successive records from the same child, using `RS`.
`print x | cmd` and `printf fmt, x | cmd` write to a child's stdin.
Use `close(cmd)` to close the pipe, wait for the command and retrieve its status.
Using the same command string after closing it starts a new child.
Programs and records are processed as UTF-8 text.

## xxd

The system image includes `/bin/xxd`, built from Jürgen Weigert's
[xxd.c from Vim v9.1.0000](https://github.com/vim/vim/blob/v9.1.0000/src/xxd/xxd.c).
The upstream source and its licensing notice are in `ports/xxd/xxd.c`.
The C SDK supplies the runtime. Its formatting backend is Charles Nicholson's
[nanoprintf v0.5.4](https://github.com/charlesnicholson/nanoprintf/tree/v0.5.4),
with the license included in the vendored header.

In the guest, run `xxd -l 64 /shared/app.apk` to inspect a file header.
Use `xxd -R never input dump.hex` for a color-free dump and
`xxd -r dump.hex output.bin` to restore it. Upstream reverse mode can
patch an existing output file; use a new output name for a fresh copy.

## Links 2

The ARM64 terminal browser uses the HTML parser, table engine, character conversion,
URL resolution and text formatter from Links 2.25. The source snapshot is
[deepin-community/links2 at 28cf054](https://github.com/deepin-community/links2/tree/28cf054c65019a45897bc8c69a3df9c14b90b0db).
The upstream license is in `ports/links/upstream/COPYING`. The port removes network
prefetch, protocol dispatch and interactive form callbacks from the formatter.
`render_support.c` contains selected helpers from http.c, view.c, error.c and terminal.c.

The YarixOS frontend supplies local files, HTTP/HTTPS, keyboard navigation and history.
It sends each document to a fresh `/bin/links-render` process. The formatter emits UTF-8
text and numbered destinations. Forms are display-only. Upstream menus, bookmarks,
downloads, cookies and graphics mode are outside this port.

## DOSBox Pure

Both native guest images include DOSBox Pure 1.0-preview8. Open the DOSBox Pure
desktop icon or run `dosbox` in Terminal. The prompt starts in the directory
containing the DOS examples. Type `COLOR.COM` to display a red screen and press
a key to turn it green. Press another key to return. In Files, double-click a
DOS COM, EXE or BAT file to start it in its own window. From Terminal, use
`dosbox /examples/dos/RUN.BAT`. This frontend supports keyboard, mouse and
software VGA output. Audio output is currently silent.

Build ARM64 with `cargo xtask build --release` and native x86-64 with
`./build-x86.sh --native`. Both cross-compile the interpreter into a guest ELF.
The build needs Clang and LLVM libc++ headers. Set `YARIX_LIBCXX_HEADERS` if
they are outside the default SDK location. The vendored DOSBox Pure source
archive comes from Codeberg revision `34362414999c5cf55e1481d93c3332d460df539d`
with SHA-256 `04a2259a841531c2b8b8712bafc795da369005d960a90d12396f9fe8a3634c93`.

**Player** embeds libmpv with native window and audio output on ARM64 and x86-64. The guest ships a local MP4 example. See [the player port](mpv/README.md) for its source build, controls and guest tests.

## Retro 3D

[small3dlib and Vibe Racer](small3dlib/README.md) provide a fixed-point 3D
renderer and native C window loop for ARM64 and x86-64. Run `viberacer` or
choose **Vibe Racer** in the launcher.
