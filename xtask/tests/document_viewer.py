"""Check native previews, navigation and unmodified originals in a disposable guest."""
import argparse
import base64
from pathlib import Path
import subprocess
import time
import zlib
from zipfile import ZipFile, ZIP_DEFLATED

from linux_qt import guest_session, root, screenshot, wait_for


def pdf():
    objects = [b"<< /Type /Catalog /Pages 2 0 R >>",
               b"<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 /MediaBox [0 0 640 400] >>",
               b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    for number, color in enumerate(["0.12 0.35 0.65", "0.10 0.55 0.35"], 1):
        objects.append(b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 3 0 R >> >> "
                       b"/Contents %d 0 R >>" % (number*2+3))
        content = zlib.compress((f"{color} rg 30 215 580 145 re f 1 g BT /F1 34 Tf "
                                 f"55 275 Td (YarixOS   /   Page {number}) Tj ET").encode())
        filters = b"/FlateDecode"
        if number == 2:
            content = base64.a85encode(content) + b"~>"
            filters = b"[/ASCII85Decode /FlateDecode]"
        objects.append(b"<< /Filter %s /Length %d >>\nstream\n" % (filters, len(content))
                       + content + b"\nendstream")
    data = b"%PDF-1.4\n"
    offsets = []
    for i, obj in enumerate(objects, 1):
        offsets.append(len(data))
        data += b"%d 0 obj\n" % i + obj + b"\nendobj\n"
    start = len(data)
    data += b"xref\n0 8\n0000000000 65535 f \n"
    for offset in offsets:
        data += b"%010d 00000 n \n" % offset
    return data + b"trailer\n<< /Root 1 0 R /Size 8 >>\nstartxref\n%d\n%%%%EOF\n" % start


def fixtures(tmp):
    (tmp / "sample.pdf").write_bytes(pdf())
    (tmp / "sample.csv").write_text('Name,Region,Count\r\n"One, two",Europe,25\r\nThree,Asia,34')
    (tmp / "sample.tsv").write_text("Name\tAmount\nItem\t12")
    for ext, folder, part, item, kind in [
            ("pptx", "ppt", "presentation", "slides/slide", "sldId"),
            ("xlsx", "xl", "workbook", "worksheets/sheet", "sheet")]:
        with ZipFile(tmp / ("sample." + ext), "w", ZIP_DEFLATED) as z:
            z.writestr(f"{folder}/{part}.xml", f'<{part} xmlns:r="urn:r">'
                       f'<{kind} name="First" r:id="a"/><{kind} name="Second" r:id="b"/></{part}>')
            z.writestr(f"{folder}/_rels/{part}.xml.rels", '<Relationships>'
                       f'<Relationship Id="a" Target="{item}2.xml"/>'
                       f'<Relationship Id="b" Target="{item}1.xml"/></Relationships>')
            if ext == "xlsx":
                z.writestr("xl/sharedStrings.xml", "<sst><si><t>Revenue</t></si></sst>")
            for i, color in enumerate(["198557", "2059A6"], 1):
                if ext == "pptx":
                    content = (f'<sld><sp><off x="0" y="0"/><ext cx="12192000" cy="6858000"/>'
                               f'<srgbClr val="{color}"/></sp><sp><txBody><p><rPr sz="3600">'
                               f'<srgbClr val="FFFFFF"/></rPr><t>Slide {3-i}</t></p></txBody></sp></sld>')
                else:
                    content = ('<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c>'
                               f'<c r="C1"><f>100*{i}</f><v>{100*i}</v></c></row></sheetData></worksheet>')
                z.writestr(f"{folder}/{item}{i}.xml", content)


def verify(arch, output):
    tool = root / "target/debug/examples/yarix-fs"

    def seed(disk):
        fixtures(disk.parent)
        for path in disk.parent.glob("sample.*"):
            subprocess.run([tool, "put", disk, path, "/" + path.name], check=True)

    with guest_session(arch, seed=seed, memory=768) as (guest, monitor, tmp):
        def command(line, marker):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()
            wait_for(guest, marker.encode())

        def key(name):
            monitor.sendall(f"sendkey {name} 80\n".encode())
            time.sleep(1)

        for ext in ("pdf", "pptx", "xlsx", "csv", "tsv"):
            path = "/data/sample." + ext
            command("open --explain " + path, "handler: Document Viewer")
            command("open " + path + " && echo start$((1+3))", "start4")
            time.sleep(4)
            for i in range(1 if ext in ("csv", "tsv") else 2):
                if i:
                    key("pgdn")
                frame = tmp / f"{arch}-{ext}-{i}.ppm"
                pixels = screenshot(monitor, frame)
                if output:
                    (output / frame.name).write_bytes(frame.read_bytes())
                if ext in ("pdf", "pptx"):
                    blue = pixels.count(bytes.fromhex("2059a6")) + pixels.count(bytes.fromhex("1f59a6"))
                    green = pixels.count(bytes.fromhex("198557")) + pixels.count(bytes.fromhex("1a8c59"))
                    if (green if i else blue) < 5000:
                        raise RuntimeError(f"{ext} page {i+1}: unexpected colors {blue} {green}")
                if i and pixels == first:
                    raise RuntimeError(f"{ext} navigation did not change the display")
                first = pixels
            key("alt-f4")
            print(arch, ext, "passed", flush=True)
        guest.kill()
        guest.wait()
        for path in tmp.glob("sample.*"):
            subprocess.run([tool, "get", tmp / "data.img", "/" + path.name, tmp / "copy"], check=True)
            if path.read_bytes() != (tmp / "copy").read_bytes():
                raise RuntimeError(f"Modified {path.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    verify(args.arch, args.output)
