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
RTF, misleading extensions, APKs and presentation archives.

## PDF export

Use **File → Export as PDF** or **Ctrl+Shift+P**. The dialog proposes the
current document name with a .pdf extension. New documents default to
/data/Untitled.pdf. Page Setup controls paper size, orientation and margins.

The exporter lays out a private copy of the current editor contents, including
unsaved edits, at 96 DPI and streams pages to Qt's PDF writer. Text stays
selectable. QSaveFile commits the output after rendering finishes. Exporting
does not save the editable document or switch the editor to the PDF.

Run `python3 xtask/tests/pdf_export.py aarch64` and substitute `x86_64` for
the second guest. Pass `--output` with an existing directory to keep the
exported PDF and guest previews for independent checks. When PyMuPDF is
installed on the test host, the test also verifies every line of extracted
text against the unsaved editor contents. The guest has no PyMuPDF dependency.

## Document Viewer

Double-click a document in Files or run `open /data/report.pdf`. The image
builder detects viewer-enabled builds. Rebuild FocusWriter and regenerate the
image to upgrade an existing port. The shared opener passes `--view PATH`
to the same executable, bypassing editor sessions and save operations.
There is no additional runtime, service or network dependency.

Use Previous, Next or Page Up and Page Down to switch pages, slides and
worksheets. Use F11 for full screen and Fit to refit after resizing.

- PDF previews support basic text, paths, rectangles, JPEG images, Flate,
  ASCII85 and compressed object dictionaries. Embedded fonts, custom character
  maps, rotation, advanced graphics, encryption and forms can produce missing
  or inaccurate content. Use a full PDF reader for fidelity-sensitive work.
- PPTX previews follow presentation relationships and show positioned text,
  simple fills and embedded pictures. Master styles, charts, transitions and
  animations are omitted. Legacy binary PPT and XLS files are unsupported.
- XLSX previews show raw values, shared strings and cached formula results.
  Dates can appear as serial numbers. No macros or formulas run. CSV and TSV
  support UTF-8, quoted fields, doubled quotes and embedded line breaks.

Inputs are limited to 32 MiB (8 MiB for delimited text). The viewer loads one
slide or sheet at a time and limits individual XML parts to 12 MiB. The table
uses sparse storage with limits of 100,000 rows, 1,024 columns and 100,000
populated cells. The PDF parser indexes objects in memory and rasterizes the
current page. These previews are intended for small documents.

Run `python3 xtask/tests/document_viewer.py aarch64` or substitute `x86_64`
to exercise both document activation and navigation on a disposable disk.
Pass `--output` with an existing directory to inspect guest screenshots.
