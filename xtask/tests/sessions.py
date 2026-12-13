"""Verify compositor keyboard routing and sign-in on a disposable data volume."""
import sys
import time
from guest_serial import wait_for
from linux_qt import guest_session, screenshot

def run(arch):
    with guest_session(arch,memory=768) as (guest,monitor,tmp):
        def keys(*names):
            for key in names:
                monitor.sendall(f"sendkey {key} 35\n".encode())
                time.sleep(.10)
        def gate(label,expected):
            deadline=time.monotonic()+9
            while time.monotonic()<deadline:
                time.sleep(.25)
                file=tmp/(label+".ppm")
                file.unlink(missing_ok=True)
                data=screenshot(monitor,file)
                if (data.count(bytes.fromhex("102337"))>len(data)//12)==expected:
                    print(label,flush=True)
                    return
            raise AssertionError(label)
        def send(line):
            guest.stdin.write(line+b"\n");guest.stdin.flush()
        send(b"passwd")
        wait_for(guest,b"New password: ")
        send(b"testpass")
        wait_for(guest,b"Repeat password: ")
        send(b"testpass")
        wait_for(guest,b"password changed")
        keys("ctrl-alt-a")
        gate("accounts",True)
        keys("esc")
        gate("desktop",False)
        keys("ctrl-alt-l")
        gate("locked",True)
        keys(*"bad","ret")
        time.sleep(1)
        gate("wrong",True)
        keys(*"testpass","ret")
        gate("unlocked",False)
        keys("ctrl-alt-q")
        gate("logout",True)
        keys("ret")
        time.sleep(2)
        gate("login",True)
        keys(*"user","tab",*"testpass","ret")
        gate("signed-in",False)
if __name__=="__main__":
    run(sys.argv[1])
