# NetSurf HTML support for Browser

Browser passes decoded UTF-8 documents to a fresh native `/bin/netsurf-dom` process.
The worker builds the HTML5 document tree with Hubbub and LibDOM from NetSurf 3.11.
Browser consumes a length-prefixed stream of element, attribute and text records
from the completed tree. This lets it lay out HTML with implied elements, repaired
nesting and reordered table children. YarixOS still handles networking, CSS,
layout, drawing, and user interaction. Scripting is disabled.

Both system images install a packaged worker without downloading build dependencies.
To rebuild the packages, prepare the native Qt SDK headers for each architecture
and run the following from the repository root with Clang, gperf and Perl installed.

```sh
python3 ports/netsurf/rebuild.py aarch64
python3 ports/netsurf/rebuild.py x86_64
```

After building the guest images, exercise Browser's normal navigation path in QEMU.

```sh
python3 xtask/tests/netsurf_guest.py aarch64
python3 xtask/tests/netsurf_guest.py x86_64
```

The four upstream library licenses ship in `/licenses/netsurf`.
