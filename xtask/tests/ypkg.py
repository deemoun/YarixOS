"""Exercise the built-in catalog and sandbox together on a disposable disk."""
import sys
from guest_serial import wait_for
from linux_qt import guest_session


def run(arch):
    with guest_session(arch, memory=768) as (guest, _, _):
        def check(command, *markers, rc=0):
            guest.stdin.write((command + "; echo result-$?-end-$((5+5))\n").encode())
            guest.stdin.flush()
            log = wait_for(guest, b"end-10")
            assert f"result-{rc}-end".encode() in log, log
            print(log.decode(errors="replace")[-460:], flush=True)
            for marker in markers:
                assert marker in log, marker

        check("ypkg search", b"diagnostic", b"busybox")
        check("ypkg install diagnostic")
        check("echo secret >/data/outside-test")
        check("ypkg run diagnostic storage-test", b"write=true read=true outside=false")
        check("ypkg run diagnostic threads-test", b"worker=0")
        check("ypkg permit diagnostic threads on")
        check("ypkg run diagnostic threads-test", b"worker=42")
        check("ypkg permit diagnostic gui on", rc=1)
        check("ypkg permit diagnostic write off")
        check("ypkg run diagnostic storage-test", b"write=false read=true outside=false")
        check("ypkg install busybox")
        check("ypkg run busybox echo managed", b"\nmanaged")
        check("mkdir /data/allowed")
        check("echo allowed-text >/data/allowed/file")
        check("ypkg scope busybox /data/allowed")
        check("ypkg run busybox cat /data/allowed/file", b"allowed-text")
        check("ypkg run busybox cat /data/outside-test", rc=1)
        check("ypkg remove busybox")
        check("ypkg run busybox echo denied", rc=1)
        check("ypkg rollback")
        check("ypkg verify", b"Verified")
        check("ypkg history", b"permit diagnostic threads on")
        check("ypkg install counter")
        check("ypkg run counter & sleep 1")
        check("cat /proc/$(pgrep counter)/status", b"SandboxScope:", b"/apps/counter")
        check("ypkg center & sleep 1")
        check("pgrep ypkg")


if __name__ == "__main__":
    run(sys.argv[1])
