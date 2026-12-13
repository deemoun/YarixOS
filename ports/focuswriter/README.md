# FocusWriter 1.8.11 for YarixOS

This optional native app uses the [Qt 6 SDK](../qt/README.md) and Hunspell
builds used by FeatherPad. Prepare them for each target first. From the repo
root, run the matching commands.

```sh
ports/focuswriter/build.sh aarch64
cargo xtask build --release
python3 xtask/tests/focuswriter.py aarch64

ports/focuswriter/build.sh x86_64
./build-x86.sh --native --both
python3 xtask/tests/focuswriter.py x86_64
```

The script downloads the [upstream source from Debian](https://deb.debian.org/debian/pool/main/f/focuswriter/focuswriter_1.8.11.orig.tar.xz),
checks SHA-256 and applies yarix.patch. The image builder includes the app
when target/focuswriter/native-ARCH/focuswriter exists. Keep the corresponding
patched source directory for the symbols, two solid-color themes, COPYING
and CREDITS. FocusWriter is GPL-3.0-or-later. Keep corresponding source and
build instructions available when distributing images.

Launch from Accessories or run
`/Applications/FocusWriter.app/bin/focuswriter /data/draft.txt`.
Files and `open` check RTF headers and the expected XML entries in DOCX and
ODT archives. Plain text keeps its usual handler. Use copies of complex
documents. FocusWriter can drop unsupported content and layout when saving.

The port starts windowed and uses Qt's built-in codecs. It omits typewriter
audio, translation catalogs, external iconv codecs, background image color
sampling and single-instance forwarding. Avoid concurrent edits to the same
file. No spelling dictionaries are bundled.

The guest test opens minimal text fixtures, edits them with keyboard events
and checks the resulting ZIP and XML on the host. It also tests dispatch of
RTF, misleading extensions, APKs and presentation archives. PDF viewing
and presentation rendering remain separate future handlers. A PPTX contains
ppt/presentation.xml and must never be treated as an editable word document.
