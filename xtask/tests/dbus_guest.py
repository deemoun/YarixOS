"""Exercise the installed session daemon using QtDBus and stock Linux dbus-send."""
import argparse
import secrets
import time
from guest_serial import wait_for
from linux_qt import guest_session

def run(arch):
    with guest_session(arch, memory=768) as (guest, monitor, _):
        def command(line):
            guest.stdin.write((line + "\r").encode())
            guest.stdin.flush()

        command("/examples/dbus/qt-dbus-echo &")
        wait_for(guest, b"Qt D-Bus echo ready")
        command("/examples/dbus/qt-dbus-echo --check-fd")
        wait_for(guest, b"session descriptor received")
        token = secrets.token_hex(12)
        command("linuxrun /linux/bin/dbus-send --session --print-reply --reply-timeout=4000 "
                "--dest=org.yarixos.Echo /echo org.yarixos.Echo.Echo string:" + token)
        wait_for(guest, b"method return", f'string "Qt received: {token}"'.encode())
        command("linuxrun /linux/bin/dbus-send --session --print-reply --reply-timeout=4000 "
                "--dest=org.yarixos.NoSuchService /echo org.yarixos.Echo.Echo")
        wait_for(guest, b"org.freedesktop.DBus.Error.ServiceUnknown")
        send = "linuxrun /linux/bin/dbus-send --session --print-reply --reply-timeout=5000 "
        deadline = time.monotonic() + 15
        while True:
            command(send + "--dest=org.freedesktop.DBus /org/freedesktop/DBus "
                    "org.freedesktop.DBus.NameHasOwner string:org.freedesktop.Notifications")
            if b"boolean true" in wait_for(guest, b"boolean ", b"yarix:/data$ "):
                break
            if time.monotonic() >= deadline:
                raise RuntimeError("desktop services did not register with the guest bus")
            time.sleep(0.1)
        command(send + "--dest=org.freedesktop.Notifications /org/freedesktop/Notifications "
                "org.freedesktop.Notifications.GetCapabilities")
        wait_for(guest, b'method return', b'string "actions"', b'string "body"')
        command(send + "--dest=org.freedesktop.FileManager1 /org/freedesktop/FileManager1 "
                "org.freedesktop.FileManager1.ShowFolders array:string:file:///data/home string:")
        wait_for(guest, b'method return')
        command(send + "--dest=org.freedesktop.FileManager1 /org/freedesktop/FileManager1 "
                "org.freedesktop.FileManager1.ShowItems array:string:file:///etc/dbus-1/session.conf string:")
        wait_for(guest, b'method return')
        command(send + "--dest=org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop "
                "org.freedesktop.DBus.Introspectable.Introspect")
        wait_for(guest, b'method return', b'org.freedesktop.portal.OpenURI')
        command("/examples/dbus/qt-dbus-echo --check-desktop")
        wait_for(guest, b"portal response 0")
        command("ps")
        wait_for(guest, b" files", b" browser")
        command("echo hello > /data/portal-document.txt; /examples/dbus/qt-dbus-echo --check-open-file")
        wait_for(guest, b"portal response 0")
        command("/examples/dbus/qt-dbus-echo --check-picker && echo picker-test-passed")
        wait_for(guest, b"file picker requested")
        time.sleep(.8)
        monitor.sendall(b"sendkey esc 100\n")
        wait_for(guest, b"portal response 1", b"\npicker-test-passed")
        command("/examples/dbus/qt-dbus-echo --check-save && echo save-test-passed")
        wait_for(guest, b"file picker requested")
        time.sleep(.8)
        monitor.sendall(b"sendkey ret 100\n")
        wait_for(guest, b"portal response 0", b"\nsave-test-passed")
        print(f"{arch}: FileChooser returned cancellation and a selected save URI")
        print(f"{arch}: notification round trip and successful OpenURI response")
        print(f"{arch}: desktop services reachable and Files accepted /data/home")
        print(f"{arch}: unmodified Linux dbus-send received the native QtDBus reply")

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    run(parser.parse_args().arch)
