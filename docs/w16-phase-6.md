# W16Run Phase 6 — Editing and reliable interaction

## Implementation and verification

The [import inventory](w16-imports.md) covers 20 EXEs and three DLLs. Dispatch entries rose from 411 to 460. Distinct unresolved system imports fell from 214 to 171 after excluding companion exports. Write dropped from 53 to 35. Some handlers implement a subset of the API, so these counts cannot establish a compatibility percentage.

- **6.1** Ordered host tests exercise original binaries with scripted input and dialog responses. Failures include recent calls and guest addresses. The earlier cancel-only sweep remains in the suite.
- **6.2–6.3** ARM64 and native x86-64 QEMU tests exercise multiline editing, cursor movement, backspace, repaint, discard and a two-way plain-text clipboard exchange between separate Notepad and Write tasks. The destination pastes twice after the source closes and saves the result for comparison. ARM64 also exercises minimize, restore and maximize. Dirty tracking repaints whole windows and the system caret is solid. Native WRI persistence remains open.
- **6.4** Host tests check colored drawing, fill, rectangular bitmap copy and paste, and coordinate mapping at 100%, 150% and 200%. The ARM64 resize test runs at 100%. Bitmap transfer is task-local. DIB handling covers bottom-up uncompressed 1, 4, 8 and 24 bit images with limited raster operations and grayscale indexed readback.
- **6.5** Host tests cover repeated actions in Terminal, Cardfile and Packager and accepting and canceling Paintbrush font selection. The three faces use approximate rendering. Terminal Dial and Hangup and Packager Command Line and Object remain disabled. Serial devices, OLE transfers, metafile recording and exhaustive nested dialog coverage remain open.
- **6.6** Original Notepad, the shared document checks and the editing scenario ran on both architectures. The pointer, maximized Paintbrush and workspace checks ran on ARM64. The standard test runner could not start its host HTTP server in this environment. The offline suite passed 302/302. Network checks remain unverified.

The following acceptance criteria describe the full scope, including checks still open above.

## Work order

### 6.1 — Reproduce and classify failures (P0)

- Extend the host harness with ordered input, dialog choices and assertions on guest results, changed pixels, messages, exit status and remaining task state. Record the last bounded sequence of calls and messages on failure, with CS and IP. Keep document text out of logs.
- Distinguish missing imports, companion exports, failed dynamic lookups, explicit unsupported returns, instruction limits and address errors. Include the original ordinal when resolving by name.
- Start with Write typing, Paintbrush tool switching and repeated menu use in Terminal, Cardfile and Packager. Keep a failing test for each reproduced defect.

**Pass when** a single command reproduces each selected failure and reports the first unexpected event. The original cancel-only suite must still pass.

### 6.2 — Write input and repaint (P0)

- Trace focus, WM_KEYDOWN, WM_CHAR, TranslateMessage, DispatchMessage, invalidation, BeginPaint and text output in order. Check whether the guest consumes characters before adding new APIs. Avoid duplicate character generation.
- Implement the calls confirmed by traces first. Candidates include GetClassName, EnumChildWindows, InSendMessage, UnionRect, ScrollDC, GetTextFace and the local atom APIs. Verify movable handles and selection across allocation growth. Track dirty regions per window.
- Add CreateCaret, DestroyCaret, SetCaretPos, ShowCaret and HideCaret for apps using the system caret. Drive blinking with deadlines and preserve the underlying pixels.

**Pass when** original Write displays two lines, handles backspace and cursor movement, retains text after minimize, restore and maximize, and closes through the unsaved-changes prompt. Verify with screenshots and guest state. Native WRI persistence is a separate milestone.

### 6.3 — Shared clipboard (P0)

- Complete OpenClipboard, CloseClipboard, EnumClipboardFormats, IsClipboardFormatAvailable and GetClipboardOwner. Add EmptyClipboard, SetClipboardData and GetClipboardData. Test ownership transfer, locking, invalid handles, format enumeration and cleanup on task exit.
- Start with CF_TEXT, bounded NUL termination, CRLF and encoding conversion. Use the desktop clipboard bridge and task-private handles. Add bitmap exchange only after the DIB path is tested.

**Pass when** Write and Notepad exchange text in both directions across separate processes, repeat paste after closing the source and handle an empty clipboard without losing the selection.

### 6.4 — Paintbrush and window drawing (P1)

- Implement Ellipse, Polyline, ExtFloodFill and the palette selection and realization path. Follow with GetDIBits, SetDIBits and StretchDIBits. Test row padding, bottom-up order, clipping, palette indices and bounded allocation.
- Exercise GetCapture, GetMessagePos, DrawFocusRect, ScrollWindow and DrawIcon. Verify pointer mapping at 100%, 150% and 200% desktop scale, including drags across letterbox margins.

**Pass when** a colored ellipse, a freehand stroke and a fill survive repeated resizes, cover and uncover, and copy and paste within Paintbrush. Compare the guest image before and after repaint.

### 6.5 — Menus and dialogs (P1)

- Run sequences in the same guest. Confirm and cancel font selection, open and close nested dialogs, toggle menu items, reopen menus and check keyboard accelerators. Replace the ChooseFont placeholder with a bounded list of available faces.
- Test the four disabled Terminal and Packager commands separately. Enable each only with working behavior or a recoverable unavailable-service result. Keep unsupported serial and OLE actions explicit.
- Handle FatalExit and FatalAppExit as guest termination with diagnostics. Never resume execution after a fatal exit or guess unknown argument counts.

**Pass when** enabled test sequences return to a usable frame or intentionally exit. Assert that no unsupported call or instruction limit terminates the selected sequences. Verify a subsequent edit after each canceled dialog.

### 6.6 — Regression gate (P1)

Run the host suite and the existing QEMU checks below, plus the new Write and clipboard scenarios. Use disposable guest disks and locally supplied binaries. Verify the principal workflows on ARM64 and native x86-64. Record any skipped architecture or network checks.

```sh
cargo test -p yarixos-w16 --tests -- --include-ignored
cargo xtask test
# Offline fallback when the host cannot listen for HTTP
cargo xtask test --no-net
cargo xtask build
./build-x86.sh --native --both
python3 xtask/tests/w16_editing.py
python3 xtask/tests/w16_editing.py --arch x86_64
python3 xtask/tests/w16_original.py Shared/NOTEPAD.EXE --arch x86_64
python3 xtask/tests/w16_shared.py --documents --arch x86_64
python3 xtask/tests/w16_original.py Shared/NOTEPAD.EXE
python3 xtask/tests/w16_original.py Shared/NOTEPAD.EXE --pointer
python3 xtask/tests/w16_maximized.py
python3 xtask/tests/w16_workspace.py
python3 xtask/tests/w16_shared.py --documents
```

## Later phases

Prioritize native MDI navigation, shell file drops and version queries after editing. Keep OLE embedding, network DDE, serial devices, extended multimedia and printing as separate projects. Measure progress by completed workflows alongside changes in the static inventory.
