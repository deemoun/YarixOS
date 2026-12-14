# osFree Notepad for W16Run

This reduced source port uses [osFree Notepad](https://github.com/osfree-project/notepad/tree/42ba3af9a2b00d3fcdab8a15c58eed350f9831f9)
at revision 42ba3af9a2b00d3fcdab8a15c58eed350f9831f9. The upstream directory
preserves the relevant original files, copyright notices and license.
The adapted editor is distributed under LGPL-2.1-or-later, without warranty.
See upstream/LICENSE. The accompanying notepad-source.zip includes the build sources.

## Changes for YarixOS, 2026-12-14

build.py selects WinMain, class registration, window and command handling,
caption, New and close logic from the original C. It filters the English menu
and shortcuts, drops unsupported handlers and keeps the editor open when a
save is cancelled. files.c implements file selection and I/O. port.h supplies
the subset of the API used here. Printing, font selection, word wrap settings,
help and command-line document loading are omitted.

From the repository or extracted archive root, run
`python3 ports/osfree-notepad/build.py` with Clang on PATH. The image build
uses the checked-in assets/examples/w16/notepad.exe directly.
Clang's MSP430 data layout provides 16-bit pointers for the intermediate
representation. lower.py translates this specific unoptimized IR subset to
8086 instructions with static local slots and imported calls. It assumes
nonrecursive functions and may need adjustment for other Clang versions.
The output is an x86 NE program. W16Run supplies the edit control and dialogs.

Launch `w16run /examples/w16/notepad.exe`. Use Ctrl+N, Ctrl+O, Ctrl+S and
Alt+F4. Confirm replacement in the native picker to overwrite an existing file.
The guest sees NOTE.TXT for the selected file. Limit documents to 30,000
bytes of UTF-8 text including CRLF line breaks.

In the full repository run `cargo test -p yarixos-w16`. After building the
ARM and native PC images run `python3 xtask/tests/janus_editor.py` and
`python3 xtask/tests/janus_editor.py x86_64` for the desktop checks.
