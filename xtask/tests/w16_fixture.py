"""Build tiny original NE programs without a cross assembler."""
from pathlib import Path
from struct import pack, pack_into

OUT = Path(__file__).resolve().parents[2] / "assets/examples/w16"


def build(dialog):
    data = b"Hello from 16-bit code!\0W16Run\0"
    code = bytearray()
    fixups = []

    def patch(kind, target, a, b, link=0xffff):
        at = len(code)
        code.extend(pack("<H", link))
        if kind == 3:
            code.extend(b"\0\0")
        fixups.append(pack("<BBHHH", kind, target, at, a, b))
        return at

    code.append(0xb8)  # mov ax, DGROUP
    patch(2, 0, 2, 0)
    code.extend(bytes.fromhex("8e d8"))  # mov ds, ax
    if dialog:
        code.extend(bytes.fromhex("6a 00 1e 6a 00 1e 6a"))
        code.append(data.index(b"W16Run"))
        code.extend(bytes.fromhex("6a 00 9a"))
        patch(3, 1, 2, 1)  # USER.1
        code.extend(bytes.fromhex("31 c0"))
    else:
        code.extend(bytes.fromhex("1e 6a 00 9a"))
        first = patch(3, 2, 1, 13)  # KERNEL.lstrlen
        code.extend(bytes.fromhex("89 c3 1e 6a 00 9a"))
        pack_into("<H", code, first, len(code))
        code.extend(bytes.fromhex("ff ff 00 00 01 d8"))  # second call, add ax,bx
    code.append(0xcb)
    image = bytearray(0x200 + len(data))
    image[:2] = b"MZ"
    pack_into("<6H", image, 2, 0x80, 1, 0, 4, 0, 0xffff)
    pack_into("<H", image, 0x18, 0x40)
    pack_into("<I", image, 60, 0x80)
    image[64:69] = bytes.fromhex("b8 01 4c cd 21")
    h = memoryview(image)[0x80:]
    h[:4] = b"NE\x05\x01"
    pack_into("<HH", h, 4, 0x72, 1)
    pack_into("<16H", h, 12, 0x302, 2, 0, 512, 0, 1, 0, 0,
              2, 2, 0, 64, 80, 80, 88, 92)
    pack_into("<H", h, 50, 4)
    h[54] = 2
    pack_into("<H", h, 62, 0x30a)
    pack_into("<8H", h, 64, 16, len(code), 0x100, len(code), 32, len(data), 1, 64)
    h[80:88] = b"\x04DEMO\0\0\0"
    pack_into("<HH", h, 88, 1, 8)
    h[92:113] = b"\0\x06KERNEL\x04USER\x07lstrlen"
    body = code + pack("<H", len(fixups)) + b"".join(fixups)
    image[256:256+len(body)] = body
    image[512:] = data
    return image



def editor(save=False, paint=False, reference_ids=None, timed=False):
    """Guest registers a WNDCLASS, creates EDIT in WM_CREATE and returns text length."""
    image = build(False)[:256]
    code = bytearray()
    records = []
    data = bytearray(512)
    data[32:37] = b"PadX\0"
    data[40:45] = b"EDIT\0"
    title = b"Edit sample\0"
    data[48:48+len(title)] = title
    data[64:70] = b"Draft\0"

    data[104:113] = b"NOTE.TXT\0"

    def emit(hexcode):
        code.extend(bytes.fromhex(hexcode))

    def push(value):
        code.extend(pack("<BH", 0x68, value))

    def ptr(off):
        emit("1e")
        push(off)

    def call(ordinal, module=2):
        emit("9a")
        records.append(pack("<BBHHH", 3, 1, len(code), module, ordinal))
        emit("ff ff 00 00")

    def create(child):
        ptr(40 if child else 32)
        ptr((128 if save else 64) if child else 48)
        push(0x50b0 if child else 0x00cf)
        push(4 if child else 0)
        for arg in (0, 0, 500, 320, int(child), 0, 1, 0, 0):
            push(arg)
        call(41)

    if save:
        ptr(104)
        push(0)
        call(85, 1)  # _lopen
        emit("83 f8 ff 74 00")
        skip = len(code)-1
        emit("89 c3 50")
        ptr(128)
        push(383)
        call(82, 1)  # _lread into a zero-filled buffer
        emit("53")
        call(81, 1)
        code[skip] = len(code)-skip-1
    if reference_ids:
        for rid, ordinal in zip(reference_ids, (150, 177), strict=True):
            push(1)
            push(0)
            push(rid)
            call(ordinal)
            emit("85 c0 75 01 f4")  # fail on a null resource handle
    ptr(0)
    call(57)  # RegisterClass
    create(False)
    emit("89 c3 50")  # save handle in BX and push it
    push(1)
    call(42)  # ShowWindow
    emit("53")
    call(124)  # UpdateWindow

    if timed:
        # Keep timer 7 active throughout native editing.
        for arg in (1, 7, 120, 0, 0):
            push(arg)
        call(10)
    loop = len(code)
    ptr(80)
    for _ in range(3):
        push(0)
    call(108)  # GetMessage
    emit("85 c0 74 00")
    jump = len(code)-1
    ptr(80)
    call(113)
    ptr(80)
    call(114)
    emit("eb")
    code.append((loop-len(code)-1) & 255)
    code[jump] = len(code)-jump-1
    if timed:
        emit("a1 78 00 cb")  # timer callback wrote 61
    elif paint:
        emit("31 c0 cb")
    else:
        call(23)  # GetFocus returns the EDIT handle
        emit("50")
        ptr(128)
        push(384)
        call(36)  # GetWindowText
        if save:
            emit("89 c6")
            ptr(104)
            push(0)
            call(83, 1)  # _lcreat, host only allows new files
            emit("83 f8 ff 75 04 b8 01 00 cb 89 c3 50")
            ptr(128)
            emit("56")
            call(86, 1)
            emit("89 c6 53")
            call(81, 1)
            emit("89 f0 cb")
        else:
            ptr(128)
            call(90, 1)
            emit("cb")
    # WNDPROC
    proc = len(code)
    if timed:
        # WM_TIMER sets a result word and returns without closing.
        emit("55 89 e5 81 7e 0c 13 01 75 0c c7 06 78 00 3d 00 31 c0 5d ca 0a 00 5d")
    emit("55 89 e5 83 7e 0c 01 75 00")
    jump = len(code)-1
    if paint:
        push(1)
        call(66)  # GetDC
        emit("89 c3")
        push(0xd0)
        push(0xb540)
        call(66, 1)  # CreateSolidBrush
        emit("53 50")
        call(45, 1)
        emit("53")
        for value in (28, 30, 350, 140):
            push(value)
        call(27, 1)
        emit("53")
        push(54)
        push(68)
        ptr(48)
        push(11)
        call(33, 1)
        pack_into("<IiiHH", data, 160, 40, 4, 3, 1, 24)
        data[200:236] = bytes.fromhex("22 55 ff") * 12
        emit("53")
        for arg in (36, 40, 4, 3, 0, 0, 0, 3):
            push(arg)
        ptr(200)
        ptr(160)
        push(0)
        call(443, 1)
        emit("6a 01 53")
        call(68)
    else:
        create(True)
        emit("50")
        call(22)
    # A canvas can receive mouse motion and paint messages as soon as
    # the window opens. Only WM_CLOSE should terminate the draw sample.
    emit("eb 0e" if paint else "eb 08")
    code[jump] = len(code)-jump-1
    if paint:
        emit("83 7e 0c 10 75 08")
    push(0)
    call(6)
    emit("31 c0 31 d2 5d ca 0a 00")
    body = code + pack("<H", len(records)) + b"".join(records)
    assert len(body) <= 512
    image.extend(body.ljust(512, b"\0"))
    pack_into("<8H", image, 0xc0, 16, len(code), 0x100, len(code), 48, 512, 0x101, 512)
    for off in (2, 22):
        pack_into("<H", data, off, 0xffff)
    if paint:
        data[48:60] = b"Draw sample\0"
    image.extend(data)
    image.extend(pack("<H", 2))
    if paint:
        image[220:234] = b"\0\x03GDI\x04USER\0\0\0\0"
        pack_into("<H", image, 218, 5)
    # Relocate WNDPROC by movable ordinal 1.
    pack_into("<HH", image, 0x84, 0x72, 9)
    pack_into("<BBBBBBHB", image, 0xf2, 1, 255, 1, 0xcd, 0x3f, 1, proc, 0)
    image.extend(pack("<BBHHH", 3, 0, 2, 255, 1))
    image.extend(pack("<BBHHH", 3, 0, 22, 2, 32))
    return image



def phase3():
    """A relocatable program using a sibling code DLL, arithmetic, heaps and USER."""
    data = bytearray(256)
    data[:6] = b"phase\0"
    code = bytearray()
    records = []

    def emit(s):
        code.extend(bytes.fromhex(s))

    def call(module, ordinal):
        emit("9a")
        records.append(pack("<BBHHH", 3, 1, len(code), module, ordinal))
        emit("ff ff 00 00")

    # Copy bytes using REP MOVSB and validate them through a ModR/M operand.
    emit("1e 07 fc be 00 00 bf 20 00 b9 06 00 f3 a4")
    emit("81 3e 20 00 70 68 74 01 f4")
    emit("6a 42 6a 20")
    call(1, 5)  # LocalAlloc
    emit("85 c0 75 01 f4 89 c3 53")
    call(1, 8)
    emit("89 c7 c7 05 34 12 53")
    call(1, 9)
    emit("53")
    call(1, 7)
    emit("85 c0 74 01 f4")
    emit("6a 42 6a 00 6a 40")
    call(1, 15)  # GlobalAlloc
    emit("89 c3 53")
    call(1, 18)
    emit("8e c2 26 c7 06 02 00 45 23 26 a1 02 00 3d 45 23 74 01 f4 53")
    call(1, 19)
    emit("53")
    call(1, 17)
    emit("6a 01 68 11 01 6a 2a 6a 00 6a 00")
    call(2, 110)  # PostMessage
    emit("1e 6a 40 6a 00 6a 00 6a 00 6a 01")
    call(2, 109)  # PeekMessage(PM_REMOVE)
    emit("a1 44 00")
    call(3, 1)  # HELPER.1 adds seven to AX
    emit("cb")
    image = build(False)[:256]
    pack_into("<H", image, 0x90, 128)
    pack_into("<H", image, 0x9e, 3)
    pack_into("<H", image, 0xaa, 94)
    pack_into("<HHH", image, 0xd8, 1, 8, 13)
    image[222:242] = b"\0\x06KERNEL\x04USER\x06HELPER"
    pack_into("<8H", image, 0xc0, 16, len(code), 0x100, len(code), 48, 256, 1, 256)
    body = code + pack("<H", len(records)) + b"".join(records)
    assert len(body) <= 512
    image.extend(body.ljust(512, b"\0"))
    image.extend(data)
    return image


def phase4():
    """A numeric DialogBoxParam with a Pascal callback and editable result."""
    image = build(False)
    code = bytearray()
    records = []

    def emit(hexcode):
        code.extend(bytes.fromhex(hexcode))

    def call(ordinal):
        emit("9a")
        records.append(pack("<BBHHH", 3, 1, len(code), 2, ordinal))
        emit("ff ff 00 00")

    # instance, resource, owner, CS:proc, init value 21
    emit("6a 01 6a 00 6a 05 6a 00 0e 68")
    patch = len(code)
    emit("00 00 6a 00 6a 15")
    call(239)
    emit("cb")
    pack_into("<H", code, patch, len(code))
    emit("c8 00 00 00 81 7e 0c 10 01 75 00")
    branch = len(code)-1
    # WM_INITDIALOG -> SetDlgItemInt(hwnd, 10, lParam * 2, FALSE)
    emit("ff 76 0e 6a 0a 6b 46 06 02 50 6a 00")
    call(94)
    emit("c9 ca 0a 00")
    code[branch] = len(code)-branch-1
    # WM_COMMAND -> EndDialog(hwnd, GetDlgItemInt(...)) or return zero on Cancel
    emit("ff 76 0e 31 c0 83 7e 0a 01 75 00")
    branch = len(code)-1
    emit("ff 76 0e 6a 0a 6a 00 6a 00 6a 00")
    call(95)
    code[branch] = len(code)-branch-1
    emit("50")
    call(88)
    emit("c9 ca 0a 00")
    body = code + pack("<H", len(records)) + b"".join(records)
    assert len(body) <= 256
    pack_into("<H", image, 0xc2, len(code))
    pack_into("<H", image, 0xc6, len(code))
    image[256:256+len(body)] = body
    template = bytearray(pack("<IB4H", 0x80c80000, 5, 0, 0, 180, 120))
    template.extend(b"\0\0W16Run sample\0")
    for y, (ident, cls, style, label) in enumerate([
        (65535, 130, 0, b"Enter an exit code"),
        (10, 129, 0, b""),
        (11, 128, 3, b"Check box"),
        (1, 128, 1, b"OK"),
        (2, 128, 0, b"Cancel"),
    ]):
        template.extend(pack("<5HIB", 8, 6+20*y, 144, 16, ident, 0x50000000 | style, cls))
        template.extend(label + b"\0\0")
    offset = len(image)-128
    pack_into("<HH", image, 164, offset, offset+24)
    image.extend(pack("<12H", 0, 0x8005, 1, 0, 0, len(image)+24, len(template), 0, 0x8005, 0, 0, 0))
    image.extend(template)
    return image


def helper():
    dll = build(False)[:256]
    pack_into("<HH", dll, 0x84, 0x72, 6)
    pack_into("<HH", dll, 0x8c, 0x8000, 0)
    pack_into("<HH", dll, 0x96, 0, 0)
    pack_into("<HH", dll, 0x9c, 1, 0)
    pack_into("<4H", dll, 0xc0, 16, 4, 0, 4)
    dll[208:227] = b"\x06HELPER\0\0\x06ADDSEV\x01\0\0"
    dll[242:248] = bytes.fromhex("01 01 01 00 00 00")
    dll.extend(bytes.fromhex("83 c0 07 cb"))
    return dll


if __name__ == "__main__":
    (OUT / "timer.exe").write_bytes(editor(timed=True))
    (OUT / "phase4.exe").write_bytes(phase4())
    (OUT / "draw.exe").write_bytes(editor(paint=True))
    (OUT / "phase3.exe").write_bytes(phase3())
    (OUT / "HELPER.DLL").write_bytes(helper())
    (OUT / "document.exe").write_bytes(editor(True))
    (OUT / "edit.exe").write_bytes(editor())
    for name in ("hello", "chain"):
        (OUT / (name + ".exe")).write_bytes(build(name == "hello"))
