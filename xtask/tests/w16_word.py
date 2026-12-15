"""Reassemble a local Word 6 NE executable from 1.44 MB FAT12 media for probing."""
from pathlib import Path
import argparse
import os
import subprocess
import tempfile
import zlib

ROOT = Path(__file__).resolve().parents[2]


def files(path):
    img = path.read_bytes()
    if len(img) != 1474560 or img[11:14] != b'\x00\x02\x01':
        raise ValueError("Expected 1.44 MB FAT12")
    def number(pos, size=2):
        return int.from_bytes(img[pos:pos+size], "little")
    root = (number(14) + img[16]*number(22))*512
    data = root + number(17)*32
    for i in range(root, data, 32):
        if img[i] in (0, 229) or img[i+11] & 24:
            continue
        name = img[i:i+8].decode().strip() + "." + img[i+8:i+11].decode().strip()
        size, cluster = number(i+28, 4), number(i+26)
        buf, seen = bytearray(), set()
        while len(buf) < size:
            at = data + (cluster-2)*512
            if cluster in seen or cluster < 2 or at+512 > len(img):
                raise ValueError("Invalid FAT chain")
            seen.add(cluster)
            buf.extend(img[at:at+512])
            v = number(number(14)*512 + cluster*3//2)
            cluster = (v >> (4 if cluster % 2 else 0)) & 4095
        yield name, bytes(buf[:size])


def expand(raw):
    if raw[:10] != b"KWAJ\x88\xf0\x27\xd1\x04\x00":
        raise ValueError("Expected MSZIP")
    pos = int.from_bytes(raw[10:12], "little")
    out = bytearray()
    while pos < len(raw):
        size = int.from_bytes(raw[pos:pos+2], "little")
        pos += 2
        if not size:
            break
        if raw[pos:pos+2] != b'CK':
            raise ValueError((pos,size,raw[pos:pos+8]))
        dec = zlib.decompressobj(-15,zdict=bytes(out[-32768:]))
        out.extend(dec.decompress(raw[pos+2:pos+size],32769))
        if not dec.eof or len(out)>4194304:
            raise ValueError("Invalid MSZIP block")
        pos += size
    return bytes(out)


def prepare(folder, destination):
    media = dict(pair for disk in sorted(folder.glob('DISK??.IMG')) for pair in files(disk))
    exe = b''.join(expand(media[f'WINWORD.E{i}_']) for i in range(1,4))
    if exe[:2]!=b'MZ' or exe[int.from_bytes(exe[60:64],'little'):][:2]!=b'NE':
        raise ValueError("Invalid program")
    binaries = {"WINWORD.EXE": exe, "W16RUN.REG": expand(media["WINWORD6.RE_"])}
    for stem in ("WWINTL", "SDM", "STORAGE", "OLE2", "OLE2DISP", "COMPOBJ", "WORDRES"):
        binaries[stem + ".DLL"] = expand(media[stem + ".DL_"])
    for name, blob in binaries.items():
        (destination / name).write_bytes(blob)
        print(name, len(blob))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--media", type=Path, help="directory containing DISK??.IMG")
    parser.add_argument("--output", type=Path, help="stage files in a new directory")
    args = parser.parse_args()
    folder = args.media or next((ROOT / "Shared").glob("Microsoft Word 6.0*"), None)
    if not folder:
        parser.error("provide --media with the Word 6 disk images")
    with tempfile.TemporaryDirectory() as tmp:
        destination = args.output or Path(tmp)
        if args.output:
            destination.mkdir()
        prepare(folder, destination)
        if not args.output:
            subprocess.run(
                ["cargo", "test", "-p", "yarixos-w16", "--test", "word", "--", "--ignored"],
                env=dict(os.environ, W16_WORD_DIR=str(destination.resolve())),
                cwd=ROOT,
                check=True,
            )
