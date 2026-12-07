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
