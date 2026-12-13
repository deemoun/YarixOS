"""Exercise document dispatch and a native FocusWriter DOCX and ODT round trip."""
import argparse
import subprocess
import time
import xml.etree.ElementTree as ET
from zipfile import ZipFile, ZIP_DEFLATED, ZIP_STORED

from guest_serial import root, wait_for
from linux_qt import guest_session


def verify(arch, extension):
    tool = root / "target/debug/examples/yarix-fs"

    def seed(disk):
        def put(name, parts):
            path = disk.parent / name
            with ZipFile(path, "w", ZIP_DEFLATED) as archive:
                for entry, data in parts.items():
                    archive.writestr(entry, data, ZIP_STORED if entry == "mimetype" else ZIP_DEFLATED)
            subprocess.run([tool, "put", disk, path, "/" + name], check=True)

        put("draft.docx", {"word/document.xml": (
            '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
            '<w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>')})
        put("draft.odt", {"mimetype": "application/vnd.oasis.opendocument.text", "content.xml": (
            '<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
            'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">'
            '<office:body><office:text><text:p>Hello</text:p></office:text></office:body>'
            '</office:document-content>')})
        rich = disk.parent / "draft.rtf"
        rich.write_bytes(br"{\rtf1\ansi Hello}")
        subprocess.run([tool, "put", disk, rich, "/draft.rtf"], check=True)
        put("slides.pptx", {"ppt/presentation.xml": "<test/>"})
        put("invalid.odt", {"content.xml": "<test/>"})
        put("ordinary.docx", {"notes.txt": "not a document"})
        put("mixed.docx", {"word/document.xml": "", "AndroidManifest.xml": ""})

    with guest_session(arch, seed=seed, memory=1024) as (guest, monitor, tmp):
        def command(line, marker):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()
            wait_for(guest, marker.encode())

        for name, handler in [("draft.rtf", "FocusWriter"), ("draft.docx", "FocusWriter"), ("draft.odt", "FocusWriter"),
                              ("invalid.odt", "Archive Viewer"),
                              ("ordinary.docx", "Archive Viewer"), ("slides.pptx", "Document Viewer"),
                              ("mixed.docx", "APK Inspector")]:
            command("open --explain /data/" + name, "handler: " + handler)

        command(f"open /data/draft.{extension} && echo started$((2+2))", "started4")
        time.sleep(5)
        for key in ("ctrl-end", "w", "o", "r", "d", "ctrl-shift-p", "ret", "ctrl-s", "alt-f4"):
            monitor.sendall(f"sendkey {key} 75\n".encode())
            time.sleep(1.5 if key in ("ctrl-shift-p", "ret", "ctrl-s", "alt-f4") else 0.3)
        command("open --explain /data/draft.pdf", "handler: Document Viewer")
        command("sync; echo done$((1+2))", "done3")
        guest.kill()
        guest.wait()
        subprocess.run([tool, "ls", tmp / "data.img", "/.local/share/FocusWriter/Cache/Files"],
                       check=True, stdout=subprocess.DEVNULL)
        exported = tmp / "draft.pdf"
        subprocess.run([tool, "get", tmp / "data.img", "/draft.pdf", exported], check=True)
        if not exported.read_bytes().rstrip().endswith(b"%%EOF"):
            raise RuntimeError("Incomplete PDF export")
        saved = tmp / f"saved.{extension}"
        subprocess.run([tool, "get", tmp / "data.img", f"/draft.{extension}", saved], check=True)
        with ZipFile(saved) as archive:
            part, tag = ("word/document.xml", "}t") if extension == "docx" else ("content.xml", "}p")
            doc = ET.fromstring(archive.read(part))
            content = "".join("".join(node.itertext()) for node in doc.iter() if node.tag.endswith(tag))
            if content != "Helloword":
                raise RuntimeError(f"unexpected document text {content!r}")
        print(arch, extension, "FocusWriter dispatch, PDF export and round trip passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    args = parser.parse_args()
    for extension in ("docx", "odt"):
        verify(args.arch, extension)
