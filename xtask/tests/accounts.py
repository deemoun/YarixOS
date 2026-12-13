"""Disposable cross-architecture tests for local administration and process views."""
import os
import sys
import hashlib
import subprocess
from guest_serial import wait_for
from linux_qt import guest_session, root
from x86_snapshots import command

def run(arch,bios=False):
    password=os.urandom(10).hex().encode()
    def seed(image):
        salt=os.urandom(16)
        verifier=salt+hashlib.scrypt(password,salt=salt,n=16384,r=8,p=1,dklen=32)
        subprocess.run([root/"target/debug/examples/yarix-fs","install-root-verifier",image],input=verifier,check=True)
    with guest_session(arch,bios=bios,memory=768,seed=seed) as (g,_,_):
        def send(line):
            g.stdin.write(line+b"\n")
            g.stdin.flush()
        def check(line,expected):
            print(line,flush=True)
            command(g,line,expected)
        check("cat /proc/meminfo",b"MemTotal:")
        check("cat /proc/self/status",b"PPid:")
        check("cat /sys/devices/cpu/architecture",arch.encode())
        check("test -s /sys/devices/inventory; echo inventory-$?",b"inventory-0")
        check("sleep 30 & p=$!; kill -0 $p; echo probe-$?; kill -TERM $p",b"probe-0")
        check("svc status all",b"memory=")
        check("top",b"PSS KiB")
        check("nice -n 5 nice",b"\n5\n")
        check("useradd bob; echo rc-$?",b"rc-1")
        send(b"su -c 'groupadd staff; useradd alice; usermod -aG staff alice; sudoers allow alice; id alice'")
        wait_for(g,b"Password: ")
        send(password)
        wait_for(g,b"1002(staff)")
        check("id alice",b"uid=1003(alice)")
        check("ls -l /data/users",b"rwx------ 1 alice alice")
        check("echo text > /data/probe; setfattr -n user.label -v demo /data/probe; getfattr /data/probe",b"user.label demo")
        check("chmod 640 /data/probe; setfacl -m u:alice:r-- /data/probe; getfacl /data/probe",b"u 1003 4")
        send(b"su -c 'passwd alice'")
        wait_for(g,b"Password: ")
        send(password)
        wait_for(g,b"New password: ")
        send(password)
        wait_for(g,b"Repeat password: ")
        send(password)
        wait_for(g,b"password changed")
        send(b"su alice -c 'cat /data/probe; linuxrun /linux/bin/busybox id; sudo id'")
        wait_for(g,b"Password: ")
        send(password)
        wait_for(g,b"text",b"uid=1003",b"1002",b"Password: ")
        send(password)
        wait_for(g,b"uid=0(root)")
        check("ulimit -n 32; ulimit -n",b"\n32\n")
    print("PASS",arch)

if __name__=="__main__":
    run(sys.argv[1],"--bios" in sys.argv)
