"""Export unsaved text, inspect the PDF and reopen both pages on a disposable disk."""
import argparse
from pathlib import Path
import re
import subprocess
import time

from guest_serial import root, wait_for
from linux_qt import guest_session, screenshot


def verify(arch, output):
    tool = root / "target/debug/examples/yarix-fs"
    original = ("YarixOS document — Привет!\n"
                + "".join(f"Line {i} of the guest PDF test.\n" for i in range(1, 81))
                + "Final text")

    def seed(disk):
        src = disk.parent / "draft.txt"
        src.write_text(original, encoding="utf-8")
        subprocess.run([tool, "put", disk, src, "/draft.txt"], check=True)

    with guest_session(arch, seed=seed, memory=768) as (guest, monitor, tmp):
        def command(line, marker):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()
            wait_for(guest, marker.encode())

        def key(name, delay=0.3):
            monitor.sendall(f"sendkey {name} 75\n".encode())
            time.sleep(delay)

        command("/Applications/FocusWriter.app/bin/focuswriter /data/draft.txt &", "] /Applications/FocusWriter.app/bin/focuswriter")
        # A serial job ID only confirms process creation. Allow the window
        # to finish launching before sending any keyboard input.
        time.sleep(9 if arch == "x86_64" else 5)
        for name in ("ctrl-end", "w", "o", "r", "d"):
            key(name)
        key("ctrl-shift-p", 1.5)
        key("esc", 1)
        command("test ! -f /data/draft.pdf && echo cancel$((2+2))", "cancel4")
        key("ctrl-shift-p", 1.5)
        key("ret", 2)
        command("open --explain /data/draft.pdf", "handler: Document Viewer")
        command("open /data/draft.pdf && echo view$((4+3))", "view7")
        time.sleep(4)
        first = screenshot(monitor, tmp / "first.ppm")
        key("pgdn", 1.5)
        second = screenshot(monitor, tmp / "second.ppm")
        if first == second:
            raise RuntimeError("Exported PDF did not navigate to the second page")
        command("sync && echo synced$((2+3))", "synced5")
        guest.kill()
        guest.wait()
        for suffix in ("pdf", "txt"):
            subprocess.run([tool, "get", tmp / "data.img", "/draft." + suffix,
                            tmp / ("saved." + suffix)], check=True)
        if (tmp / "saved.txt").read_bytes() != original.encode():
            raise RuntimeError("Export modified the editable source")
        pdf = (tmp / "saved.pdf").read_bytes()
        if not (pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF")
                and len(re.findall(rb"/Type\s*/Page\b", pdf)) == 2 and b"/ToUnicode" in pdf):
            raise RuntimeError("Expected two complete pages with embedded text mappings")
        # Optional independent validation on hosts with PyMuPDF.
        try:
            import pymupdf
        except ImportError:
            pass
        else:
            with pymupdf.open(stream=pdf, filetype="pdf") as document:
                text = "".join(page.get_text() for page in document)
                if document.is_repaired or text != original + "word\n":
                    raise RuntimeError("Exported text differs from the edited document")
        if output:
            for name in ("first.ppm", "second.ppm", "saved.pdf"):
                (output / (arch + "-" + name)).write_bytes((tmp / name).read_bytes())
        print(arch, "PDF export and preview passed", len(pdf), "bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    verify(args.arch, args.output)
