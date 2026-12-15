# YarixOS

YarixOS is an experimental desktop OS written in Rust. It has its own kernel,
filesystem and window manager, and it can run software built for **Windows 3.x,
Linux and DOS** alongside native apps.

Open Paintbrush, type in Notepad and switch to FeatherPad using the same taskbar.
The screenshot below shows all three running together on the ARM64 desktop in QEMU.

[Build and run](#build-and-run) · [Prebuilt image](#run-a-prebuilt-image) · [Compatibility](#what-runs-today) · [Inside YarixOS](#what-is-inside) · [Limits](#limits)

![Paintbrush, Solitaire, Program Manager, Notepad and FeatherPad running together on YarixOS](docs/screenshots/w16run-desktop.png)

| LinuxRun | DOSBox Pure |
| --- | --- |
| [![Midnight Commander and htop in YarixOS terminals](docs/screenshots/linuxrun-terminal.png)](docs/screenshots/linuxrun-terminal.png) | [![Disney’s Aladdin running in DOSBox Pure on YarixOS](docs/screenshots/dosbox-aladdin.png)](docs/screenshots/dosbox-aladdin.png) |
| Browse files with Midnight Commander and monitor processes with htop. | Play DOS games such as Disney’s Aladdin from the YarixOS desktop. |

## What runs today

**[W16Run](#w16run)** runs selected 16-bit Windows applications in their own
desktop windows. It interprets x86 code and translates calls for windows,
drawing and files into YarixOS operations. In [Word 6.0](#microsoft-word-60),
you can dismiss the startup tip and type a document using Word’s original
toolbars. Formatting and saving still need testing.

**[LinuxRun](#linuxrun)** runs compatible Linux binaries for the guest CPU.
You can open Bash, manage files with Directory Navigator or Midnight Commander,
and inspect processes with htop. Support depends on which Linux system calls
and libraries a program needs.

**[DOSBox Pure](#dosbox-pure)** emulates a DOS PC inside a YarixOS window.
It handles the game’s graphics, keyboard and sound. Copy your own programs
to `/data/DosSoftware` to keep them between sessions.

### Try all three

After booting YarixOS, open **Terminal**. These examples use files included
in the system image. Bring your own copies of commercial applications and games.

| Run in YarixOS | What to expect |
| --- | --- |
| `w16run /examples/w16/hello.exe` | A 16-bit program opens a message box. Click **OK** to close it. |
| `linuxrun /linux/bin/sh -c "echo hello"` | A Linux shell prints `hello` and exits. |
| `dosbox /examples/dos/TONE.COM` | A DOS program plays a 440 Hz tone. Press any key to stop it. |

### Native desktop

[Explore the desktop](docs/screenshots/desktop.png), [inspect an Android APK](#inspect-and-compare-android-apks)
or [write a desktop app](#write-a-desktop-app). Native apps use the YarixOS SDK.
The system stores persistent files on [YarixFS](#yarixfs-integrity-and-recovery) under `/data`.

YarixOS is Dmitry Yarygin’s personal fork of vibeOS. ARM64 on QEMU is the
main development target. See also the [x86-64 desktop](#x86-64-live-desktop)
and [Raspberry Pi Zero 2 W](#raspberry-pi-zero-2-w) builds.

## Working across desktops

Four marks under the launcher show the current workspace. Each workspace has
its own taskbar list and Alt+Tab order. Applications keep running when hidden.

| Shortcut | Action |
| --- | --- |
| Super + N | Open Notification Center |
| Ctrl + Shift + Esc | Open System Monitor on the Processes tab |
| Super + Left / Right | Tile on either side |
| Super + Shift + Up / Down | Use the top or bottom quarter on that side |
| Super + Up / Down | Maximize or restore. Down minimizes a normal window |
| Super + Ctrl + Left / Right | Cycle through four workspaces |
| Super + Ctrl + Shift + Left / Right | Move the focused window and its dialogs to the adjacent workspace and follow them |

You can also drag a title bar to a corner. In Files, drag one file onto
Editor to open it. Editor asks about unsaved changes first. Compatible
LinuxRun Qt and W16Run windows can also accept single-file drops.

Native apps, LinuxRun Qt clients and supported W16Run editors exchange
plain text up to 4,000 UTF-8 bytes. Rich formatting stays inside the guest.
In Files, right-click a document to open it once with another app or save
Editor or Browser as the default for text of that extension. Choose
**Automatic** to remove the preference. The shared opener checks file
contents before applying these settings from `/data/home/.open-with`.

### Notifications and recovery

**Super + N** opens the Notifications tab in System Log. It shows app
launches, restores, crashes, stalls and memory warnings. Use **Failures only**
to narrow the list. **Dismiss all** clears the current live view while keeping
the underlying log. **Ctrl + Shift + Esc** opens the process manager.

On a persistent data volume, YarixOS periodically saves your active workspace
and one workspace per supported launcher app. Editor, Files, Counter, Widgets,
About, Settings and Calendar can reopen after a reboot. Editor can also
recover a draft. Window geometry, terminal sessions, additional instances
and arbitrary command arguments are omitted. Boot with `no-restore` to skip
loading a session.

If an app stops responding, you can wait or force it to close. After a crash,
Reopen is available for recognized launches. Three crashes of the same command
within a minute suppress that prompt's Reopen button. You can still start
the app manually. See the [desktop tests](docs/phase22-desktop.md).

## Build and run

Install Rust via rustup, Clang (for the C utilities), and QEMU (on macOS, `brew install qemu`). From the checkout,
run `./run.sh` to build the system image and open the desktop.
Rustup fetches the pinned toolchain and cross-compilation targets on first use.

```sh
./run.sh                   # boot to the desktop in a QEMU window
./run.sh --theme dark      # ... with the dark theme
./run.sh --theme soviet    # Soviet TV artwork, blue panels and a red star
./run.sh --share ~/APKs     # use this host folder as /shared
./run.sh --headless        # serial console only: a shell in your terminal
./run.sh --webui           # print the URL for the headless graphical desktop
./run.sh --ssh --ssh-key KEY.pub    # an ed25519 public key; then: ssh -p 2222 yarix@127.0.0.1
cargo xtask screenshot out.png    # boot headless and save the screen
```

The native desktop launchers `./run.sh`, `./run-img.sh` and `./run-x86.sh` use an absolute tablet so the pointer can leave the QEMU window. For games that need continuous turning, launch with `YARIX_GAME_MOUSE=1 ./run.sh` (or the equivalent image or x86 launcher).

For an interactive browser desktop, run `./run.sh --webui` and open the full URL printed after **YarixOS desktop**. QEMU runs headless in the foreground. The browser displays the guest and sends keyboard and pointer input. Closing the tab leaves the guest running, so you can reopen the same URL. Ctrl-C in the launch terminal stops the session. This mode uses Python 3 on the host and works without guest networking or a browser plugin.

The default listener uses a free loopback port. Use `./run.sh --webui 6080` for a fixed port, or add `--ssh` to use SSH alongside the desktop. For a future container, run `./run.sh --webui 6080 --webui-bind 0.0.0.0` inside it and publish `-p 127.0.0.1:6080:6080`. The URL fragment grants desktop control for that run.

Each desktop or headless run shares the checkout’s `Shared/` directory with the guest at
`/shared`. The launcher creates the empty directory on first use, and Git ignores its contents.
Open **Files → Locations → Shared** to browse it. Both sides read and write the same files,
including renames and deletions. Pass `--share DIR` to share an existing directory instead.
Relative paths are resolved from the directory where you invoke `run.sh`.

Options worth knowing: `--release`, `--smp N`, `--mem MB`, `--res 1920x1200`, `--scale 150`,
`--kbd fr`, `--uefi`, `--bus pci`. `cargo xtask` without arguments lists everything.

Run `./build-img.sh` to build and verify the ARM64 UEFI disk image at
`target/vibeos/release/vibeos.img`. Building the image does not require QEMU.
Use `./build-img.sh --data-mib 512` for a 512 MiB data partition.

The speaker slider on the bottom panel controls playback volume. Right-click it and
choose **Test Sound** to play three notes. Windowed QEMU uses CoreAudio on macOS and
PulseAudio on Linux. Set `YARIX_AUDIO_DRIVER` to another backend listed by
`qemu-system-aarch64 -audio driver=help`, or to `off` to boot without a sound card.

## Run a prebuilt image

Download `run-img.sh` and the matching `.img.gz` from the release assets into the same writable folder. The image already contains YarixOS and its apps.

| Host | Install QEMU and ARM64 UEFI firmware |
| --- | --- |
| macOS | Run `brew install qemu` in Terminal. |
| Debian, Ubuntu, or MX Linux | Run `sudo apt update && sudo apt install qemu-system-arm qemu-efi-aarch64 qemu-system-gui`. |
| Windows 11 | Run `wsl --install -d Ubuntu` in an administrator PowerShell and restart if prompted. In the Ubuntu terminal, use the Debian/Ubuntu command above. Run the launcher inside WSL 2 with WSLg for the graphical window. |

For other Linux distributions, install the packages providing `qemu-system-aarch64`, a graphical display backend, and ARM64 EDK2 firmware. [QEMU downloads and installation options](https://www.qemu.org/download/).

Open a terminal in the download folder. On Windows, a file in your Windows Downloads folder is accessible from Ubuntu under `/mnt/c/Users/<username>/Downloads`. Run the command with your downloaded filename:

```sh
sh run-img.sh YarixOS-v0.2.0-arm64-uefi.img.gz
```

On first launch the script expands the archive beside the download. Subsequent launches reuse the writable `.img` and keep your guest files and settings. You can also pass the `.img` directly. The guest sees the launcher's `Shared/` folder at `/shared`. To share another folder, append `--share "/path/to/folder"`. For a serial console, append `--headless`.

## x86-64 live desktop

Run `./build-x86.sh` to build the full native desktop at `target/x86-native/YarixOS-x86_64.iso` or
`./run-x86.sh` to build and boot it in QEMU. Use `--img` for a raw disk
or `./build-x86.sh --both` for both formats. The separate **Build x86-64
live media** GitHub Actions workflow runs manually.
See [native hardware and recovery](boot/x86-live/README.md#native-recovery-and-hardware-reports) for safe boot (S), diagnostics (D), crash logs, Ethernet and laptop controls.

The native QEMU launcher keeps a 512 MiB personal disk across boots and image rebuilds. Use `--data PATH` for a separate workspace or `--live-only` for a diskless boot.
Install Clang for the BIOS loader. Use `./run-x86.sh --bios` for SeaBIOS.
The BIOS and UEFI images share the ARM desktop application catalog. Use
`--standalone` for the older firmware desktop with the F3 hardware inspector.
Native x86-64 supports xHCI input and storage, a single external USB hub,
UAC1 speaker output, Intel HD Audio playback and short privileged input
captures. Battery readings update on a limited subset of ACPI firmware.
Hardware Inspector shows device IDs, driver bindings and battery time estimates
when firmware supplies a live rate. See the [laptop test checklist](boot/x86-live/README.md#laptop-hardware-checks)
and the [live boot guide](boot/x86-live/README.md).

## Raspberry Pi Zero 2 W

An experimental [Raspberry Pi Zero 2 W build](boards/pi-zero-2w/README.md) boots the desktop in QEMU with four cores, USB keyboard and mouse input, and SDHOST or SDHCI storage. The optional `--image --firmware DIR` build packages a FAT32 boot partition and a separate data partition. The experimental `--gadget` profile provides a USB shell and desktop preview through [Connect.html](boards/pi-zero-2w/Connect.html) on trusted hosts. QEMU `virt` remains the desktop target.

## LinuxRun

Open [Bash Terminal](#bash-terminal) from the launcher or type `dn` in
Terminal to start [Directory Navigator](#directory-navigator) in the current
directory. Both use your YarixOS account permissions.

To run another Linux executable, use `linuxrun /path/to/program` followed by
its arguments. Choose an ARM64 binary for the ARM64 guest or an x86-64 binary
for the x86-64 guest.

- `linuxrun --compat` checks the bundled programs.
- `linuxrun --missing` shows recent unsupported or denied calls.
- **Environment Debug** shows how LinuxRun and W16Run resolve paths and
  environment variables. Try `$HOME` and `%TEMP%` to compare them.

## DOSBox Pure

DOSBox Pure creates `/data/DosSoftware` on startup and mounts it as drive
`S:` when that letter is free. Copy DOS programs there, then type `S:` and
`DIR` at the DOS prompt. DOS programs can modify files in this folder.

DOSBox Pure sends its mixer output through the same guest audio device and volume
control. Run `dosbox /examples/dos/TONE.COM` for a 440 Hz PC speaker tone and
press a key to stop it. Native Rust apps can submit 48 kHz signed 16-bit stereo
frames through `yarixos_rt::audio::Playback`. C and C++ apps can include
`<yarix/audio.h>` and use `yarix_audio_open`, `yarix_audio_write` and
`yarix_audio_close`. Writes report how many frames fit in the playback queue.

In a DOS game's setup, choose **Sound Blaster 16** for effects (address 220h,
IRQ 7, DMA 1, high DMA 5) and **General MIDI / MPU-401** for music (port 330h).
DOSBox Pure synthesizes MIDI inside the guest using its AdLib/OPL instruments.
Both sources follow the YarixOS speaker volume. For the shareware DOOM guest
test, supply DOS `DOOM.EXE` and `DOOM1.WAD` in one directory and run
`python3 xtask/tests/dosbox_game_audio.py arm64 GAME_DIR OUTPUT_DIR`
or substitute `x86_64`. It records the game's first demo with music, effects,
both enabled, and both disabled.

## W16Run

W16Run is an experimental userspace layer for Windows 3.x binary compatibility.
Try the original 16-bit NE samples from a desktop terminal.

```sh
w16run --inspect /examples/w16/hello.exe
w16run /examples/w16/hello.exe
```

The first command loads and links the file without executing it. The second
calls USER.MessageBox and waits for OK. The chain.exe sample calls
KERNEL.lstrlen twice through chained relocations and returns 46.

### Total Commander 6.58

Open **tc16v658/INSTALL.EXE** in W16Run File Manager and confirm
installation. The adapter reads the companion INSTALL.INF and numbered
ZIP payloads, validates the NE entry point, then publishes a fresh directory.
It skips setup code and optional language packs. Existing installations
are reused. Only use trusted packages. This format covers a subset of installers.

    w16run --install /shared/tc16v658/INSTALL.EXE
    w16run /data/w16run/apps/TOTALCMD/TCMD16.EXE

Open **Environment Debug** (envdebug) for installed launchers, guest path
lookup and W16Run and LinuxRun environment defaults. Try %TEMP% or $HOME.
The installed program receives a read-only snapshot of package files and
private DOS storage. On clean exit, INI files and string registry values
are saved in the package's .settings file. Installed apps checkpoint private file changes
in .drive when they return to the main input loop and on clean exit (4 MiB per file, 8 MiB of file data in total).
Copies, moves and deletions affect that app's view only. TEMP is discarded.
Standalone programs without registration data run with temporary storage. Close the app before restarting.
The original Total Commander 6.58 executable supplies its own controls.
Guest owner-draw callbacks populate both file lists and the upper toolbar.
Icons for external programs require those executables in the private drive.
Double-click opens a folder, Backspace goes up and Tab switches panes.
F5 copies, F6 moves and F8 asks before deleting. Existing .workspace
archives are left untouched.

### Microsoft Word 6.0

To probe Word 6.0 from local 1.44 MB disk images, run
`python3 xtask/tests/w16_word.py --output Shared/WORD6` once, then
`w16run --probe /shared/WORD6/WINWORD.EXE` in the guest. This stages
the executable, seven DLLs and the original WINWORD6.RE_ registration
data as W16RUN.REG. For standalone launches, this optional sibling file
seeds the guest's class registry from legacy REGEDIT default string entries.
No keys are written to the host. Running the script without --output
uses a temporary directory and runs the Word startup regression.
Word opens Document1. Click OK or press Enter to dismiss the startup tip,
then click the document and type. The original toolbar bitmaps, ruler,
status bar and multiline text render in the ARM64 guest. Font rendering
uses substitute faces.

Try **Tools → Options** to switch tabs, then **File → Save As** to name a
test document. Quit Word cleanly and use **File → Open** after relaunch.
W16Run writes a private drive snapshot after a save. For standalone
apps with `W16RUN.REG`, the drive lives under `/data/w16run/standalone/`.
Its filename depends on the executable path and contents. Moving or
replacing the executable selects a different drive. Files stay off
`/shared`. Each drive holds up to 8 MiB with a 4 MiB limit per file.

For a quick editing check, select text with Ctrl+A and try Ctrl+B, Ctrl+I
and Ctrl+U. Copy with Ctrl+C, press End, paste with Ctrl+V and undo with
Ctrl+Z. Use **Table → Insert Table** and Tab between cells. The Word
regression checks text and formatting after three saves and a reopen.

Run one copy at a time and keep backups. After Ctrl+S, finish any Save As
prompt. When Word returns to its main input loop, W16Run atomically
replaces the private drive file and syncs it to disk. A later crash leaves
the last completed save available. Edits since that save can still be lost.
Alt+F4 opens Word's save prompt after edits. After copying, Word may also
ask to discard a large clipboard because metafile export is unavailable.
Use the wheel for line scrolling or Page Up and Page Down for longer jumps.
Within the same Word session, Paste reuses the guest clipboard when the
desktop text matches the last copy. Other apps receive only the first
4,000 UTF-8 bytes of plain text. A new copy with exactly the same preview
cannot be distinguished from the original. Printing, embedded objects
and complex layouts remain unverified.

The multipage test uses Word itself to format, copy and replace 950
numbered paragraphs. It checks the visible rows during wheel and keyboard
scrolling, saves a DOC, then reopens it in a fresh session and compares
the text. Run it with staged media using
`cargo test -p yarixos-w16 --test word multipage -- --ignored`.

Run the 14 menu commands and a save/reopen test with staged English media using
`cargo test -p yarixos-w16 --test word -- --ignored`. After `cargo xtask build`,
`python3 xtask/tests/w16_word_guest.py` uses the local disk images and a
disposable ARM64 guest to check typing, toggling the Borders toolbar,
repainting the font and zoom controls, and closing without saving. It also
saves a named document twice with Ctrl+S, adds an unsaved character and
stops the guest without closing Word. After a cold boot it checks that
both saved lines are intact and the extra character is absent.

W16Run displays NE icons, provides a 3.11 compatibility About dialog and
opens supported sibling HLP manuals as searchable text. Help macros,
hyperlinks and phrase compression are unsupported.
The last session to save wins. Run
**python3 xtask/tests/w16_install.py** with local 6.58 media after an ARM
debug build to test installation and offline relaunch.

Launch **osFree Notepad** from the desktop menu or run
`w16run /examples/w16/notepad.exe`. This [reduced source port](ports/osfree-notepad/README.md)
runs as a 16-bit NE executable. Use Ctrl+N, Ctrl+O, Ctrl+S and Alt+F4.
The native Save picker asks before replacing an existing file. The guest sees NOTE.TXT
for the selected document. Keep UTF-8 files under 30,001 bytes including CRLF.
The source and LGPL license are in `/examples/w16/notepad-source.zip`.

For a user-supplied Windows 3.x Notepad binary, check its imports first.
The report works without linking or executing the application. A mapped
entry means partial dispatch support, not full behavioral compatibility.

```sh
w16run --imports /data/NOTEPAD.EXE
w16run --probe /data/NOTEPAD.EXE
w16run /examples/w16/edit.exe
w16run --document /data/new.txt /examples/w16/document.exe
```

The last two commands run project test programs. They register
a class, create a frame and a multiline EDIT child from a guest callback,
then use the native text area and clipboard. Alt+F4 returns the edited text
to the guest. The document sample uses up to 383 bytes, including CRLF,
and returns the byte count on successful creation. Use a new path for each
save. Existing files open for reading only and changes are discarded on
close. No guest path reaches the filesystem directly. Only NOTE.TXT maps
to the explicit document argument, with no overwrite permission.

### Testing additional 3.11 applications

With the shared folder mounted, try these in a freshly booted image.

```sh
w16run --probe /shared/CLOCK.EXE
w16run --probe /shared/WINMINE.EXE
w16run --probe /shared/NOTEPAD.EXE
```

Run `python3 xtask/tests/w16_shared.py` to check the three local executables
in a disposable ARM64 guest. Add `--arch x86_64` for native PC media.
The script checks the digital clock for a visible update, checks the board,
edits a blank document and closes all three applications. The pointer test
runs on ARM64. Application startup does not guarantee menu or feature coverage.

For the English 3.11 Program Manager, run `w16run --probe /shared/PROGMAN.EXE`.
Double-click an icon or use the arrow keys and Enter, then confirm Run.
Alternatively, use File > Run (Ctrl+R) and type
`NOTEPAD.EXE`. The original executable handles the menus and dialogs.
W16Run draws a temporary Programs group from sibling EXEs, using their
32×32 four-bit NE icons when available. Listing a file does
not guarantee compatibility. Only confirmed local names without arguments
can start another W16Run process. Exit closes Program Manager alone.
Legacy GRP files, MDI group editing, minimized launch and shell hooks
are unsupported. Test with `python3 xtask/tests/w16_progman.py` using
local PROGMAN.EXE and NOTEPAD.EXE in Shared.

To triage another folder, run
`cargo run -p yarixos-w16 --example check -- --probe Shared/*.EXE`.
This executes interpreted code using a simulated clock and requests a close
on the first frame. The probe reports the first blocker on that path. Use
`--trace` to see the guest address preceding the failure. Host probes do
not verify desktop rendering, input or timing.

For local English 3.11 accessories, run `w16run --probe /shared/CALC.EXE`
or select a program in Program Manager. Keep the original CARDS.DLL beside
the card games. W16Run reads the card bitmaps from that file. Run
`cargo test -p yarixos-w16 --test accessories -- --ignored` with the local
files in Shared to check startup, close and Calculator arithmetic.
After building the desktop, run `python3 xtask/tests/w16_shared.py --documents`
to check Clock, Minesweeper, Notepad and the File menus in Cardfile and
Object Packager. Append `--arch x86_64` for native PC media.

| Program | Tested behavior and limits |
| --- | --- |
| CALC | Keyboard addition, subtraction, multiplication and division. Scientific functions remain incomplete. |
| SOL, MSHEARTS | Initial deal using local card resources. Enter a player name in Hearts. Network play is unavailable. |
| CHARMAP | Character grid and selection dialog. Font selection is limited. |
| TERMINAL | Escape dismisses the default port dialog and opens the main window. No serial device is connected. |
| WINFILE | Up to four read-only host panes map C: to the executable directory. Double-click folders or press Enter, Backspace goes up, F5 refreshes. Lists up to 2048 entries. |
| WINHELP | Frame and menus open. Help content remains unavailable. |
| CARDFILE, PACKAGER | Cardfile draws its status text. Packager draws the appearance and contents panes. Editing and embedding remain unverified. |
| SOUNDREC | Opens the control dialog with audio enabled. Without a device it first warns about missing drivers. Closing returns guest exit code 1. Recording is unavailable and playback from this dialog is unverified. |
| RECORDER | Opens the macro recorder window and menus with RECORDER.DLL beside the EXE. Macro recording is unverified. |
| MPLAYER | Opens transport controls when the host has audio output. Without output it reports missing MCI drivers and exits. The host transport plays WAV through the mixer. Use Open or <code>w16run --probe --document /shared/tone.wav /shared/MPLAYER.EXE</code>. |
| PBRUSH | Opens the untitled canvas and menus with PBRUSH.DLL present. Supports the palette, brush, rectangle, ellipse, bucket and rectangular selection copy/paste. Other tools remain experimental. |
| WINMETER | Reports that sharing is required and exits. Local DDE registration does not provide a network sharing service. |

These checks exercise startup and selected actions. OLE client and server
registration is local to one task. W16Run can deliver a server release
callback, but does not exchange embedded objects with other programs.
Wave input, MIDI and auxiliary devices remain unavailable. The MCI subset
exposes one WaveAudio device for session-private PCM WAV data. It supports
basic open, capability, play, stop, seek, status and close commands.
Playback notifications and general MCI command strings remain unsupported.
WRITE supports basic editing in an untitled document. Native WRI file persistence is unverified.
Fixed-layout applications use a centered, proportional viewport with matching pointer coordinates.
Terminal dial and hangup and Packager command-line and object actions are disabled.
Run `cargo test -p yarixos-w16 --test menus -- --ignored` with local English 3.11 binaries to exercise menu dispatch with canceled dialogs.

<details>
<summary>W16Run development history and compatibility tests</summary>

### W16Run Phase 9

The [import inventory](docs/w16-imports.md) lists all 83 additional exports,
their callers and the remaining service limits. All static system imports in
the 23 local sample binaries now resolve. Network shares, microphone capture
and external OLE servers remain unavailable. System Log identifies optional
pen-input probes from Solitaire, Write and Program Manager by function name.

### W16Run Phase 8

The local 3.11 sample scan resolves all referenced USER, GDI and KERNEL
imports. Of 163 previously unresolved system imports, 83 remained at the end of Phase 8 across other
modules. Some handlers support only a subset of the original behavior.
See [Phase 8 features and limits](docs/w16-phase-8.md) and the
[per-application inventory](docs/w16-imports.md).

### W16Run Phase 7

Run `w16run --probe /shared/WINFILE.EXE`. Use Ctrl+N to open another pane,
Shift+F4 to tile vertically, Ctrl+F6 to switch, and Ctrl+F4 to close a pane.
Use Alt+Enter on an NE executable to see its file version.

Drag a small text file from Files to the original Notepad. The guest edits a
**temporary copy**. Use Save As to keep changes outside the session.
See the [Phase 7 scope and checks](docs/w16-phase-7.md).

### W16Run Phase 6

Run `w16run --probe /shared/WRITE.EXE` with a locally supplied English 3.11
binary. Type two lines, select the current line with Shift+Home and use Ctrl+C.
Open Notepad and press Ctrl+V. The reverse direction also works. Desktop
clipboard exchange uses plain text. A Paste gesture imports text into a
task-local handle. Bitmap selections stay within the Paintbrush task.

Run `w16run --probe /shared/PBRUSH.EXE` with PBRUSH.DLL beside it.
Choose a color, draw a closed ellipse, then click inside it with the bucket.
The font picker offers System, Courier and MS Sans Serif with approximate
host rendering. Metafile recording and embedded object transfers remain
unavailable.

See the [Phase 6 checks](docs/w16-phase-6.md) and
[import inventory](docs/w16-imports.md). The ordered host tests use
local binaries and keep document text out of their trace history.

### W16Run Phase 5

Classic mode is the default. Use `--native` to follow the desktop theme or
`--classic` to request the compact 3.x controls explicitly. The compositor
still owns the outer window frame. W16Run uses the installed fonts with
one-bit glyph coverage, compact menus, a white document and gray scrollbars.
The file chooser still uses YarixOS paths and its own layout.

For a local copy of the English 3.11 editor, run
`w16run --probe /shared/NOTEPAD.EXE` with the shared folder mounted.
Use Alt+F, Alt+E, Alt+S or Alt+H and the arrow keys, then Enter.
Time/Date (F5) uses UTC. Word Wrap replaces the guest EDIT handle while
preserving the text. Page Setup uses the guest dialog template.
Find uses the editor search bar. Enter or F3 repeats the search and Escape
returns to the document. This is a host search facility, with no guest
modeless dialog handle. No printer or legacy Help viewer is available.
Default-printer queries fail silently and interactive requests report the
limitation. About displays guest-supplied text.

The optional host test runs all 22 menu commands from a local
`Shared/NOTEPAD.EXE`, including both Page Setup results. Run
`cargo test -p yarixos-w16 --test original -- --ignored`.
The QEMU test below also exercises file dialog cancellation, menu navigation,
wrap toggling and copying reopened text to a second 16-bit program.
For the ARM64 pointer and palette check, run
`python3 xtask/tests/w16_original.py Shared/NOTEPAD.EXE --pointer`.

### W16Run 4.5–4.7

The default loader checks all imports, including supported sibling DLLs.
Use `--probe` for an application with optional features that W16Run lacks.
This executes real code. It resolves built-ins and stops at the first call
to an unresolved far function. Unknown data imports still fail at load time.
Use `--trace` to log up to 1,024 API calls with guest addresses. Faults show
registers, flags and instruction bytes. The percentage in `--imports` counts
mapped relocation records, including duplicates. It cannot predict behavior.

The session-private C: drive supports nested directories, relative paths,
a current directory, SYSTEM and TEMP, virtual temporary file reservation,
DOS file deletion, legacy OpenFile and INI key reads,
updates and deletion. Files and settings disappear on exit. Only the root
NOTE.TXT alias reaches a single document chosen by the user. Use
`--document PATH` for reading or exclusive creation. To allow replacement
of that specific file, use `--replace PATH`. Existing-file writes are staged
beside the original, synced and renamed on successful close. External edits
detected before replacement abort the save. This is not a directory mount.

For a locally supplied English 3.11 Notepad, use File > Save As, File > New
and File > Open.
Run `python3 xtask/tests/w16_original.py PATH_TO_NOTEPAD.EXE` after building
ARM64 or append `--arch x86_64` for the PC image. The test seeds a disposable
data volume. No third-party OS files are distributed. To check another local
build, run `cargo run -p yarixos-w16 --example check -- --probe --trace FILE`.
The host example closes the first editor and has no native document grant.

### W16Run Phase 4.1–4.4

Run `w16run /examples/w16/phase4.exe` to try a numeric dialog template.
The guest computes 42, sets an edit control in WM_INITDIALOG, reads it in
WM_COMMAND and returns the chosen number through EndDialog. Try 57 and
check `echo $?`. The timer.exe sample keeps a frame timer running during
editing and returns 61 on close after the first tick. In osFree Notepad,
Alt+F opens the File popup. The editor window survives commands and cancelled
close requests. Run `python3 xtask/tests/janus_editor.py` for the round trip
or append `x86_64` for the native PC image.

This phase adds KERNEL heap flags, selector and module queries, string
comparison, USER window state, ticks, invalidation and modal APIs, and GDI
device caps, background state, pixel output and MulDiv. The upstream
OpenWatcom executable remains untested.

### W16Run Phase 3 compatibility checks

```sh
w16run /examples/w16/phase3.exe
w16run /examples/w16/draw.exe
```

The first sample returns **49** after testing segment copies, local and global
heaps, a posted message and a call into HELPER.DLL. The second displays a
rectangle, text and a small bitmap. Close it with Alt+F4. Ctrl+F opens search
in the multiline editor. Execution errors include the guest CS:IP.

| Area | Current scope |
| --- | --- |
| CPU | 16-bit ModR/M, segment overrides, arithmetic flags, conditional jumps, repeated string operations, indirect calls and near/far returns. Includes ENTER, shifts, rotates, signed and unsigned multiply/divide, near Jcc, SETcc and byte extension. Small programs start with 300,000 steps and receive 1,000,000 per input event. Large segmented programs can use up to 60 million steps per slice. A subset of x87 uses binary64 precision. General 386 support and native execution are unavailable. |
| Memory | NE-declared local arena, up to 64 global segments of 64 KiB, lock counts and stable handles. No compaction or huge allocations. |
| Modules | Built-ins and linked sibling MODULE.DLL files support names and ordinals. Multi-segment libraries support relocations, data, dependency initialization and local heaps. Up to 16 sibling DLLs, 512 KiB per file. LoadLibrary looks up built-ins and already linked modules. The import report checks built-ins only. |
| Messages | One persistent frame with an EDIT child or canvas and up to 256 child slots. Child surfaces retain guest drawing, clip to ancestors and route primary clicks. Standard controls and MDI support are partial. Synchronous calls, bounded queue, filtered peeks, resize, paint invalidation and frame timers with optional guest callbacks. Canvas input covers characters and primary button events. |
| UI | Numeric strings, popup menus and accelerators. Nested commands are flattened within each menu. One numeric modal dialog with labels, edits, checkboxes, radio buttons and push buttons positioned in approximate dialog units. Limited modeless dialog support, including a Character Map grid. Native editing includes selection, undo, clipboard and search. |
| Drawing | Shared graphics state with separate child drawing lists, solid pens/brushes, rectangles, lines, text with approximate metrics and bottom-up 1/4/8-bit indexed and 24-bit RGB DIB scans, plus limited memory DC bitmap copies. Presentation happens when the guest waits for input. |
| Audio | One PCM output via the desktop mixer. waveOut accepts 8/16-bit mono or stereo at 4–48 kHz. sndPlaySound reads memory or session files. Buffers are limited to 64 KiB. Window callbacks return buffers after copying. Position tracks submitted samples, not device time. |
| Files | Up to 32 user directories, 16 private files and one open file at a time. Regular files are limited to 65,535 bytes. Temporary files under C:\TEMP can grow to 2 MiB within a 3 MiB write budget. One explicit document grant. |

Run `python3 xtask/tests/w16_guest.py` after `cargo xtask build` or add
`x86_64` after building native PC media. These checks use original NE
fixtures. The separate original-editor test uses a user-supplied executable.
Run `python3 xtask/tests/w16_runtime.py` (optional `x86_64`) to verify DLL
initialization and detect a 500 Hz guest tone in QEMU audio capture.
The executable limit is 4 MiB. Mapped executable and DLL segments share
a separate 4 MiB budget.

The dispatch table uses a subset of [Mullion](https://github.com/MullionOS/mullion)
API specifications ([MIT notice](libs/w16/MULLION-LICENSE)). The runtime
uses YarixOS services and contains no original Windows system binaries.
Regenerate the samples with `python3 xtask/tests/w16_fixture.py` and run
`cargo test -p yarixos-w16` for host checks.

</details>

## Help and terminal history

Open **Help** in the desktop launcher or read the same offline manuals in Terminal.
Use `man --list` for the command index. Quote punctuation such as `man '['`.

```sh
man storage
man 1 snapshot
man -k file
man -f ls grep
man printf | grep -F count
```

When adding a native command or shell builtin, add its page in `assets/help/cmd-NAME.html`
and link it from `commands.html` or `builtins.html`. The image builder uses the
heading, Syntax block, paragraphs and examples to generate plain-text pages
under `/share/man/man1`. It checks the actual installed programs and the shell
name table on every build.

Terminal saves interactive commands in `$HOME/.sh_history` (normally
`/data/.sh_history`). New shells recall the last 4,096 entries with Up/Down or
`history`. Each window appends commands as you enter them. Commands over 4,094
bytes remain in that session only. Start a shell with `HISTFILE=` to keep its
history in memory only. Press **Ctrl+R** and type any part of a saved command. Open windows sharing the
same history file can search one another’s newly submitted commands immediately.
Press **Ctrl+R** again for an older match, **Enter** to run it, **Tab** to edit
it, or **Ctrl+G** to return to your draft.

## YarixFS integrity and recovery

New YarixFS volumes store a CRC32C for each 4 KiB data block. The metadata
checksum covers inline files. Older volumes remain writable in their original
format. To gain data checksums, copy verified files to a newly formatted
volume and keep the original until you have checked the copy. Older kernels
will reject volumes with the new format bit.

A background scrub starts once per boot on the persistent data volume. It
checks up to 16 tree items and 64 KiB of data per step, pausing during
uncommitted changes. Native x86 runs these steps during idle time. An active
workload can delay completion or change files already visited. For a full
check, run the host tool on an offline whole-volume image.

```sh
cargo run -p yarix-fs --features std --example yarix-fs -- fsck data.img
```

A checksum mismatch fails the read. The kernel logs the inode, file block,
volume block and expected and observed CRCs, then attempts to reopen the last
commit read-only. Unsynced edits can be lost. To start with writes disabled
on `/data`, press **R** at the native x86 boot menu or pass `data-ro` on the
ARM kernel command line. Copy readable files to separate storage. Recovery
still validates checksums and requires mountable metadata. It cannot
reconstruct damaged bytes.

### Snapshots

Use Terminal to capture the whole persistent `/data` volume. Each name can
contain 1–48 ASCII letters, digits, dots, hyphens or underscores. The prefix
`pre-update-` is reserved. Names must be unique. Up to 16 manual snapshots
remain until explicitly deleted.

```sh
snapshot create before-edit
snapshot list
snapshot cat before-edit /data/notes.txt
snapshot restore before-edit /data/notes.txt /data/notes-old.txt
snapshot restore before-edit /data/notes.txt
```

Omitting the destination replaces the original. Use absolute paths under
`/data` and an existing destination directory. Restore streams a temporary
file, preserves permission bits and renames it into place after all reads
succeed. It needs enough free space for the restored file. Individual reads
exclude the protected secret store and module directory.

`update install` and `update apply` save a snapshot before changing the
module store. The default is four automatic snapshots. `snapshot retain 2`
immediately removes older automatic snapshots and keeps the newest two
going forward. The range is 1–16. `snapshot delete before-edit` removes a
specific name. Deletion and pruning scan the retained trees to reclaim space.

**Volume rollback replaces all current data on the next normal boot**, including
installed modules, settings and stored secrets. Save any newer files you
need first. Boot with **R** on native x86 or `data-ro` on ARM, run
`snapshot list`, then explicitly schedule the desired version.

```sh
snapshot rollback before-edit --confirm
```

Recovery keeps showing the current volume until reboot. The command validates
the chosen root and writes the rollback request to the superblock. Normal
boot switches roots before opening files. The base OS image is unchanged.

A snapshot shares storage with the live volume. It protects against accidental
edits, but disk failure can destroy all versions. Keep separate backups.
Creating a snapshot or changing retention can enable a format feature older
YarixOS kernels cannot mount. Existing volumes retain their checksum policy.

## YarixFS storage efficiency

Use `storage` on the persistent `/data` volume. Clone and link destinations
must be new names. Keep a separate backup before using these operations.
Shared extents enable incompatibility bit 3. Hard links, symbolic links and
packed data enable bit 2. Older kernels and disk tools can refuse the volume
after these flags are set, even after the new files are removed.

```sh
storage clone /data/notes.txt /data/draft.txt
storage link /data/notes.txt /data/other-name.txt
storage symlink notes.txt /data/shortcut
storage readlink /data/shortcut
storage compress /data/draft.txt
storage trim
```

- **Clone** flushes the source and copies its extent descriptors into an independent
  inode. It shares data until a write and copies inline bytes directly. Cost scales
  with extent count. Writable mounts rebuild shared ranges before reclaiming orphans.
- **Hard links** share content, mode and timestamps. Removing the last name frees
  the inode after the last open handle closes. **Symbolic links** follow a stored
  path. This version supports regular file targets relative to the link's directory
  or absolute under `/data/`. Directory targets, dot components, empty components,
  `.secrets` and `modules` are excluded. A dangling link can be read or removed.
- **Compression** is an explicit one-time LZ4 operation for files up to 64 KiB.
  The compressed bytes must fit a 1 KiB inline record and save space. Inline data
  is protected by the tree node checksum. Subsequent edits use ordinary storage.
  Larger files return an unsupported-operation error.
- **TRIM** synchronizes the volume and submits committed free runs to a
  discard-capable virtio block device. Active files and snapshot pins stay
  allocated. Unsupported drivers decline the operation. Discard gives storage
  a reclamation hint and provides no secure erase guarantee.

### Permission model

The desktop logs in automatically as `user` (1000), with primary group
`user`, supplementary group `users` (1001) and umask 022. The other built-in
accounts are `root` (0), `system` (100) and `nobody` (65534). Each primary GID
equals its UID. Children inherit the caller's identity and creation mask.
Run `id`, `groups`, `whoami`, `ls -l` or `stat` to inspect them.

YarixFS enforces owner, group and other permissions on the data volume.
Directory search, sticky deletion, setgid group inheritance, hard links,
reflinks and snapshot reads use the caller's credentials. Both root and
the desktop user administer snapshots and trim. Restoring a file creates
a new file owned by the caller. Full rollback also reverts password records.
Existing 64-byte inode records belong to 1000:1000. Other owners use two
additional 32-bit fields. Once the ownership feature is active, older
kernels cannot mount that volume. Back up the image before upgrading.

Set the desktop password with `passwd`. Root starts locked. Stop the guest
and run these commands on the host against a detached YarixFS data image
to set or reset the root password.

```sh
cargo build -p yarix-fs --features std --example yarix-fs
python3 tools/set-root-password.py /path/to/data.img
```

Use `su -c id` to verify root access or `su nobody -c id` to drop privileges.
Passwords are 8–128 bytes. The protected store holds salted scrypt verifiers.
The kernel grants authentication roles to the bundled native tools and
compositor. Copying them to a writable location does not transfer the role.

### Local accounts and desktop sessions

Start with `su` after provisioning root. This example creates a private
home at `/data/users/alice` and grants membership in a shared group.

```sh
groupadd team
useradd alice
usermod -aG team alice
passwd alice
id alice
```

New accounts cannot sign in until a password is set. `userdel alice`
retains files and retires the numeric ID. `usermod -G team alice` replaces
supplementary membership. `groupdel team` deletes a supplementary group.
Each account has its own primary group. The system image's static
`/etc/passwd` and `/etc/group` list built-ins. Native account tools use
the volume catalog, so Linux utilities may show numeric IDs.

Root can grant or revoke unrestricted command execution with
`sudoers allow alice` or `sudoers deny alice`. Each `sudo` invocation
requires the caller's password. There is no authentication cache.
Set a password for `user` before running `autologin off` as root.
Use `autologin on` to restore the default on the next boot.

| Shortcut | Action |
| --- | --- |
| Ctrl+Alt+A | Manage accounts. Choose an operation with the arrow keys, enter the name and press Tab to enter the root password. |
| Ctrl+Alt+L | Lock the current graphical desktop. |
| Ctrl+Alt+Q | Confirm logout and return to sign-in. Save work before confirming. |

The login form uses US keyboard input. The desktop gate leaves the serial
maintenance console available. Treat that console, the image, device
capabilities and external shares as trusted. Session changes close desktop
clients. They do not isolate arbitrary background services or give each
account a separate copy of desktop preferences. Rollback restores the
account catalog, privileges and passwords along with files.

### Access rules and attributes

YarixFS supports named user and group access entries. The owner bits take
precedence. A matching named user takes priority over matching groups.
The group mode bits cap grants. Set a suitable mask with chmod before
adding a rule. These commands operate on the inode, including hard links.

```sh
chmod 640 /data/report
setfacl -m u:alice:r-- /data/report
getfacl /data/report
setfattr -n user.label -v draft /data/report
getfattr /data/report
setfacl -x u:alice /data/report
```

The first version supports access ACLs and single-token text values in the
`user.*` namespace. It lacks inherited default ACLs, binary attributes,
setuid executables and Linux xattr syscalls. Account and attribute records
share a 32 KiB protected catalog. Account changes enable a filesystem
feature that older kernels cannot mount. Back up the data volume first.

### Portable applications

See the [cross-compilation guide](docs/sdk.md#cross-compile-a-standalone-program)
for native C, C++ and Rust programs, read-only shared libraries and
signed Linux CLI packages. In the guest, run `linuxrun --compat` to check
the bundled programs and `linuxrun --missing` for recent unsupported or
denied Linux calls.

### Managed applications and Software Center

Open **Software Center** from the application menu or run `ypkg center`.
The GUI and CLI use one per-user catalog and one launch policy. Try these
commands in Terminal.

```sh
ypkg search
ypkg install counter
ypkg run counter
ypkg install diagnostic
ypkg info diagnostic
ypkg run diagnostic threads-test
ypkg permit diagnostic threads on
ypkg run diagnostic threads-test
ypkg history
```

The worker result changes from 0 to 42. Changes apply at next launch.
The built-in catalog in `assets/etc/ypkg.conf` references existing
executables in the system image. Installing one records its profile
without duplicating the executable. Direct launches outside the manager
retain their existing policies. No package daemon runs in the background.

- A manifest sets the permission ceiling. Initially the app gets requested
  GUI and private file access. Network and worker threads require opt-in.
  Upgrades intersect existing grants with the new ceiling. Use
  `ypkg scope NAME /data/projects` to substitute one existing directory,
  or `ypkg scope NAME private` to switch back. Normal file permissions
  still apply. The private directory is separate from other managed apps,
  accessible to unrestricted programs running as the same user.
- Managed native workers share the process policy and CPU budget. CPU
  percentage uses 100 ms windows. The memory limit applies to allocation
  charges and sampled resident memory (exit 153). Checks can overshoot
  between samples. The BusyBox profile supports a subset of LinuxRun
  with read-only files and runtime access, one thread and no network.
- Installation validates dependencies before atomically replacing one
  state file. `ypkg rollback` swaps the active and previous package sets.
  UID 0 and 1000 also request an automatic volume snapshot before version
  changes. Removal retains cached files and app data. The catalog holds
  48 installed apps and the last 32 changes. After an interrupted write,
  `ypkg unlock` clears a stale transaction lock.

#### Signing and publishing native packages

External packages are disabled until the image builder supplies a trust
key. Keep the random 32-byte signing seed outside the repository. Export
only the public key and rebuild the system image. To package a native ELF
for the guest architecture, use the following host commands.

```sh
cargo run -p yarix-update --example pack -- "$SEED" --public-key assets/etc/ypkg.pub
echo 'text-stats 1 read 32 50 30 counter@1' > manifest
cargo run -p yarix-update --example ypkg -- "$SEED" manifest "$ELF" text-stats.ypkg
echo text-stats > index
```

Fields are name, positive version, comma-separated permissions or `none`,
MiB, CPU percent, CPU seconds (0 unlimited), and comma-separated minimum
dependencies or `-`. Write includes read. Distribute `index` with up to
32 names, one per line, alongside `NAME.ypkg` files. Use a separate
directory for each architecture. In the guest run `ypkg update /data/repo`
or supply an HTTPS base URL, then `ypkg install text-stats`. The index
provides discovery only. Each package has an Ed25519 signature covering
its manifest, architecture, size and SHA-256 payload digest. The manager
verifies it again before launch and the kernel checks the loaded bytes.
A repository can withhold new releases. There is no freshness guarantee.

Run `python3 xtask/tests/ypkg.py aarch64` and repeat with `x86_64`
using the release images and host filesystem tool.

### Native app sandbox

Press **Ctrl+Alt+S** to choose Calculator, Counter or Lights Out. Use the
arrow keys to switch apps. D toggles read access to `/data`, N toggles
sockets, M selects 32 or 64 MiB of allocations and C selects 30 CPU
seconds or unlimited time. Enter launches once. Esc cancels.

The standard Rust launcher applies the compiled `assets/etc/sandbox.conf`
defaults automatically to `/bin/counter` and `/bin/lightsout`. Calculator
is opt-in so ordinary launches can save scientific mode. A sandboxed
Calculator can change modes during use but cannot save that preference.
Other launchers and executable paths require explicit opt-in. The policy
is fixed before the first instruction. A program cannot turn it off.

```sh
sandbox profiles
sandbox run strict /bin/sandbox status
sandbox run read /bin/head /data/notes.txt
sandbox run app /bin/counter
sandbox run 'none off on 64 30' /bin/calc
sandbox test
sandbox cpu-test
sandbox bench
```

Use `man sandbox` for presets. Custom profiles follow the executable
column of the manifest in order. The five fields are data access
(`none`, `ro`, `rw`), sockets and desktop connection (`off` or `on`),
allocation budget (1–255 MiB), and CPU time (0–65535 seconds, zero
unlimited). Edit the manifest in the source tree and rebuild to change
defaults. Native developers can pass a parsed policy to
`process::Command::sandbox`. This clears inherited environment variables
and sets the working directory to the root.

- Native ARM64 and x86-64 use the same syscall allowlist. Basic profiles
  are single-threaded and native only. Confined apps cannot spawn children, control other tasks, change
  identity, register services or open local IPC endpoints. No extra
  service, container or virtual machine is started.
- Fonts remain readable. Basic profile data access covers the entire data volume subject
  to ordinary file permissions. Write access permits creating and writing
  files. Directory creation, rename and deletion remain disabled.
  Networking permits socket operations including listening. Desktop
  access includes the compositor protocol and shared clipboard. No
  separate clipboard, destination or individual document grants exist.
- Startup handles and received handles are explicit capabilities. A
  trusted caller must inspect what it delegates. The CLI passes standard
  streams, including any redirected files. The permission panel launches
  without delegated streams. Use a separate trust boundary for hostile
  inputs until this implementation has undergone a security review.
- CPU time is checked on kernel return or scheduler ticks. Exhaustion
  terminates the process with status 152. Memory accounting charges
  anonymous and file-backed VMO requests rounded up to pages. Closing
  handles and failed allocations do not refund the budget. Executable
  loading, initial stack, received objects and kernel buffers are outside
  the charge. Managed profiles also check resident memory.
- Inspect `/proc/PID/status` from another process for `Sandbox` (zero
  means unrestricted), `SandboxBytes` and `SandboxDenied`. The low byte
  contains enable (2), compositor (4), sockets (8), data (16) and data
  write (32), extended policy (64) and workers (128). Bits 8–15 hold MiB and 16–31 hold CPU seconds.
  `sandbox status` queries the current process. `sandbox bench` times
  100,000 UID requests in each mode. The reported policy size excludes
  structure padding and runtime allocations. Repeat on target hardware
  before drawing performance conclusions.

Run `cargo test -p xtask --test sandbox` for policy tests. With release
images and the host filesystem tool built, run
`python3 xtask/tests/sandbox.py aarch64` or substitute `x86_64`
(with optional `--bios`) for disposable guest checks.

### Python in the guest

Run `python3` in Terminal for the interactive prompt. Use `exit()` to
return to the shell. For a quick script, try these commands.

```sh
python3 -c 'import json, math; print(json.dumps([math.sqrt(81)]))'
echo 'import sys; print(int(sys.argv[1]) * 7)' > /data/example.py
python3 /data/example.py 6
man python3
```

Both native images include Debian CPython 3.11.2 and pure Python standard
library modules. It uses YarixOS's Linux compatibility layer. The native
sandbox does not cover Python scripts. Run trusted scripts only. Pip,
third-party packages and optional native extensions are outside this
build. See [the package notes](ports/python/README.md) for details.

### Process tools

Run `monitor --processes` or open System Monitor → Processes. Click
**Sandbox** to sort all processes by sandbox state. Select a sandboxed
process to see its data, network and GUI grants, CPU limit, allocation
charges and denied operations. Widen the window to show the details pane.
Off means the native sandbox is inactive. Ordinary permissions still apply.
[View a guest screenshot](docs/screenshots/monitor-sandbox.png).

Each native open captures a read-only view of `/proc/meminfo`,
`/proc/cpuinfo`, `/proc/uptime`, `/proc/self/status` or
`/proc/PID/{comm,status}`. Inspect `/sys/devices/inventory` and
`/sys/devices/cpu/{architecture,online}` for hardware information.

- `top -n 5` and `htop -n 5` sample CPU use and proportional memory.
  A busy core counts as 100%. The graphical System Monitor charts CPU,
  memory and network use. Its CPU percentages use whole-machine capacity.
- `pstree`, `pgrep NAME`, `killall NAME` and `kill -0 PID` inspect or
  manage tasks. HUP, INT, TERM and KILL apply default termination actions.
  User-defined handlers and stop/resume are outside this implementation.
- `nice -n 5 COMMAND` reduces scheduling priority. `ulimit -n 32` lowers
  the inherited open-handle ceiling. Changes cannot raise the ceiling.
- `svc status all`, `svc log sshd` and `svc reload sshd` inspect service
  processes, filter events and restart SSH with updated settings.
- `crashes` filters the event log. `coredump /data/fault.core` exports the
  latest eligible fault as a private ELF64 register-only core. It contains
  no process memory pages. A later fault or reboot replaces the record.

## Play Vibe Strike

Open **Games → Vibe Strike** or run `vibestrike` in Terminal. Choose a map
and start a local Deathmatch, try Elimination or explore without enemies.
Press Escape for match setup. On slower QEMU hosts, try 50% render scale
and a 30 FPS limit. See the [game guide](user/vibestrike/README.md) for
controls, screenshots and guest tests.

## Inspect and compare Android APKs

To try the inspector with two builds of the same Android app, start YarixOS with the fixture directory mounted:

```sh
./run.sh --share "$PWD/libs/apk/tests/fixtures"
```

In the guest shell, run:

```sh
apk inspect /shared/qa-1.apk
apk diff /shared/qa-1.apk /shared/qa-2.apk
apk diff --json /shared/qa-1.apk /shared/qa-2.apk
```

Run a findings-only scan with `apk scan /shared/app.apk`. The desktop inspector opens this same report first. The sidebar opens **Manifest** or **APK contents** for further inspection. Each finding records the rule ID, category, description, APK entry and exact matched evidence. DEX matches identify method-table references. They do not establish that a method executes at runtime. Unsupported DEX inputs appear under `scanNotes`.

The [default rule file](assets/etc/apk-rules.json) is installed at `/etc/apk-rules.json`. Copy it to your shared folder, edit it, and run:

```sh
apk scan --rules /shared/team-rules.json --json /shared/app.apk
apk gui --rules /shared/team-rules.json
```

A pack has `"version": 1` and a `rules` array. Rule IDs must be unique. For `match_type: "manifest"`, `key` and `value` match a decoded manifest field exactly. For `"dex_method"`, they match the declaring class descriptor and method name in the same DEX method ID. Decoded invokes report the enclosing method and a zero-based offset in 16-bit DEX code units. A table-only match has no instruction location. Custom packs replace the defaults. The format is specific to YarixOS and accepts up to 256 rules.

Open **APK Inspector** from Start or run `apk gui`. Click **Browse…** to pick an APK, or drag one file from Files onto the inspector window. The report includes explicit manifest declarations for debugging, backup, cleartext traffic, test builds and network security configuration.

Both commands accept `--json`. In Files, open `/shared` and right-click an APK for **Inspect APK**. Select two APKs and right-click for **Compare APKs**. **Swap** reverses the comparison.

The read-only report shows package and version metadata, SDK declarations, requested permissions, declared components, and whether the manifest explicitly sets their exported attribute. It groups file changes into DEX, native libraries, and other entries. Each entry is identified by its uncompressed SHA-256. Comparing `qa-1.apk` with `qa-1-repacked.apk` shows the same entry contents and a different whole-file SHA-256. These fingerprints do not verify the publisher's signature.

Future analysis milestones include native ELF inspection and comparison of saved network captures.

### Read DEX code as Smali

In **Smali explorer**, double-click a DEX or package folder to open it. Double-click a `.smali` file or press Enter to read the class in the same pane. The up arrow returns to the listing, and the `..` entry opens the parent folder. Double-click an instruction-backed finding (or press Enter) to open its class and highlight the matching instruction. **Export Smali…** writes the class files to a new directory. Manifest and method-table-only findings have no bytecode address.

```sh
apk smali /shared/app.apk
apk smali --class 'Ldev/yarix/qa/Main;' /shared/app.apk
apk smali --rules /shared/team-rules.json --finding 1 /shared/app.apk
apk smali --out /data/new-smali-directory /shared/app.apk
```

Finding numbers start at one and follow scan order for the same APK and rule file. Export creates a new directory with separate trees for each DEX, for example `classes.dex/dev/yarix/qa/Main.smali`. The portable Rust decoder in `libs/apk` accepts positional reads and has no YarixOS filesystem or UI dependency.

The Smali listing is for analysis. It omits annotations, encoded static initializers and debug metadata. Unsupported instructions stop that method and produce a warning. DEX inputs above 32 MiB are skipped and the combined listing has a 12 MiB budget.

### Unpack and rebuild an APK

In YarixOS, open **APK contents → Unpack APK…** or run:

```sh
apk unpack /shared/apidemos.apk --out /shared/demo-work
```

Open the workspace in Files and edit `files/assets/read_asset.txt`. The workspace includes `original.apk`, the extracted files, and readable XML and Smali under `decoded/`. Check `decoded/warnings.txt` for partial results. The new APK uses the current contents of `files/`, including additions, changes and deletions. Supply compiled Android XML, resources and DEX when replacing those entries. The files under `decoded/` are for inspection.

Choose **Pack APK…** inside the inspector and select the unpacked workspace or the folder containing the compiled `AndroidManifest.xml`. The original APK is optional. Choose **Debug key**, **Unsigned**, or **My keystore…**. Choose the output path. For a custom signature, select a JKS v2 or modern PBES2/PBKDF2 PKCS #12 file, then enter the key alias and passwords. The guest reads the workspace, aligns ZIP entries and signs the package locally. The debug identity is a test key stored on the guest data disk. The current packer supports ZIP32 APKs up to 96 MiB, RSA and P-256 identities, and SHA-256 JAR/v2 signatures.

```sh
apk pack /data/demo-work --out /data/demo-debug.apk
apk pack /data/demo-work --out /data/demo-unsigned.apk --unsigned
apk pack /data/demo-work --out /data/demo-release.apk --ks /data/my.jks --ks-key-alias release < /data/passwords.txt
```

The first line of the redirected file supplies the keystore password. Add a second line if the key has a different password. The GUI accepts these passwords directly in masked fields.

## Write a desktop app

Build a native Rust window with the [YarixOS SDK](docs/sdk.md). The Counter app is a working starter.

## What is inside

**Desktop browser**

Open **Browser** or run `browser` to visit [Dmitry Yarygin Tech](https://yarygintech.com/). Home returns there. Double-click an HTML file in Files to open it in Browser. Use `browser URL` or `browser FILE` to start elsewhere. Click underlined links directly. Hover to preview a destination. Scroll with the wheel or focus the page and use the arrow keys, Page Up, Page Down, Home and End. Toggle **Text** to select and copy page text.

The lightweight reader wraps proportional text, headings and lists to the window width. It accepts up to 1 MiB per document and displays up to 8,192 blocks and 2,048 links. JPEG, non-interlaced 8-bit PNG, static WebP (lossy, lossless and alpha) and simple SVG images fit the page width and keep their proportions. Missing or unsupported images use alt text. The reader handles inline styles, style blocks and linked stylesheets in document order. Selectors include tags, classes, IDs and combinations like `p.notice`. Supported styles include block and link colors (named, hex and RGB), backgrounds, px/rem font sizes, pixel line heights, maximum widths, alignment, underlines, image widths and `display: none`. Simple descendant and child selectors, root variables, RGBA colors, monospace text, unitless line heights and ASCII uppercase are supported. Gradients use a representative solid color. Search placeholders are static. Scripts and interactive forms are unsupported.

The browser evaluates width breakpoints and viewport-based `clamp()` lengths when loading the page. Reload after resizing to update these rules. Text and percentage widths reflow on resize. Grid supports mixed tracks such as `minmax(0, 1.08fr) minmax(320px, .92fr)`.

The browser supports percentage widths, maximum widths, image widths, margins and padding. Percentage heights need a parent with a definite height. Percentages are capped at 100%. Boxes default to content sizing and support `box-sizing: border-box`, automatic horizontal margins, solid borders and a single corner radius. Content can expand the specified height.

Grid reserves explicitly placed cells and fills remaining slots across rows. Use up to 16 explicit tracks per axis with px, rem, percentages, `fr` or `repeat(3, 1fr)`. Responsive cards can use `repeat(auto-fit, minmax(160px, 1fr))` or `auto-fill`. Use `grid-row` and `grid-column` with numbered lines, `span 2` or `1 / -1`. The reader supports `grid-auto-rows`, separate gaps, `justify-items`, `justify-self`, `place-items` and `place-self`. Placement stays within the column template. A row with no space for an item with an automatic column falls back to automatic placement. Named areas and dense packing are unsupported.

Flex containers support rows and columns, reverse directions, row wrapping, growth, row shrink weights, `flex-basis`, `justify-content`, `align-items` and `align-self`. Grid and flex items support integer `order`. Text mode keeps the original reading order. Links include padded areas in their click targets. The reader omits margin collapsing and clipping images to rounded corners.

Inline SVG and SVG image files support viewBox fitting, groups, flat fills and strokes, basic shapes, polygons and M/L/H/V/C/Q/Z paths (absolute or relative). SVG text, transforms on elements, gradients, arc commands, animation and external references are unsupported. SVG is rasterized at load time with a one-megapixel limit.

Images and stylesheets share ten requests and a four-second fetch deadline per page. Web pages can load same-origin resources without redirects. Local pages load local resources. Each file is limited to 1 MiB, stylesheets to 192 KiB and decoded images to 2.1 million pixels each and 3 million pixels total.

**Storage and network**
- A persistent copy-on-write filesystem, tested with power cuts at random moments.
- Dual-stack TCP, UDP and ping on Ethernet and loopback. IPv4 uses DHCP. IPv6 supports neighbor discovery, SLAAC and router-advertised DNS. Run `ifconfig --wait-ipv6 15` in a script to wait for a preferred address and default route, or `ping -6 -c 2 ::1` to check loopback.
- Cryptography from scratch, constant time where it matters: SHA-2, HMAC, HKDF, ChaCha20-Poly1305,
  AES-GCM, X25519, Ed25519, ECDSA and RSA verification. Tested against published vectors
  (Wycheproof, NIST CAVP, RFCs).
- A TLS 1.3 client with X.509 path validation, and an SSH-2 server (`ssh` into the guest with
  a stock OpenSSH client).

**Desktop**
- A userspace compositor with shared-memory surfaces and damage tracking; windows that move,
  resize, tile, maximise and minimise; Light, Dark and Classic UI in Settings → Appearance; UI scaling from 100 % to 200 %.
- A 2D graphics library with a TrueType rasteriser, and a widget toolkit on top of it.
- Apps: Terminal, Files, Editor, Calculator, System Monitor, Settings, About, a widget gallery.

**Command line**
- A bash-like shell: `if`/`while`/`for`/`case`, functions, `$(...)`, `$((...))`, `[[ ]]`,
  here-documents, pipelines, redirections with a separate error stream, `set -euo pipefail`.
- Tools: `awk` (eawk 0.1.1), `grep`, `sed`, `sort`, `uniq`, `cut`, `tr`, `head`, `tail`, `wc`, `find`, `diff`,
  `patch`, `tar`, `gzip`, `unzip`, `curl`, `wget`, `nc`, `ping`, `host`, `ifconfig` and more.
  Regular expressions run in linear time.
- Scripts can set `PATH` to find their own programs. The default is `/bin`.
  Use `find . -type f -print0 | xargs -0 -r sha256sum` to hash files, including names
  with spaces. Other script utilities include `cmp -s`, `printenv`, and `yes`.
- `web` reads a web page as plain text (no browser).

**An agent inside the OS** — `/bin/agent` is a coding and operations agent that runs in the
guest: it talks to a model over HTTPS (Anthropic or DeepSeek API), reads and edits files,
runs shell commands and fetches web pages, asking before each action. The API key lives in a
protected secret store that no path-taking system call can reach.

## Screenshots

| | |
|---|---|
| ![Launcher](docs/screenshots/launcher.png) | ![Files and the editor, tiled](docs/screenshots/files-editor.png) |
| The launcher | Files and the editor, tiled side by side |
| ![Settings and About](docs/screenshots/settings.png) | ![Desktop](docs/screenshots/desktop.png) |
| Settings and About | Terminal, System Monitor, Calculator |

## Managed services and recovery

Open **System Monitor → Services** or run `monitor --services`. Use `man svc` for shell controls. Init shares its existing wait loop with up to eight optional jobs. All are off by default. No extra daemon or periodic service tick runs while idle.

The image embeds [services.conf](assets/etc/services.conf). List dependencies first. Each row fixes the executable, maximum grants, CPU and memory limits, restart policy and timers. Init accepts control requests from unconfined root or desktop UID 1000. SSH retains its separate authority. Only boot flags and bounded grants persist in `/data/.services/policy`. The two recovery drills are manual only.

Workers with watchdogs send `alive` on startup handle 0. Timed jobs have a completion deadline. Ordinary stops allow one second for shutdown. Permission changes force a fresh sandbox. Failure retries wait one, two and four seconds. Init defers starts below 16 MiB free and pauses sampled jobs below 8 MiB. Three consecutive five-second samples growing by at least 1 MiB each flag possible memory growth. This is a diagnostic hint. The last 48 service events and latest accessible fault trace are held in RAM. Frame addresses depend on available frame pointers.

After building both release images, run `python3 xtask/tests/services.py aarch64` and `python3 xtask/tests/services.py x86_64`. Each uses a temporary disk and two boots. Increase `--cycles` for endurance runs. JSON timing includes two one-second guest sleeps per cycle. Set `--max-seconds` to enforce a host-specific wall-clock budget.

## Memory and scheduling

**System Monitor → Overview** reports runnable and queued threads, migrations, memory pressure and the largest free block. In **Processes**, select a task and choose **Lower priority** to reduce CPU competition until exit. Open the monitor from the desktop for this control.

See [measurements and repeatable guest benchmarks](docs/phase8-performance.md) for the before and after results, platform differences and test limits.

## Tests

```sh
cargo xtask test      # run the system tests in a headless guest
cargo xtask e2e       # boot headless: check screen pixels and injected input end to end
cargo xtask fstest    # persistence across reboots and power cuts
cargo test -p yarixos-gfx    # host unit tests of a pure library (same for the others)
```

The test suite includes host unit tests, guest tests and desktop tests that inject mouse and keyboard input and compare rendered pixels. All of it is hermetic: the network tests talk to small servers that the
build tool starts on the host's loopback address, and nothing reaches the Internet.

## Working on YarixOS

In the **Draft YarixOS release** workflow, the default **latest** choice uses the highest version in the workspace, Git tags, or GitHub releases. If a tag or release already occupies that version, it selects the next free patch. Rerunning a job that already created its draft reuses that draft. You can also select **patch**, **minor**, or **major** explicitly.

Start in `user/files/` for the file manager, `libs/ui/` for shared widgets or `libs/wm/` for desktop behaviour. The [contributor guide](AGENTS.md) maps the rest of the workspace and documents
the ABI, build commands and tests.

## Limits

This is a demonstration, not a product.

- ARM64 on QEMU `virt` is the primary test target. The x86-64 and Raspberry Pi Zero 2 W builds have different hardware and driver support.
- One IPv6 prefix and default router per interface. IPv6 fragmentation, extension headers and DHCPv6 are unsupported. TLS 1.3 client only; local accounts with optional graphical sign-in.
- The cryptography follows the constructions of audited libraries and is heavily tested, but
  it has not been audited itself. Do not trust it with real secrets.
- The shell is bash-like, not bash: no arrays, and variables are never split into words.

## Licence

YarixOS uses the [MIT licence](LICENSE). Third-party ports and bundled
packages retain their own licences. See the [port sources](ports/) and
[distribution notices](assets/licenses/). The fonts baked into the image, Lato and Source
Code Pro, are under the SIL Open Font License 1.1 (see `assets/fonts`).

## Shell startup and PATH

Interactive YarixOS `sh` reads `/etc/profile`, then `$HOME/.profile`, then
`$HOME/.shrc`. Check `echo "$HOME"` for your startup directory. User startup
files must belong to the current account and must not be group- or world-writable.
A script or `sh -c` inherits exported variables and skips the startup files.

For example, add these lines to `~/.profile` to keep system commands first.

```sh
export PATH="$PATH:$HOME/bin"
export LINUX_PATH="/linux/bin:$HOME/linux-tools"
```

Open a new Terminal or run `. ~/.profile` to apply the changes. Check resolution
with `command -v mycmd`. Use `~/.shrc` for shell functions and other interactive
settings. `LINUX_PATH` configures the BusyBox shell opened through LinuxRun,
which also appends installed app command directories.

## Bash Terminal

Choose **Developer tools → Bash Terminal** or type `bash` in Terminal.
Use `exit` to close a dedicated Bash window or return to the native shell.
Terminal initially starts YarixOS `sh`. From the native shell, run
`terminal --default-shell bash` to use Bash for new windows. Run
`terminal /bin/sh` to open the native shell once and use
`terminal --default-shell sh` there to restore the original preference.

```sh
bash --version
bash -c 'values=(one two); echo "${values[1]}"'
terminal /bin/bash -i
```

GNU Bash 5.2.15 runs through LinuxRun on ARM64 and x86_64. It uses
`/data/home/.bashrc` for interactive startup. Its PATH contains
`/linux/workbench/libexec` and `/linux/bin`. Run native YarixOS commands
from the native shell. To run a script directly with Bash, use
`bash /data/example.sh`. Try `sleep 30`, press Ctrl-Z, then run `jobs`,
`bg` and `fg`. Press Ctrl-C to interrupt the resumed foreground job.
See [Phase 14](docs/phase14-posix.md) for terminal, signal and IPC limits.

## Directory Navigator

Open **Directory Navigator** from the launcher or run `dn` in Terminal. YarixOS bundles the full [Directory Navigator 1.1.21](https://github.com/deemoun/Directory-Navigator/releases/tag/v1.1.21) Linux release for ARM64 and x86_64. LinuxRun starts it in your current directory with your account permissions. Use a terminal at least 80 columns by 25 rows. Esc closes the welcome dialog, Tab switches panels, F3 views a file and F10 exits.

Run `ypkg info dn` for package details. See the [build notes](ports/README.md) for offline builds.

### Calculator application bundle

Open **Applications** in the Files sidebar and double-click **Calculator.app**. Files also offers **Show Package Contents** in the app's context menu.

Calculator remembers Standard or Scientific mode. The built-in bundle is read-only and uses `/data/AppSettings/com.yarixos.calculator/`. Copy the bundle into **Installed Apps** (`/data/Applications/`) or another writable folder for a portable copy with its own `Settings/`. Copies start with the settings present inside the folder you copy. The launcher discovers installed bundles when opened. The existing `/bin/calc` command opens the built-in Calculator.

### YarixScript desktop automation

Open Terminal in YarixOS and try:

```sh
ys apps
ys /examples/counter.ys
ys inspect Counter
ys windows
ys call Counter increment
```

`ys apps` lists bundle policies. Calculator, Counter, Editor, Files and Widgets expose functions. About is closed. Terminal, Settings and System Monitor also keep their UI private. Use `ys inspect --focused` from the serial console to inspect the active open window, or pass a PID from `ys windows` when two instances share a name.

A script can launch an instance, inspect its widgets, use keyboard shortcuts, invoke a published function, and check its result. This script runs as `ys FILE.ys` or `yarixscript FILE.ys`:

```text
let counter = launch("Counter").window()
let add_button = "@increment"
counter.click(add_button)
expect counter.value() == "1"

let calc = launch("Calculator")
expect calc.evaluate("6*7") == "42"
```

For a cross-app example, create a scratch document with `echo hello > /data/notes.txt`, then run `ys /examples/edit-note.ys`. Files opens the document, the script waits for its Editor window, types a line, saves it, and checks the bytes on disk.

| Script operation | Behavior |
| --- | --- |
| `launch("Files")` | Launch the system bundle and return its instance. An absolute bundle path selects an installed copy. |
| `wait window(app: "Editor", title: "notes.txt", timeout: 5s)` | Match an open app and title substring. An ambiguous match reports an error. |
| `w.inspect()`, `w.title()` | Read the published signatures, visible widgets, or window title. |
| `w.wait(selector)`, `w.click(selector)` | Wait for a widget or click its visible center. Use its label, tooltip, `@script_id`, or instance-local `#index.generation`. |
| `w.read(selector)`, `w.state(selector)` | Read widget text, a checkbox or slider value, selected choice, or list selection. |
| `w.press("Ctrl+S")`, `w.type("hello")`, `w.click_at(20, 30)` | Send input through the target toolkit window. Coordinates are physical pixels relative to its content. |
| `w.close()` | Request a normal close, including any unsaved-changes dialog. |
| `expect read_text(path).ends_with("hello")` | Check a UTF-8 file. A failed expectation or action reports its source line and exits with status 1. |

For app authors, set `"functions": "open"` in the bundle's `app.json` and add `.open_functions()` to its `WindowOptions`. Standard widgets then support inspection and input. Use `.script_id("name")` on a widget to give scripts a selector that survives layout changes. Implement `App::script_functions` and `App::script_call` for operations on app data. The desktop Terminal and serial console supply the interpreter's automation capability. Scripts work in a headless QEMU guest with the compositor running.

### Web automation with YarixScript

Run `ys /examples/web.ys` in the guest to follow a local link, then POST the sample message “Hello from YarixScript” to https://httpbin.org/post and print the request, HTTP status and rendered echo response. The second step requires networking. Left-click the panel’s network arrows or choose **Show requests** in Network settings to open System Monitor’s live Network tab. Recent packets shows the latest 32 incoming, outgoing and loopback packets, including ping requests and replies. Select a packet to inspect retained traffic for that exchange. Previous and Next page through captured HTTP/1 text and the complete packet bytes in hexadecimal and ASCII. TLS packets show their encrypted wire bytes. In **HTTP and HTTPS exchanges**, click **Start capture** before running a built-in HTTP client, then select its exchange to see **Request** and **Response** side by side. Each pane pages independently. Capture includes sensitive headers and bodies in memory, retains eight exchanges and up to 1 MiB per side, and marks truncation. **Stop and clear** erases these records. Response capture includes the body bytes the client actually reads. The tab also keeps the latest 12 HTTP client events and lists current connected sockets. A web script uses an isolated HTML formatter. Opening a page, clicking a link, and submitting a form each wait for redirects, the response body, and rendering before the next line runs.

```text
let page = web("/examples/web.html")
page.link("sample form").click()
page.should_see("Message")
expect page.url().ends_with("/post.html")
```

`web()` accepts HTTP(S) addresses and guest files. Link locators use the rendered label with whitespace normalized and resolve against the current page on each click. Missing or ambiguous matches fail the script. For ordinary HTML forms, use `page.fill("q", "YarixOS")` to set the text control named `q` and `page.submit("Search")` to activate the submit control with value `Search`. GET and URL-encoded POST are supported. `page.text()` returns the rendered page, including HTTP error pages. `page.status()` returns the final HTTP status as text. `page.requests()` lists the method, URL and response status for each hop of the latest navigation. Both return empty text for local files. The desktop panel’s up and down arrows light up when the guest network interface sends or receives packets during a sampling interval. The formatter processes static HTML; JavaScript-driven applications, cookies, file uploads, and multipart forms are outside this backend.

### Files tabs and split panes

Use **Ctrl+T** to open the current folder in a new tab, **Ctrl+W** to close a tab, and **Ctrl+Tab** or **Ctrl+Shift+Tab** to cycle through tabs. Each pane has its own tabs. Each tab remembers its folder, navigation history, filter, sorting and selection.

Apps can use `yarixos_ui::TabSet<T>` for per-tab state, `Builder::tabs` for the tab strip and `TabAction::shortcut` for the same keyboard controls.

Files starts with one pane. Use **More → Dual pane** or **F3** to split the current window. Drag the center divider to adjust the pane widths. Click a pane to direct the address bar, sidebar, and keyboard commands to that folder. Drag a file, folder, or group of selected rows to the opposite pane to copy into its displayed folder. For a move, use Cut and Paste. **Settings → Files → Open in dual-pane mode** sets the default for new windows.

### Desktop shortcuts

The Y-chip Start button opens the launcher. Right-click an app there to pin it beside Start. Files and Terminal are pinned on a fresh desktop. A running app uses its pin as its task button. Click to focus or restore its window, or click the focused app to minimize it. Right-click the pin to remove it.

Search in **Settings** by feature, such as “volume”, “DNS”, or “dual pane”. **Sound** and the panel speaker control share the same output volume. Desktop preferences, including volume and ordered Quick Launch pins, are saved in `/data/etc/desktop.conf`. Files saves its default layout under `/data/AppSettings/com.yarixos.files/`. Earlier pin lists and Files preferences are read automatically.

Right-click the desktop background and choose **Settings** or **Display Settings** to open the corresponding Settings page. Double-click **Home** on the desktop to open your home folder in Files. To add another icon, right-click a folder, application, or document in Files and choose **Add to Desktop**. Double-click the shortcut to open it. Right-click a desktop file, folder or shortcut to **Copy** it or choose **Delete…**. Deletion asks for confirmation. Deleting a shortcut removes the link itself. Use **Paste** on the desktop background or in Files to copy the selection there. Files, folders and shortcuts in `/data/home/Desktop/` appear on the desktop automatically. Right-click the background and choose **Refresh** for an immediate update.

### Graphics benchmark

Run `cargo xtask run --append fps` for an on-screen FPS counter and p95 render
time. Use `--append perf` for serial diagnostics alone. See the
[Phase 17 measurements](docs/phase17-performance.md) for before-and-after
rendering times, memory costs and test commands. The [17.6–17.9 results](docs/phase17-6-9.md)
cover image scaling, window transitions and VirtIO-GPU presentation.
An optional [VirGL copy probe](docs/phase18-virgl.md) tests host texture
copies independently of the CPU-rendered desktop. See the [Phase 18 benchmarks](docs/phase18-performance.md)
for native and reduced-resolution 3D performance. [Phase 19](docs/phase19-graphics.md)
adds reusable textures, asynchronous rendering and a VirGL triangle demo.
The Mac test runs offscreen through UTM and prints the host renderer.
[Phase 20](docs/phase20-stability.md) covers CPU rendering benchmarks, memory
tracking, desktop crash recovery and interrupted file saves.

Run `gfxbench` from Terminal or the serial shell on ARM64 or native x86-64.
Version 1 uses the shared software renderer on a 320×240 offscreen surface.
One scene includes a clear and 32 opaque rectangles, 32 overlapping translucent
rectangles, and 32 antialiased lines. Each pass gets a warm-up and three timed
samples of at least 250 ms each. The score in scenes per second is the reciprocal
of the sum of the median pass times. Display presentation is outside the timer.
For repeatable comparisons, record the build profile, hardware or QEMU accelerator,
and whether the desktop was running alongside the benchmark.

### Git hook setup

Run `git config --local core.hooksPath .githooks` once per checkout to enable the
pre-commit size check. It checks staged content and rejects individual files
over 32 MiB. Both bundled QtClock packages fit within this limit.
