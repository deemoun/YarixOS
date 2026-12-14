# Native shared libraries and Qt

The first YarixOS native link ABI allows one fixed-address provider per
executable. It works independently of LinuxRun. Its first provider combines
the Qt modules, plugins, Hunspell and SDK runtime needed by FeatherPad and
FocusWriter. The two clients retain distinct entry points, constructors,
resources and application code.

## Link and load

The build reads the final Ninja commands to separate each program's object
files from the common Qt and SDK inputs. LLD performs a partial link per
client and a garbage-collected, fixed-address link of the provider. The
provider begins 64 MiB above the normal executable base. The linker builds a
sorted function address table in read-only memory. Each executable imports
only its own references. The static links are retained as build inputs and
for standalone images.

- On ARM64 branch-only references use small indirect branches through the
  provider table. Address-taken functions and data use prebound addresses so
  Qt can compare signal pointers.
- On x86_64 large-model function GOT slots carry a high-bit marker and an
  export index. The client startup resolves these slots in private memory
  before constructors run. Non-GOT references remain prebound.
- Both images are fixed-address ELF64 ET_EXEC. Two OS-specific program
  header types replace a reserved 80-byte build-id note. Type 0x6f595201
  provides a library and 0x6f595202 requires one. Bytes 16 through 47
  contain a NUL-padded library basename. Bytes 48 through 79 contain a
  common SHA-256 build ID derived from the original linked library.
  This is a compatibility check. Image integrity is a separate responsibility.
- Spawn validates the two ELF layouts and matching IDs before mapping.
  It resolves only immutable /lib entries. Directory traversal, nested
  dependencies, overlapping pages and direct launches of the provider are
  rejected. ARM64 reuses physical image VMOs. x86_64 shares immutable
  frames across live address spaces and releases them after the last owner
  exits. System Monitor includes those shared pages in memory accounting.
- The SDK starts once per process, registers any exception-enabled client
  unwind frames and runs its constructors before calling the editor.

No general ELF interpreter, runtime symbol search, dlopen or third-party
Linux shared object support is provided by this ABI. A changed provider
requires relinking the set. Update both clients and the library together.

See [measured results and raw data](../../../docs/phase9-performance.md).

## Reproducing the comparison

Use [the port setup](../README.md) to stage both applications. Run from
the repository root. Keep the same QEMU configuration and host load across
runs. The commands below leave shared images installed.

```sh
YARIX_STATIC_QT=1 cargo xtask build --release
YARIX_STATIC_QT=1 ./build-x86.sh --native --both
python3 xtask/tests/qt_bench.py aarch64 --output /tmp/static-arm.json
python3 xtask/tests/qt_bench.py x86_64 --output /tmp/static-x86.json
cargo xtask build --release
./build-x86.sh --native --both
python3 xtask/tests/qt_bench.py aarch64 --output /tmp/shared-arm.json
python3 xtask/tests/qt_bench.py x86_64 --output /tmp/shared-x86.json
python3 xtask/tests/qt_shared.py aarch64
python3 xtask/tests/qt_shared.py x86_64
```

The dedicated guest check tries a mismatched client, launches both editors
together, saves separate documents, closes FocusWriter, then verifies that
FeatherPad still saves. The editor, PDF and document viewer tests cover
menus, keyboard input, export and document handling.
