"""Exercise native and Linux ownership on disposable YarixFS volumes."""
import hashlib
import os
import subprocess
import sys
from guest_serial import wait_for
from linux_qt import guest_session, root
from x86_snapshots import command


def run(arch, bios=False):
    password = os.urandom(10).hex().encode()

    def seed(image):
        salt = os.urandom(16)
        record = salt + hashlib.scrypt(password, salt=salt, n=16384, r=8, p=1, dklen=32)
        subprocess.run([root / "target/debug/examples/yarix-fs", "install-root-verifier", image],
                       input=record, check=True)

    with guest_session(arch, bios=bios, memory=768, seed=seed) as (guest, _, _):
        def send(line):
            guest.stdin.write(line + b"\n")
            guest.stdin.flush()

        command(guest, "id", b"uid=1000(user)")
        command(guest, "groups", b"user users")
        command(guest, "umask 077; echo hello > /data/private; ls -l /data/private", b"rw------- 1 user user")
        command(guest, "chgrp users /data/private; stat /data/private", b"gid 1001")
        command(guest, "chown root /data/private; echo denied-$?", b"denied-1")
        command(guest, "su nobody -c id", b"uid=65534(nobody)")
        command(guest, "su nobody -c 'cat /data/private'; echo blocked-$?", b"blocked-1")
        command(guest, "linuxrun /linux/bin/busybox id", b"uid=1000")
        command(guest, "linuxrun /linux/bin/busybox stat -c %u/%g /data/private", b"1000/1001")
        command(guest, "man umask", b"umask [OCTAL]")
        command(guest, "cp /bin/true /data/prog; chmod 600 /data/prog; /data/prog; echo noexec-$?", b"noexec-126")
        command(guest, "chmod +x /data/prog; /data/prog; echo exec-$?", b"exec-0")
        command(guest, "su nobody -c 'linuxrun /linux/bin/busybox id'", b"uid=65534")
        command(guest, "su nobody -c 'test -r /data/private'; echo unreadable-$?", b"unreadable-1")
        command(guest, "su nobody -c 'linuxrun /linux/bin/busybox cat /data/private'; echo no-read-$?", b"no-read-1")
        command(guest, "mkdir /data/closed; chmod 700 /data/closed; su nobody -c 'cd /data/closed'; echo search-$?", b"search-1")
        command(guest, "cp /bin/su /data/copy; chmod +x /data/copy; /data/copy nobody -c id; echo role-$?", b"role-1")
        send(b"su -c 'id; chown root:root /data/private'")
        wait_for(guest, b"Password: ")
        send(password)
        wait_for(guest, b"uid=0(root)")
        command(guest, "stat /data/private", b"uid 0, gid 0")
        command(guest, "snapshot create restricted; snapshot cat restricted /data/private; echo denied-$?", b"denied-1")
        command(guest, "su nobody -c 'snapshot list'; echo snapshots-$?", b"snapshots-1")
        send(b"passwd")
        wait_for(guest, b"New password: ")
        send(password)
        wait_for(guest, b"Repeat password: ")
        send(password)
        wait_for(guest, b"password changed")
        command(guest, "whoami", b"\nuser\n")
    print(arch, "permissions passed")


if __name__ == "__main__":
    run(sys.argv[1], "--bios" in sys.argv)
