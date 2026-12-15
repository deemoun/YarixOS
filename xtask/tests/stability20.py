"""Exercise application failure isolation on a disposable ARM desktop."""
import re
import time
from linux_qt import guest_session, wait_for


def main():
    with guest_session("aarch64", profile="debug", bootargs="wmlog") as (guest, monitor, _):
        def run(command):
            guest.stdin.write((command + "\r").encode())
            guest.stdin.flush()

        def key(name):
            monitor.sendall(f"sendkey {name} 60\n".encode())
            time.sleep(0.4)

        run("counter --test-crash")
        log = wait_for(guest, b"compositor: crash ", b"reason=panicked")
        pid = int(re.search(rb"pid=(\d+) reason=panicked", log)[1])
        time.sleep(1)
        key("ret")
        run(f"cat /data/log/crash-{pid % 16}.txt")
        wait_for(guest, f"pid={pid} reason=panicked exit=101".encode())
        print("Crash report verified", flush=True)
        run("counter --test-hang")
        wait_for(guest, b' "Counter" frame', b"Normal focused")
        time.sleep(1)
        key("a")
        wait_for(guest, b"compositor: stalled pid=")
        print("First stall detected", flush=True)
        time.sleep(1)
        key("ret")  # Wait must leave the stalled process alive.
        key("b")
        wait_for(guest, b"compositor: stalled pid=")
        print("Second stall detected", flush=True)
        time.sleep(1)
        key("tab")
        key("ret")
        wait_for(guest, b"force close pid=", b"result=Ok(())")
        run("echo desktop-alive")
        wait_for(guest, b"\ndesktop-alive")
        print("Wait, force close and shell recovery verified")


if __name__ == "__main__":
    main()
