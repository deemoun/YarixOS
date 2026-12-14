"""Build the reduced Janus editor from upstream C and English resources."""
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
UP = HERE / "upstream"
OUT = ROOT / "target/osfree-notepad"
OUT.mkdir(parents=True, exist_ok=True)


def function(src, name):
    m = re.search(r"^[\w ]+\b" + name + r"\([^;{}]*\)\s*\{.*?^\}", src, re.M | re.S)
    if not m:
        raise ValueError(name)
    return m[0] + "\n"


def compile_ir():
    main = (UP / "main.c").read_text()
    dialog = (UP / "dialog.c").read_text()
    code = '#include "port.h"\n'
    code += function(dialog, "UpdateWindowCaption")
    code += function(dialog, "DoCloseFile").replace("DIALOG_FileSave();", "DIALOG_FileSave(); if (!saved) return FALSE;")
    code += function(dialog, "DIALOG_FileNew")
    code += '#include "files.c"\n'
    menu = function(main, "NOTEPAD_MenuCommand")
    menu = re.sub(r"^ +case (?!CMD_(?:NEW|OPEN|SAVE|SAVE_AS):).*", "", menu, flags=re.M)
    code += menu.replace("DIALOG_FileSaveAs()", "DIALOG_FileSave()")
    proc = function(main, "NOTEPAD_WndProc")
    proc = proc[:proc.index("    if (msg ==")] + proc[proc.index("    switch (msg)"):]
    proc = proc[:proc.index("    case WM_DESTROYCLIPBOARD")] + proc[proc.index("    case WM_CLOSE:"):]
    proc = proc[:proc.index("    case WM_QUERYENDSESSION")] + proc[proc.index("    case WM_DESTROY:"):]
    proc = proc[:proc.index("    case WM_SIZE:")] + proc[proc.index("    default:"):]
    code += proc
    code += function(main, "NOTEPAD_RegisterMainWinClass").replace("= NOTEPAD_WndProc;", "= (Word)NOTEPAD_WndProc;")
    code += function(main, "WinMain")
    (OUT / "notepad.c").write_text(code)
    subprocess.run(["clang","-target","msp430","-S","-emit-llvm","-O0","-std=c99",
                    "-Wno-deprecated-non-prototype","-Wno-int-conversion","-ffreestanding",
                    "-I",HERE,OUT/"notepad.c","-o",OUT/"notepad.ll"],check=True)
    return (OUT/"notepad.ll").read_text()

def executable(ir):
    from struct import pack, pack_into
    from lower import lower, word
    code, data, relocs = lower(ir)
    # English File commands, including the original IDs. Omit unavailable actions.
    menu = bytearray(4)
    entries = re.findall(r'MENUITEM\s+"([^"]+)"\s*,\s*(CMD_\w+)',(UP/'En.rc').read_text('latin1'))
    for i,(label,_) in enumerate(entries[:4]):
        menu.extend(pack('<HH',128 if i==3 else 0,256+i))
        menu.extend(label.split(r'\t')[0].encode()+b'\0')
    accel = bytearray()
    shortcuts = (UP / "notepad.rc").read_text("cp1252")
    commands = {"CMD_NEW": 256, "CMD_OPEN": 257, "CMD_SAVE": 258}
    for key, cmd in re.findall(r'"\^([A-Z])",\s*(CMD_\w+)', shortcuts):
        if cmd in commands:
            accel.extend(pack("<BHH", 9, ord(key), commands[cmd]))
    accel[-5] |= 128
    strings = dict(re.findall(r'^(STRING_\w+),\s*"([^"]*)"',(UP/'En.rc').read_text('latin1'),re.M))
    block = bytearray()
    for i in range(16):
        key = {0:'STRING_NOTEPAD',4:'STRING_UNTITLED'}.get(i)
        s = strings.get(key,'').encode()
        block.extend(bytes([len(s)])+s)
    tables = [(0x8004,0x201,menu),(0x8009,0x203,accel),(0x8006,24,block)]
    image = bytearray(512)
    image[:2]=b'MZ'
    pack_into('<6H', image, 2, 0x80,1,0,4,0,65535)
    pack_into('<H', image,24,64)
    pack_into('<I', image,60,128)
    image[64:69]=bytes.fromhex('b8 01 4c cd 21')
    h=128
    image[h:h+4]=b'NE\x05\x01'
    pack_into('<HH',image,h+4,210,1)
    pack_into('<16H',image,h+12,0x302,2,1024,4096,0,1,0,0,2,4,0,64,80,144,156,164)
    pack_into('<H',image,h+50,4)
    image[h+54]=2
    pack_into('<H',image,h+62,0x30a)
    image[h+144:h+155]=b'\x07NOTEPAD\0\0\0'
    pack_into('<4H',image,h+156,1,8,13,17)
    names=b'\0\x06KERNEL\x04USER\x03GDI\x07COMMDLG'
    image[h+164:h+164+len(names)]=names
    image.extend(code+word(len(relocs))+b''.join(relocs))
    image.extend(bytes(-len(image)%16))
    pack_into('<8H',image,h+64,32,len(code),0x100,len(code),len(image)//16,len(data),1,len(data))
    image.extend(data)
    for i,(kind,rid,blob) in enumerate(tables):
        pack_into('<HHIHHHHI',image,h+82+20*i,kind,1,0,len(image),len(blob),0,0x8000|rid,0)
        image.extend(blob)
    return image

if __name__ == '__main__':
    dest = ROOT / 'assets/examples/w16/notepad.exe'
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(executable(compile_ir()))
    print(dest)

    # Ship the exact source and tools alongside the adapted executable.
    from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED
    sources = [HERE / name for name in ("README.md", "build.py", "files.c", "lower.py", "port.h")]
    with ZipFile(dest.with_name("notepad-source.zip"), "w") as archive:
        for path in sources + sorted(UP.iterdir()):
            if path.is_file() and not path.name.startswith("."):
                archive.writestr(ZipInfo(path.relative_to(ROOT).as_posix()),
                                 path.read_bytes(), compress_type=ZIP_DEFLATED)
