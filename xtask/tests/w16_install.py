"""Use locally supplied setup media and a disposable disk across two ARM boots."""
from pathlib import Path
import shutil
import tempfile
import time
from linux_qt import guest_session, root, wait_for, screenshot

APP = "/data/w16run/apps/TOTALCMD/TCMD16.EXE"


def command(guest, line, mark):
    guest.stdin.write((line + "\r").encode())
    guest.stdin.flush()
    return wait_for(guest, mark)


def close(guest, monitor, work):
    time.sleep(.6)
    pixels = screenshot(monitor, work / "started.ppm")
    assert pixels.count(b"\xff\xff\xff") > 20000
    monitor.sendall(b"sendkey alt-f4 60\n")
    result = wait_for(guest, b"app-exit=0")
    assert b"Could not save" not in result


def run():
    with tempfile.TemporaryDirectory() as tmp:
        saved = Path(tmp) / "installed.img"
        with guest_session("aarch64", profile="debug", shared=root / "Shared") as (g, m, w):
            command(g, "w16run /shared/tc16v658/INSTALL.EXE; echo app-exit=$?",
                    b"w16run: window shown")
            time.sleep(.3)
            m.sendall(b"sendkey ret 60\n")
            output = wait_for(g, b"w16run: window shown")
            assert b"installed 51 files" in output and APP.encode() in output
            close(g, m, w)
            command(g, "w16run --install /shared/tc16v658/INSTALL.EXE", b"Run with w16run")
            m.sendall(b"stop\n")
            time.sleep(.3)
            shutil.copyfile(w / "data.img", saved)
        with guest_session("aarch64", profile="debug", seed=lambda d: shutil.copyfile(saved, d)) as (g, m, w):
            command(g, "cat /data/w16run/apps/TOTALCMD/.settings", b"W16S1")
            command(g, "envdebug; echo inspector=$?", b"envdebug: window shown")
            time.sleep(.4)
            m.sendall(b"sendkey alt-f4 60\n")
            wait_for(g, b"inspector=0")
            command(g, f"w16run {APP}; echo app-exit=$?", b"w16run: window shown")
            close(g, m, w)
    print("W16Run setup, settings, inspector and offline relaunch passed")


if __name__ == "__main__":
    run()
