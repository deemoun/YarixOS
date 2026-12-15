# W16Run Phase 7 — Multiple documents, file drops and versions

## File Manager

Run `w16run --probe /shared/WINFILE.EXE` with a local English 3.11 copy.
The executable supplies its frame and menu resources. A read-only YarixOS
browser handles directory access, pane arrangement and the Properties display.
The root of C: is the folder containing the executable. Each of up to four
panes tracks its own directory, sort order, selection and scroll position.
Directory scans run in the background and stop at 2,048 entries.

| Action | Shortcut |
| --- | --- |
| New pane in the same directory | Ctrl+N |
| Switch to next or previous pane | Ctrl+F6 or Ctrl+Shift+F6 |
| Close the active pane while keeping one open | Ctrl+F4 |
| Cascade or tile vertically | Shift+F5 or Shift+F4 |
| Tile horizontally | Window → Tile Horizontally |
| Open selection or go up | Enter or Backspace |
| Refresh active directory | F5 |
| Show properties, then dismiss | Alt+Enter, then Enter |

Enter, double-click and File → Open use the active pane. NE executables
open in W16Run. Other files use their YarixOS handler. Opening a file
launches a separate application with its own permissions.

The guest MDI client handles child creation callbacks, focus, hit testing,
activation, cycling, maximize, restore, cascade, tile and destruction.
DOS FindFirst and FindNext use a single search cursor over private 8.3 entries.
The guest cannot enumerate the host directory through these calls. Icon
arrangement, full window-menu merging and complete MDI notification sequences
remain open. Program Manager still uses its existing shortcut group.

## Dragging a file from Files

Drag a small text file onto the original Notepad. An application must opt in
via DragAcceptFiles. The host reads one file in the background, up to 65,535
bytes, into a task-private C: file such as DROP0001.TXT. DragQueryFile returns
that alias. DragQueryPoint uses the last guest pointer position because the
desktop drop event carries only a path. DragFinish releases the handle.
The copy remains available under the private drive's 16-file and 3 MiB
limits. Save As to a native file to keep edits. Closing the task discards
private files. Multi-file drops and direct links to original files are outside
this phase.

## Version information

The VER handlers support GetFileVersionInfoSize, GetFileVersionInfo,
VerQueryValue and a small VerLanguageName table. Queries cover the loaded
image and private NE files with ANSI version blocks. File Manager reads the
selected EXE or DLL independently, up to 4 MiB, without running it. PE
version resources and arbitrary native guest paths are unsupported.

At the end of Phase 7, the import scan measured 163 distinct unresolved
system imports across 20 local applications, down from 171. Eight new table
entries account for the difference. A mapped entry can have partial behavior.

## Compatibility version and input

GetVersion and ShellAbout report guest compatibility version 3.11. This
is independent of an individual file’s version shown in Properties.
The canvas takes keyboard focus on click. Mouse messages include the
pointer position in MSG.pt for controls that track a press through release.

## Checks

The opt-in tests require locally supplied binaries in Shared. Build the ARM64
debug image and native x86-64 ISO sequentially. The guest tests use disposable disks.

```sh
cargo test -p yarixos-w16 --tests -- --include-ignored
cargo xtask build
./build-x86.sh --native --both
for arch in aarch64 x86_64; do
    python3 xtask/tests/w16_editing.py --arch "$arch"
    python3 xtask/tests/w16_mdi.py --arch "$arch"
    python3 xtask/tests/w16_drop.py "$arch"
    python3 xtask/tests/w16_progman.py --arch "$arch"
    python3 xtask/tests/w16_shared.py --arch "$arch" --documents
done
cargo xtask test
```
