# CPython for YarixOS

The guest runs Debian Bookworm's CPython 3.11.2 through the existing Linux
ABI on ARM64 and x86-64. The native `python3` command reuses the linuxrun
launcher, supplies the absolute interpreter name and disables bytecode
cache writes. The Linux shell can run `/linux/bin/python3` directly.
No host Python installation is needed to build an image or run guest code.

The ready-to-use files in `packages/` include the architecture-specific
interpreter and zlib, plus one compressed archive of standard library
sources. The image builder expands these under `/linux/lib/python3.11`.
The installed runtime adds about 17 MiB to the system image. The guest
also uses the existing glibc, libm and Expat libraries.

## Interactive input

Run `python3` in Terminal. The Linux runtime uses CPython's
`PyOS_ReadlineFunctionPointer` hook for interactive input. It echoes typed
characters, accepts Return or LF, handles Backspace and Ctrl+U, and treats
Ctrl+D on an empty line as EOF. Script files and piped input continue to
use CPython's standard streams. This basic editor has no command history.
The hook lives in `ports/linux-runtime/python-input.c` and is built into
the desktop shim for each architecture.

## Repack from upstream

Run `python3 ports/python/package.py` with host Python 3.15 and bsdtar.
The script downloads the pinned .deb files over HTTPS and checks each
file against SHA256SUMS. Debian may remove superseded security builds.
Update the package names and checksums together when upgrading.

- [Debian CPython package and sources](https://packages.debian.org/bookworm/python3.11-minimal)
- [Debian zlib package and sources](https://packages.debian.org/bookworm/zlib1g)

The CPython binaries and minimal library come from the Debian security
build 3.11.2-6+deb12u9. Additional pure Python sources come from the
matching libpython3.11-stdlib package. Architecture-specific sysconfig
data, loadable extensions, pip, Tk and development files are omitted.
Some modules consequently lack dependencies, including ssl and sqlite3.
The two copyright files under `packages` are installed in `/licenses`.

## Verify

After building the native images and host filesystem tool, run
`python3 xtask/tests/python_guest.py aarch64` and
`python3 xtask/tests/python_guest.py x86_64`. Add `--bios` for SeaBIOS.
The tests use a disposable writable guest volume.
