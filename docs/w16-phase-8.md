# W16Run Phase 8 — Core API coverage

The [import inventory](w16-imports.md) covers 20 original English 3.11
applications and three companion libraries. The 80 new dispatch entries
cover every previously unresolved static reference to USER, GDI and KERNEL
in that set. Across all system modules the count fell from 163 to 83.
Nine applications have no remaining unresolved system imports in this scan.
Other binaries, runtime symbol lookups and untested paths can still fail.

## USER (54)

- Window and input handling includes child hit testing, scroll ranges, child
  layout during scrolling, invalidation, message timestamps, keyboard state,
  a task-local message filter and a caption indicator for FlashWindow.
  Invalidation can repaint the entire target. DragObject attempts a synchronous
  query and drop at the current pointer within the guest.
- Both indirect dialog entry points use the resource parser and guest
  callbacks. Directory controls list session-private DOS entries and return
  the selected item. Tab traversal honors enabled, visible tab stops.
- Menu creation and lookup share the existing menu store. HiliteMenuItem
  updates menu flags. TrackPopupMenu offers up to 16 enabled leaf commands
  through a modal chooser. Exact screen placement and nested popups remain
  open. Clipboard formats and the viewer chain are private to a task.
- GrayString and TabbedTextOut use the display font metrics. The icon paths
  handle the existing 32 × 32, four-bit resource format. The undocumented
  internal icon header and dump layouts have only synthetic test coverage.
- Serial calls implement a bounded diagnostic loopback named LOOP:. COM
  names report an unavailable device. No serial hardware is opened. WNet
  handles local directory queries and error text, and reports unsupported
  operations for network connections and network dialogs. These responses
  count as resolved imports. They provide no network redirector.

## GDI (14)

- CreateBitmapIndirect uses the existing bitmap allocator. LineDDA invokes
  a guest callback for each point before the endpoint, up to 8,192 points.
  Character ABC widths use the fixed advance with zero side bearings.
  Escape supports display queries only. Printer output remains unavailable.
- Polygon regions support alternate and winding fills. CombineRgn supports
  intersection, union, XOR, difference and copy. RectVisible checks the
  selected spans, including holes. Some drawing operations still use the
  bounding box. Complexity and memory limits apply.
- A task holds at most 16 metafiles. The parser bounds-checks word counts,
  the object table and the end record. Copies stay in memory or on the
  private DOS drive. Enumeration calls guest code with a guest buffer.
  Playback handles move, line, rectangle, text, alignment, colors and
  background mode. Unsupported records return failure.

## KERNEL (12)

- Local handle lookup, arena shrinking, instance data, resource allocation
  and Throw use the current guest memory model. Swap sizing is a hint.
- Selector aliases share backing data. LongPtrAdd adjusts an alias within
  its segment. GlobalDOSAlloc returns a selector and a virtual paragraph
  address. These addresses never refer to host RAM or a real-mode driver.
- WinExec parses a quoted or unquoted program name and uses the same
  host approval policy as ShellExecute. The desktop accepts only an
  approved sibling application without arguments.

## Dispatch reference

The dispatcher uses the guest Pascal argument order. Procedures that return
a long value use DX:AX. Signature references include Wine’s
[USER](https://raw.githubusercontent.com/wine-mirror/wine/master/dlls/user.exe16/user.exe16.spec),
[KERNEL](https://raw.githubusercontent.com/wine-mirror/wine/master/dlls/krnl386.exe16/krnl386.exe16.spec)
and [GDI](https://goma.googlesource.com/wine/+/refs/tags/wine-1.9.6/dlls/gdi.exe16/gdi.exe16.spec)
export specifications. Program Manager provided call-site evidence for
the undocumented USER ordinal 372. Its precise data format remains unverified.

| Module | Surface | Ordinals |
| --- | --- | --- |
| USER | Input, windows and scrolling | 30, 65, 105, 120, 123, 126, 222, 223, 319, 462, 464 |
| USER | Dialogs and directory lists | 99, 100, 218, 219, 228, 277 |
| USER | Clipboard | 146, 147, 149 |
| USER | Menus and text | 151, 161, 162, 185, 196, 416 |
| USER | Icons | 368, 372, 456, 459 |
| USER | Serial port interface | 200–205, 207, 208, 210, 211, 214, 215 |
| USER | Network provider interface | 499, 515, 517, 518, 523, 525–527, 529–532 |
| GDI | Device, drawing, regions and font metrics | 38, 47, 49, 63, 100, 104, 307, 345 |
| GDI | Metafiles | 123, 127, 151, 160, 175, 176 |
| KERNEL | Task, heap, resource and selector functions | 11, 54, 56, 106, 121, 166, 168, 175, 176, 180, 184, 185 |

## Reproduction

Use locally supplied files in Shared. The normal unit suite uses generated
fixtures. The additional tests require the local sample set.

```sh
cargo test -p yarixos-w16 --lib phase8
cargo test -p yarixos-w16 --tests -- --include-ignored
cargo run -q -p yarixos-w16 --example check -- Shared/*.EXE Shared/*.DLL
cargo xtask build
./build-x86.sh --native --both
for arch in aarch64 x86_64; do
    python3 xtask/tests/w16_shared.py --arch "$arch" --documents
    python3 xtask/tests/w16_progman.py --arch "$arch"
    python3 xtask/tests/w16_mdi.py --arch "$arch"
    python3 xtask/tests/w16_editing.py --arch "$arch"
done
cargo xtask test
```

The optional check example's --probe host stops at dialogs. Use the
interaction tests or the desktop to verify those applications. The
core_import_inventory test fails if any of the three modules has a new
unresolved static reference in the sample set.
