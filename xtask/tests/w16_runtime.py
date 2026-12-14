"""Run original multi-segment DLL and PCM playback fixtures in a disposable guest."""
from array import array
import math
from pathlib import Path
from struct import pack, pack_into
import sys
import tempfile
import time

from guest_serial import wait_for
from linux_qt import guest_session
from w16_fixture import build, helper, phase3
from yarixamp_mix import amplitude


def multi():
    dll = helper()[:256]
    pack_into("<HH", dll, 0x8c, 0x8001, 3)
    pack_into("<HH", dll, 0x94, 0, 1)
    pack_into("<H", dll, 0x9c, 3)
    pack_into("<H", dll, 0xa6, 88)
    dll[216:235] = b"\x06HELPER\0\0\x06ADDSEV\x01\0\0"
    dll[242:248] = bytes.fromhex("01 02 01 00 00 00")
    # Init writes 7 into BSS. The exported routine in segment two must
    # switch to the relocated data selector and read the initialized word.
    init = bytes.fromhex("c7 06 00 00 07 00 b8 01 00 cb")
    code = bytes.fromhex("1e 53 bb ff ff 8e db 03 06 00 00 5b 1f cb")
    pack_into("<12H", dll, 192, 16, len(init), 0, len(init),
              17, len(code), 0x100, len(code), 0, 0, 1, 16)
    return dll + init.ljust(16, b"\0") + code + pack("<HBBHHH", 1, 2, 0, 3, 3, 0)


def tone():
    pcm = bytes(round(128 + 80 * math.sin(i * math.pi / 8)) for i in range(4000))
    data = bytearray(128) + pcm
    pack_into("<HHIIHH", data, 16, 1, 1, 8000, 8000, 1, 8)
    pack_into("<HHI", data, 48, 128, 0, len(pcm))
    code = bytearray.fromhex("8c 1e 32 00")  # WAVEHDR.lpData selector
    records = []

    def call(ordinal, args):
        code.extend(bytes.fromhex(args + " 9a"))
        records.append(pack("<BBHHH", 3, 1, len(code), 1, ordinal))
        code.extend(bytes.fromhex("ff ff 00 00 85 c0 74 01 f4"))  # trap on error

    call(404, "1e 6a 08 6a ff 1e 6a 10" + " 6a 00" * 6)
    for ordinal in (406, 408, 407):
        call(ordinal, "ff 36 08 00 1e 6a 30 6a 20")
    call(405, "ff 36 08 00")
    code.append(0xcb)
    image = build(False)[:256]
    pack_into("<H", image, 0x9e, 1)
    image[220:230] = b"\0\x08MMSYSTEM"
    pack_into("<8H", image, 192, 16, len(code), 0x100, len(code), 32, len(data), 1, len(data))
    body = code + pack("<H", len(records)) + b"".join(records)
    assert len(body) <= 256
    return image + body.ljust(256, b"\0") + data


def run(arch, tmp):
    shared = tmp / "shared"
    shared.mkdir()
    (shared / "MULTI.EXE").write_bytes(phase3())
    (shared / "HELPER.DLL").write_bytes(multi())
    (shared / "PCM.EXE").write_bytes(tone())
    capture = tmp / "audio.wav"
    with guest_session(arch, profile="debug", shared=shared, audio=capture) as (guest, _, _):
        guest.stdin.write(b"w16run /shared/MULTI.EXE; echo $?\r")
        guest.stdin.flush()
        wait_for(guest, b"\n49" + (b"\n" if arch == "x86_64" else b"\r\n"))
        guest.stdin.write(b"w16run /shared/PCM.EXE && echo pcm-ok\r")
        guest.stdin.flush()
        wait_for(guest, b"\npcm-ok")
        time.sleep(0.5)
    samples = array("h", capture.read_bytes()[44:])[::2]
    blocks = [samples[i:i+4800] for i in range(0, len(samples)-4799, 4800)]
    peaks = [amplitude(b, 500) for b in blocks]
    assert sum(p > 500 and p > 3 * amplitude(b, 1500) for p, b in zip(peaks, blocks)) >= 2, peaks
    print(arch, "DLL initialized, 500 Hz PCM detected", round(max(peaks)))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(sys.argv[1] if len(sys.argv) > 1 else "aarch64", Path(directory))
