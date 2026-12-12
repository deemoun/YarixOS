"""Resize a populated GPT partition via Current storage on disposable virtual disks."""
import argparse
import binascii
import hashlib
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import uuid

from linux_qt import guest_session, screenshot, wait_for, root


def fixture(tmp, kind):
    fs = tmp / "volume"
    payload = tmp / "contents"
    payload.mkdir()
    (payload / "hello").write_bytes(b"keep this file during resize\n" * 200)
    if kind == "yarix-fs":
        tool = root / "target/debug/examples/yarix-fs"
        subprocess.run([tool,"mkfs",fs,"--size","12M"], check=True)
        subprocess.run([tool,"put",fs,payload/"hello","/hello"], check=True)
        guid = "6f8c3a52-9d4e-4b17-a3f0-766962656673"
    else:
        with fs.open("wb") as f:
            f.truncate(12 << 20)
        subprocess.run(["mke2fs","-q","-F","-t",kind,"-b","4096","-I","128","-O",
                        "none,filetype"+(",has_journal" if kind=="ext3" else ""),
                        "-d",payload,fs],check=True)
        guid = "0fc63daf-8483-4772-8e79-3d69d8477de4"
    sectors=20*2048
    raw=bytearray(sectors*512)
    raw[510:512]=b"\x55\xaa"
    struct.pack_into("<B3xII",raw,450,0xee,1,sectors-1)
    entries=bytearray(16384)
    neighbor=os.urandom(1<<20)
    for slot,label,group,first,blob in [(0,"TESTVOL",guid,2048,fs.read_bytes()),
        (2,"KEEP","ebd0a0a2-b9e5-4433-87c0-68b6b72699c7",16*2048,neighbor)]:
        o=slot*128
        entries[o:o+16]=uuid.UUID(group).bytes_le
        entries[o+16:o+32]=uuid.uuid4().bytes_le
        struct.pack_into("<QQ",entries,o+32,first,first+len(blob)//512-1)
        entries[o+56:o+56+len(label)*2]=label.encode("utf-16le")
        raw[first*512:first*512+len(blob)]=blob
    disk_id=uuid.uuid4().bytes_le
    for lba,alt,table in [(1,sectors-1,2),(sectors-1,1,sectors-33)]:
        h=bytearray(512)
        struct.pack_into("<8sIIIIQQQQ16sQIII",h,0,b"EFI PART",65536,92,0,0,lba,alt,34,sectors-34,disk_id,table,128,128,binascii.crc32(entries))
        struct.pack_into("<I",h,16,binascii.crc32(h[:92]))
        raw[lba*512:(lba+1)*512]=h
        raw[table*512:table*512+len(entries)]=entries
    img=tmp/"physical.img"
    img.write_bytes(raw)
    return img, neighbor, (payload/"hello").read_bytes()


def check(arch,kind):
    with tempfile.TemporaryDirectory() as dir:
        tmp=Path(dir)
        img,neighbor,payload=fixture(tmp,kind)
        with guest_session(arch,backup_disk=img,backup_readonly=False,mouse=True,memory=768) as (guest,monitor,_):
            def command(s):
                guest.stdin.write((s+"; echo result-$((3+4))\n").encode())
                guest.stdin.flush()
                return wait_for(guest,b"result-7").decode(errors="replace")
            def event(line, delay=.055):
                monitor.sendall((line+"\n").encode());time.sleep(delay)
            def key(k):event("sendkey "+k+" 40", .09)
            def move(x,y):
                while x or y:
                    a=max(-70,min(70,x));b=max(-70,min(70,y));event(f"mouse_move {a} {b}",.028)
                    x-=a;y-=b
            def click(x,y):
                move(-1500,-1100);move(x,y);event("mouse_button 1");event("mouse_button 0");time.sleep(.18)
            def shot(stage):
                if path:=os.environ.get("YARIX_TEST_SCREENSHOTS"):
                    screenshot(monitor,Path(path)/f"physical-{arch}-{kind}-{stage}.ppm")
            key("alt-f1");time.sleep(.4)
            for c in "disk partitioner":key("spc" if c==" " else c)
            key("ret")
            wait_for(guest,b"partitioner: window shown")
            time.sleep(1)
            shot("start")
            # Coordinates in the default desktop's 1280 x 800 mode.
            # A grow through slot 3 must fail during preview without touching the disk.
            untouched=img.read_bytes()
            click(370,325);click(780,160);key("ctrl-a");key("1");key("7")
            click(880,160);time.sleep(6 if arch=="x86_64" else 1)
            key("esc");time.sleep(.4)
            assert img.read_bytes()==untouched
            for size in (8,12):
                before_preview=img.read_bytes()
                click(370,325)
                click(780,160);key("ctrl-a")
                for c in str(size):key(c)
                click(880,160);time.sleep(7 if arch=="x86_64" else 1.5)
                shot(f"preview{size}")
                if size==8:
                    assert img.read_bytes()==before_preview
                    key("esc");time.sleep(.4)
                    assert img.read_bytes()==before_preview
                    click(880,160);time.sleep(7 if arch=="x86_64" else 1.5)
                click(790,416);time.sleep(9 if arch=="x86_64" else 2);shot(f"applied{size}")
                report=command("partitioner --storage")
                assert any("TESTVOL" in r and float(r.split()[-2]) == size for r in report.splitlines()),report
                if kind!="yarix-fs":
                    mount="/media/"+("vdb" if arch=="aarch64" else "usb0")+"p1/hello"
                    assert hashlib.sha256(payload).hexdigest() in command("sha256sum "+mount)
                click(800,392);time.sleep(.5)
                raw=img.read_bytes()
                for table in (2,len(raw)//512-33):
                    assert struct.unpack_from("<Q",raw,table*512+40)[0]==2048+size*2048-1
                if kind in ("ext2","ext3"):
                    sb=(1<<20)+1024
                    assert struct.unpack_from("<I",raw,sb+4)[0]==size*256
                    assert struct.unpack_from("<H",raw,sb+58)[0]==1
                    free=struct.unpack_from("<I",raw,sb+12)[0]
                    desc=(1<<20)+4096
                    assert struct.unpack_from("<H",raw,desc+12)[0]==free
                    bitmap=(1<<20)+struct.unpack_from("<I",raw,desc)[0]*4096
                    bits=raw[bitmap:bitmap+4096]
                    assert sum(8-byte.bit_count() for byte in bits)==free
                assert raw[16<<20:17<<20]==neighbor
                assert payload in raw[1<<20:(size+1)<<20]
                print(arch,kind,size,"MiB verified",flush=True)

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--arch",choices=["aarch64","x86_64"],required=True)
    parser.add_argument("kinds",nargs="*",default=["yarix-fs","ext2","ext3"])
    args=parser.parse_args()
    for k in args.kinds:check(args.arch,k)
