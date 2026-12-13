"""Run Linux ELF acceptance checks in a built release guest."""
import argparse
from pathlib import Path
import socket
import time
import subprocess
import tempfile

from guest_serial import root, wait_for
from x86_data import provision


def desktop_check(guest, monitor, check, dn):
    def keys(*names):
        for name in names:
            monitor.sendall(f"sendkey {name} 40\n".encode())
            time.sleep(0.12)

    def type_command(command):
        specials = {" ": "spc", "|": "shift-backslash", "-": "minus", "<": "shift-comma", ">": "shift-dot", "/": "slash"}
        keys(*(specials.get(c, c) for c in command), "ret")

    def screen(text):
        keys("ctrl-shift-f11")
        return wait_for(guest, b"terminal: end of screen", text)

    def change_timezone():
        guest.stdin.write(b"settings --page 5 &\r")
        guest.stdin.flush()
        wait_for(guest, b"settings: window shown")
        keys("tab", "tab", "tab", "tab", "tab", "home")
        check("linuxrun /linux/bin/busybox date '+%z'", "-1200")
        keys("alt-f4")

    keys("alt-f1")
    type_command("linux shell")
    wait_for(guest, b"terminal: first output painted")
    type_command("printf hello | wc -c")
    screen(b"|5")
    type_command("echo termoutput > /dev/tty")
    screen(b"|termoutput")
    type_command("read answer < /dev/tty")
    keys(*"terminput", "ctrl-j")
    keys("e", "c", "h", "o", "spc", "shift-4", "a", "n", "s", "w", "e", "r", "ret")
    screen(b"|terminput")
    type_command("exit")
    if not dn:
        change_timezone()
        return
    guest.stdin.write(b"mkdir /data/dn-view; cd /data/dn-view; mkdir df; echo rescued > df/child; echo four > layout; terminal /bin/linuxrun /shared/dn &\r")
    guest.stdin.flush()
    wait_for(guest, b"terminal: first output painted")
    keys("alt-f10")
    time.sleep(0.5)
    check("linuxrun /linux/bin/sh -c '/linux/bin/busybox stat -c %a /data/home/.config/dn/editor-recovery/session-*/lease'", "\n600\r\n")
    startup = screen(b"F10")
    assert b"05:45:" in startup, startup.decode(errors="replace")
    assert b"Editor recovery" not in startup, startup.decode(errors="replace")
    keys("esc")
    for _ in range(2):
        keys("alt-o", "s")
        time.sleep(0.4)
        check("linuxrun /linux/bin/sh -c 'test -s /data/home/.config/dn/config.conf && test ! -e /data/home/.config/dn/config.conf.lock && echo settings-saved'", "\nsettings-saved\r\n")
    type_command("printf hello | wc -c > /data/dn-count")
    time.sleep(0.5)
    screen(b"exit status: 0")
    keys("ret")
    screen(b"F10")
    check("cat /data/dn-count", "\n5\r\n")
    keys("down", "down", "f3")
    screen(b"|four")
    keys("esc", "up", "f8", "ret")
    time.sleep(0.6)
    check("linuxrun /linux/bin/sh -c 'cat /data/home/.local/share/Trash/files/*/child'", "\nrescued\r\n")
    check("linuxrun /linux/bin/sh -c 'cat /data/home/.local/share/Trash/info/*'", "Path=/data/dn-view/df")
    check("grep -Eq 'image=dn.*statx#291.*/layout.* = 0$' /data/log/system.log && echo statx-logged", "\nstatx-logged")
    check("grep -Eq 'image=dn.*openat#56.*/dev/tty.* = [0-9]' /data/log/system.log && echo tty-logged", "\ntty-logged")

    # Change the actual desktop setting with DN still running. Chrono rechecks localtime every second.
    change_timezone()
    time.sleep(1.6)
    screen(b"12:00:")



def run(arch, dn):
    with tempfile.TemporaryDirectory() as tmp:
        graphical = dn or arch == "x86_64"
        disk = Path(tmp) / "data.img"
        if arch == "arm64":
            with disk.open("wb") as f:
                f.truncate(64 << 20)
            args = ["qemu-system-aarch64", "-machine", "virt,gic-version=2", "-cpu", "cortex-a72",
                    "-kernel", "target/vibeos/release/kernel.bin", "-initrd", "target/vibeos/release/system.img",
                    "-global", "virtio-mmio.force-legacy=false", "-device", "virtio-rng-device",
                    "-drive", f"if=none,id=d,format=raw,file={disk}", "-device", "virtio-blk-device,drive=d",
                    "-append", "net=off"]
            if dn:
                if not (root / "Shared/dn").is_file():
                    raise ValueError("--dn requires the ARM64 Linux executable in Shared/dn")
                args += ["-device", "virtio-gpu-device", "-device", "virtio-keyboard-device", "-fsdev", "local,id=shared,path=Shared,security_model=none,readonly=on",
                         "-device", "virtio-9p-device,fsdev=shared,mount_tag=shared"]
        else:
            provision(disk)
            args = ["qemu-system-x86_64", "-machine", "q35", "-boot", "d",
                    "-cdrom", "target/x86-native/YarixOS-x86_64.iso",
                    "-drive", f"if=none,id=d,format=raw,file={disk}",
                    "-device", "virtio-blk-pci,drive=d,disable-legacy=on"]
        args += ["-rtc", "base=2026-12-10T00:00:00", "-m", "512", "-accel", "tcg", "-nic", "none", "-display", "none",
                 "-serial", "stdio"]
        if graphical:
            # Boot once with a saved desktop offset. The ARM64 case also seeds legacy DN permissions.
            seed = subprocess.Popen(args + ["-monitor", "none"], cwd=root, stdin=subprocess.PIPE,
                                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            try:
                wait_for(seed, b"$ ")
                zone = "+05:45" if dn else "-03:30"
                seed.stdin.write(f"mkdir -p /data/etc; echo timezone={zone} > /data/etc/desktop.conf; sync\r".encode())
                if dn:
                    seed.stdin.write(b"linuxrun /linux/bin/busybox mkdir -p /data/home/.local/share/Trash /data/home/.config/dn/editor-recovery; linuxrun /linux/bin/sh -c ': > /data/home/.config/dn/config.conf.lock' && sync\r")
                seed.stdin.write(b"cat /data/etc/desktop.conf && printf 'seed-%s\\n' done\r")
                seed.stdin.flush()
                wait_for(seed, b"seed-done")
            finally:
                seed.kill()
                seed.wait()
        monitor, peer = socket.socketpair()
        if graphical:
            args += ["-chardev", f"socket,id=keys,fd={peer.fileno()}", "-mon", "chardev=keys,mode=readline"]
        else:
            args += ["-monitor", "none"]
        guest = subprocess.Popen(args, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, pass_fds=(peer.fileno(),) if graphical else ())

        def check(command, output):
            # Both output and exit status must come from execution rather than shell echo.
            guest.stdin.write((command + "; printf '\\ncompat-%s-%d\\n' done $?\r").encode())
            guest.stdin.flush()
            wait_for(guest, b"compat-done-0", (output if arch == "arm64" else output.replace("\r\n", "\n")).encode())

        try:
            wait_for(guest, b"$ ", *([b"first frame on screen"] if dn else []))
            suffix = "aarch64" if arch == "arm64" else arch
            check("linuxrun /examples/linux/hello-" + suffix, "Linux hello")
            if arch == "arm64":
                bb = "linuxrun /linux/bin/busybox"
                check(bb + " echo Linux-userspace", "\nLinux-userspace\r\n")
                check(bb + " uname -n", "\nyarix\r\n")
                check(bb + " cat /proc/sys/kernel/osrelease", "-yarix\r\n")
                check(bb + " readlink /proc/self/fd/0", "\n/dev/tty\r\n")
                check(bb + " uptime", "load average")
                check(bb + " cat /proc/meminfo", "\nMemAvailable: ")
                check(bb + " cat /proc/self/status", "\nVmRSS: ")
                check(bb + " ls /examples/dos", "COLOR.EXE")
                check(bb + " cat /examples/dos/RUN.BAT | " + bb + " wc -c", "\n22\r\n")
                check("cd /data; " + bb + " mkdir compat-dir; " + bb + " ls -1 --color=never .", "\ncompat-dir")
            bb = "linuxrun /linux/bin/busybox"
            check(bb + " cat /etc/timezone", "Yarix/Local" if graphical else "Etc/UTC")
            if graphical:
                offset = "+0545" if dn else "-0330"
                local = "05:45" if dn else "20:30"
                check(bb + " date '+%H:%M %z'", local + " " + offset)
                check(bb + " date -u '+%H:%M %z'", "00:00 +0000")
            # The default desktop user is UID/GID 1000 on both architectures.
            check(bb + " id -u", "\n1000\r\n")
            check(bb + " id -g", "\n1000\r\n")
            check(bb + " id -un", "\nuser\r\n")
            check(bb + " id -gn", "\nuser\r\n")
            check(bb + " cat /etc/nsswitch.conf", "passwd: files")
            check(bb + " sh -c 'printf hello | wc -c'", "\n5\r\n")
            check(bb + " sh -c 'printf hel > /data/redirect; printf lo >> /data/redirect; wc -c < /data/redirect'", "\n5\r\n")
            check(bb + " sh -c '/linux/bin/false || echo child-failed'", "\nchild-failed\r\n")
            if dn:
                check(bb + " stat -c %a /data/home/.local/share/Trash", "\n700\r\n")
                check("linuxrun /shared/dn --version", "Directory Navigator ")
            check("linuxrun /linux/bin/busybox cat /data/missing-linux-trace-file || true", "No such file")
            check("bootlog", '"/data/missing-linux-trace-file" error errno=2 (no such file or directory)')
            if graphical:
                desktop_check(guest, monitor, check, dn)
                # Two PIDs with the same image, plus a successful call with "error" in its path.
                check("printf 'linuxrun pid=1 image=dn\\topenat#56 arg0=0 \"/error\" = 3\\nlinuxrun pid=1 image=dn\\tclose#57 arg0=0 error errno=9 (bad file descriptor)\\nlinuxrun pid=2 image=dn\\tclose#57 arg0=0 error errno=9 (bad file descriptor)\\n' >> /data/log/system.log", "")
                guest.stdin.write(b"eventlog &\r")
                guest.stdin.flush()
                wait_for(guest, b"eventlog: window shown")
                time.sleep(0.5)
                for key in ["tab", "tab", "ret", "tab", "tab", "down", "down", "tab", "spc"]:
                    monitor.sendall(f"sendkey {key} 50\n".encode())
                    time.sleep(0.2)
                if dn:
                    steps = ['let w = wait window(app: "System Log", timeout: 5s)',
                             'expect w.state("@process") == "dn (PID 1)"',
                             'expect w.read("@status").ends_with("1 row")']
                    check("printf '%s\\n' " + " ".join(f"'{step}'" for step in steps) + " >/data/picker.ys", "")
                    check("ys /data/picker.ys", "")
            print(f"{arch} Linux compatibility checks passed")
        finally:
            guest.kill()
            guest.wait()
            monitor.close()
            peer.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("arm64", "x86_64"))
    parser.add_argument("--dn", action="store_true", help="also launch Shared/dn on ARM64")
    options = parser.parse_args()
    if options.dn and options.arch != "arm64":
        parser.error("--dn uses the ARM64 runtime")
    run(options.arch, options.dn)
