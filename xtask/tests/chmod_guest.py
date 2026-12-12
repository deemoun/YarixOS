"""Check shared mode bits and the executable decision in a disposable guest."""
import sys

from guest_serial import wait_for
from linux_qt import guest_session


def run(arch):
    with guest_session(arch, memory=768) as (guest, _, _):
        def command(line, *expected):
            guest.stdin.write((line + "; echo chmod-done\r").encode())
            guest.stdin.flush()
            data = wait_for(guest, b"\nchmod-done").replace(b"\r", b"")
            for value in expected:
                assert value.encode() in data, data

        command(f"cd /data; cp /examples/linux/hello-{arch} program; echo hello > second")
        command("chmod 640 program second && open --explain program", "mode 0640", "execute permission required")
        command("chmod +x program && open --explain program", "mode 0751", "handler: Linux Shell")
        guest.stdin.write(b"open program\r")
        guest.stdin.flush()
        wait_for(guest, b"terminal: program exited with 0")
        command("chmod -x program && open --explain program", "mode 0640", "execute permission required")
        command("chmod u+x,go-r program; chmod go-r second; stat program; stat second", "mode 700", "mode 600")
        command("chmod 888 program; echo invalid=$?; stat program", "invalid=2", "mode 700")
        command("chmod +x missing second; echo partial=$?; stat second", "partial=1", "mode 711")
        command("chmod 777 /bin/true; echo readonly=$?", "readonly=1")
        command("linuxrun /linux/bin/busybox sh -c 'chmod 755 /data/program'; stat program", "mode 755")
        print(f"{arch}: chmod, opener and Linux Shell shared mode bits passed")


if __name__ == "__main__":
    run(sys.argv[1])
