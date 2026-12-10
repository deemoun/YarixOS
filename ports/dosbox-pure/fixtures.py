"""Generate tiny DOS programs that paint the screen red and wait for a key."""
from pathlib import Path
import struct
import sys

directory = Path(sys.argv[1])
directory.mkdir(parents=True, exist_ok=True)
# int 10h sets mode 13h. ES:DI points at VGA memory. Fill all 64,000 pixels.
code = bytes.fromhex("b8 13 00 cd 10 b8 00 a0 8e c0 31 ff b9 00 fa b0 04 fc f3 aa"
                     " 31 c0 cd 16 31 ff b9 00 fa b0 02 f3 aa 31 c0 cd 16 b8 00 4c cd 21")
(directory / "COLOR.COM").write_bytes(code)
# Two-paragraph MZ header, entry at 0:0, a stack in the requested extra memory.
header = struct.pack("<14H", 0x5a4d, 32 + len(code), 1, 0, 2, 32, 0xffff,
                     4, 0x100, 0, 0, 0, 28, 0)
(directory / "COLOR.EXE").write_bytes(header.ljust(32, b"\0") + code)
(directory / "RUN.BAT").write_bytes(b"@ECHO OFF\r\nCOLOR.EXE\r\n")
# PIT channel 2, square wave at 1193182/2712 = 440 Hz. Gate the PC speaker
# until a key is pressed, restore port 61h and return to DOS.
(directory / "TONE.COM").write_bytes(bytes.fromhex(
    "b0 b6 e6 43 b8 98 0a e6 42 88 e0 e6 42 e4 61 50 0c 03 e6 61 "
    "31 c0 cd 16 58 e6 61 b8 00 4c cd 21"))
