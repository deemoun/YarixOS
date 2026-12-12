"""Small synthetic SSDT for native boot tests. No host battery is consulted."""
import struct


def package(op, body):
    if len(body) < 63:
        return op + bytes([len(body) + 1]) + body
    length = len(body) + 2
    return op + bytes([0x40 | (length & 15), length >> 4]) + body


def values(*items):
    return package(b"\x12", bytes([len(items)]) + b"".join(
        b"\x0c" + struct.pack("<I", i) if isinstance(i, int) else i for i in items))


def method(name, result):
    return package(b"\x14", name + b"\0\xa4" + result)


def fixture():
    text = b"\x0dTEST\0"
    hid = b"\x08_HID\x0dPNP0C0A\0"
    bif = values(0, 50000, 40000, 1, 11000, 3000, 2000, 1, 1, *([text] * 4))
    bix = values(0, 1, 5000, 4000, 1, 11000, 300, 200, 100, 95000,
                 5, 1, 5, 1, 1, 1, *([text] * 4))
    bat0 = (b"BAT0" + hid + method(b"_STA", b"\x0a\x1f") +
            b"\x08INFO" + bif + method(b"_BIF", b"INFO") +
            method(b"_BST", values(2, 6700, 30000, 11400)))
    bat1 = (b"BAT1\x08_HID\x0c\x41\xd0\x0c\x0a" +
            method(b"_BIX", bix) + method(b"_BST", values(1, 850, 2000, 10900)))
    absent = b"BAT2" + hid + method(b"_STA", b"\x0a\x0f")
    unknown = b"BAT3" + hid + method(b"_BIF", bif) + method(b"_BST", values(1, 0, 0xffffffff, 0))
    # Store 20000 + ((Timer >> 24) & 1) * 10000 into BSTA[2].
    expr = (b"\x72\x77\x7b\x7a\x5b\x33\x0a\x18\x00\x01\x00" +
            b"\x0b" + struct.pack("<H", 10000) + b"\x00\x0b" +
            struct.pack("<H", 20000) + b"\x00")
    live = (b"BAT4" + hid + method(b"_BIF", bif) + b"\x08BSTA" +
            values(1, 500, 0, 11000) + package(b"\x14", b"_BST\0\x70" +
            expr + b"\x88BSTA\x0a\x02\x00\xa4BSTA"))
    lid = (b"LID0\x08_HID\x0dPNP0C0D\0" +
           method(b"_LID", b"\x7b\x7a\x5b\x33\x0a\x18\x00\x01\x00"))
    return package(b"\x10", b"\\_SB_" + b"".join(
        package(b"\x5b\x82", dev) for dev in (bat0, bat1, absent, unknown, live, lid)))
