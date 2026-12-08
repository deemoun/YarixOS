# YarixOS

YarixOS is Dmitry Yarygin’s personal fork of vibeOS, an ARM64 operating system written in Rust.
It boots to a graphical desktop on QEMU’s `virt` machine. The kernel, compositor, file manager,
terminal and shell are all part of this workspace.

![Desktop with Terminal, System Monitor and Calculator](docs/screenshots/desktop.png)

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

## Build and run

In the **Draft YarixOS release** workflow, the default **latest** choice uses the highest version in the workspace, Git tags, or GitHub releases. If a tag or release already occupies that version, it selects the next free patch. Rerunning a job that already created its draft reuses that draft. You can also select **patch**, **minor**, or **major** explicitly.

Install Rust via rustup, Clang (for the C utilities), and QEMU (on macOS, `brew install qemu`). From the checkout,
run `./run.sh` to compile the kernel and userspace, assemble the system image and open the desktop.
Rustup fetches the pinned toolchain and cross-compilation targets on first use.

```sh
./run.sh                   # boot to the desktop in a QEMU window
./run.sh --theme dark      # ... with the dark theme
./run.sh --share ~/APKs     # use this host folder as /shared
./run.sh --headless        # serial console only: a shell in your terminal
./run.sh --webui           # print the URL for the headless graphical desktop
./run.sh --ssh --ssh-key KEY.pub    # an ed25519 public key; then: ssh -p 2222 yarix@127.0.0.1
cargo xtask screenshot out.png    # boot headless and save the screen
```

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

## Write a desktop app

Build a native Rust window with the [YarixOS SDK](docs/sdk.md). The Counter app is a working starter.

## How light it is

Upstream vibeOS measurements on the release build, QEMU with HVF on Apple Silicon, 1 CPU, 512 MiB of RAM:

| | |
|---|---|
| Kernel image | 739 KiB |
| Whole system image (42 programs, fonts, CA roots) | 10.8 MiB |
| Kernel entry to the first desktop frame on screen | 10 ms |
| RAM in use, idle desktop | 11 MiB |
| RAM in use with terminal, system monitor and calculator open | 30 MiB |
| Third-party crates | 0 |
| Lines of Rust | about 259,000 (kernel 34k, libraries 141k, programs 68k, build tool 14k) |

Nothing polls and nothing spins: idle CPUs sleep in `wfi`, the scheduler is tickless, and
I/O is driven by interrupts and events. The compositor redraws only damaged rectangles.

## What is inside

**Kernel** — a small monolithic kernel with a handle-based object model (processes, threads,
memory objects, channels, files, sockets; rights on every handle).
- Preemptive SMP scheduler with per-CPU run queues, fair-share virtual runtime and work
  stealing.
- Virtual memory with W^X everywhere, a buddy allocator and a slab heap with per-CPU caches.
- Hardware found through the device tree: PL011, GICv2/v3, ARM generic timer, PSCI, PL031,
  virtio (gpu, input, blk, net, rng) over MMIO or PCI with MSI-X.
- Two boot paths: QEMU `-kernel`, or UEFI with its own loader on a GPT disk image.

**Terminal browser**

Open **Links Browser** from the launcher or double-click an HTML document in Files. Run `links` for the built-in start page, `links URL` to browse, or `links -dump FILE` to write formatted text to stdout. Tab selects a link, Enter opens it, and **b** goes back. The Links 2.25 text renderer supports HTML tables and relative links. The native frontend uses YarixOS HTTP and TLS.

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
  resize, tile, maximise and minimise; light and dark themes; UI scaling from 100 % to 200 %.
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

## Tests

```sh
cargo xtask test      # boot headless: kernel self-tests, then the userspace suite
cargo xtask e2e       # boot headless: check screen pixels and injected input end to end
cargo xtask fstest    # persistence across reboots and power cuts
cargo test -p vibe-gfx    # host unit tests of a pure library (same for the others)
```

There are about 1,000 host unit tests, 150 kernel self-tests, a userspace suite that runs in
the guest and end-to-end tests that drive the desktop with injected mouse and keyboard input
and compare pixels. All of it is hermetic: the network tests talk to small servers that the
build tool starts on the host's loopback address, and nothing reaches the Internet.

## Working on YarixOS

Start in `user/files/` for the file manager, `libs/wm/` for desktop behaviour, or `kernel/`
for the kernel. The [contributor guide](AGENTS.md) maps the rest of the workspace and documents
the ABI, build commands and tests.

## Limits

This is a demonstration, not a product.

- It runs on QEMU's `virt` machine only. No real hardware has been tried.
- One IPv6 prefix and default router per interface. IPv6 fragmentation, extension headers and DHCPv6 are unsupported. TLS 1.3 client only; one user and no file permissions.
- The cryptography follows the constructions of audited libraries and is heavily tested, but
  it has not been audited itself. Do not trust it with real secrets.
- The shell is bash-like, not bash: no arrays, and variables are never split into words.

## Licence

The code is under the [MIT licence](LICENSE). The fonts baked into the image, Lato and Source
Code Pro, are under the SIL Open Font License 1.1 (see `assets/fonts`).

## Directory Navigator

Open **Directory Navigator** from the launcher or type `dn` in Terminal. The guest uses DN’s classic palette and three-column Brief view. Tab switches panes, Up/Down selects a neighboring entry, Left/Right moves by one column, and Enter opens the selected folder or launches a native executable. Desktop apps open their own windows, and command-line programs open in a separate terminal. Press T for the built-in Tetris game, then Q to return to the same panels. Q in the browser exits.

Cargo compiles the guest ports of [Directory Navigator](https://github.com/deemoun/Directory-Navigator) 1.1.21 (panel layout and game) and Turbo Vision 4.2.0 (list state and Unicode cell renderer) into the native ARM64 executable. The adapter for terminal I/O and file access lives in `user/dn`. See the [port sources and build details](ports/README.md). The game is based on work by RIT Research Labs. Based on TinyWeb Server by RIT Research Labs. [Distribution notices](assets/licenses/dn.txt).

### Calculator application bundle

Open **Applications** in the Files sidebar and double-click **Calculator.app**. In Directory Navigator, Enter opens the app and O browses its contents. Files also offers **Show Package Contents** in the app's context menu.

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

Run `ys /examples/web.ys` in the guest to follow a local link, then POST the sample message “Hello from YarixScript” to https://httpbin.org/post and print the request, HTTP status and rendered echo response. The second step requires networking. Left-click the panel’s network arrows or choose **Show requests** in Network settings to open System Monitor’s live Network tab. Recent packets shows the latest 32 incoming, outgoing and loopback packets, including ping requests and replies. Select a packet to inspect retained traffic for that exchange. Previous and Next page through captured HTTP/1 text and the complete packet bytes in hexadecimal and ASCII. TLS packets show their encrypted wire bytes. In **HTTP and HTTPS exchanges**, click **Start capture** before running a built-in HTTP client, then select its exchange to see **Request** and **Response** side by side. Each pane pages independently. Capture includes sensitive headers and bodies in memory, retains eight exchanges and up to 1 MiB per side, and marks truncation. **Stop and clear** erases these records. Response capture includes the body bytes the client actually reads. The tab also keeps the latest 12 HTTP client events and lists current connected sockets. A web script uses a headless Links page. Opening a page, clicking a link, and submitting a form each wait for redirects, the response body, and rendering before the next line runs.

```text
let page = web("/share/links/index.html")
page.link("Keyboard shortcuts").click()
page.should_see("Open selected link")
expect page.url().ends_with("/keys.html")
```

`web()` accepts HTTP(S) addresses and guest files. Link locators use the rendered label with whitespace normalized and resolve against the current page on each click. Missing or ambiguous matches fail the script. For ordinary HTML forms, use `page.fill("q", "YarixOS")` to set the text control named `q` and `page.submit("Search")` to activate the submit control with value `Search`. GET and URL-encoded POST are supported. `page.text()` returns the rendered page, including HTTP error pages. `page.status()` returns the final HTTP status as text. `page.requests()` lists the method, URL and response status for each hop of the latest navigation. Both return empty text for local files. The desktop panel’s up and down arrows light up when the guest network interface sends or receives packets during a sampling interval. Links processes static HTML; JavaScript-driven applications, cookies, file uploads, and multipart forms are outside this backend.

### Dual-pane Files

Files starts with one pane. Use **More → Dual pane** or **F3** to split the current window. Drag the center divider to adjust the pane widths. Click a pane to direct the address bar, sidebar, and keyboard commands to that folder. Drag a file, folder, or group of selected rows to the opposite pane to copy into its displayed folder. For a move, use Cut and Paste. **Settings → Files → Open in dual-pane mode** sets the default for new windows.

### Desktop shortcuts

The Y-chip Start button opens the launcher. Right-click an app there to pin it beside Start. Files and Terminal are pinned on a fresh desktop. A running app uses its pin as its task button. Click to focus or restore its window, or click the focused app to minimize it. Right-click the pin to remove it.

Search in **Settings** by feature, such as “volume”, “DNS”, or “dual pane”. **Sound** and the panel speaker control share the same output volume. Desktop preferences, including volume and ordered Quick Launch pins, are saved in `/data/etc/desktop.conf`. Files saves its default layout under `/data/AppSettings/com.yarixos.files/`. Earlier pin lists and Files preferences are read automatically.

Right-click the desktop background and choose **Settings** or **Display Settings** to open the corresponding Settings page. Double-click **Home** on the desktop to open your home folder in Files. To add another icon, right-click a folder, application, or document in Files and choose **Add to Desktop**. Double-click the shortcut to open it. Right-click the icon and choose **Remove Shortcut** to remove just the link. Custom shortcuts are saved in `/data/home/Desktop/` and survive reboot.
