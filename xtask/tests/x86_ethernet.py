"""Two isolated native PCs on one virtual cable, with saved static settings."""
from contextlib import ExitStack
from pathlib import Path
import argparse
import socket
import subprocess
import tempfile

from guest_serial import wait_for, root
from x86_data import data_controller

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--peer", choices=["rtl8139", "e1000e"], default="rtl8139")
args = parser.parse_args()


def send(guest, line):
    guest.stdin.write(line.encode() + b"\r")
    guest.stdin.flush()


with ExitStack() as cleanup:
    temp = Path(cleanup.enter_context(tempfile.TemporaryDirectory()))
    fs = root / "target/debug/examples/yarix-fs"
    guests = []
    for i, wire in enumerate(socket.socketpair(), 1):
        disk = temp / f"{i}.img"
        config = temp / "net.conf"
        config.write_text(f"mode = static\naddress = 192.168.37.{i}/24\n")
        for cmd in (["mkfs", disk, "--size", "64M"], ["mkdir", disk, "/etc"],
                    ["put", disk, config, "/etc/net.conf"]):
            subprocess.run([fs, *cmd], check=True)
        model = "e1000" if i == 1 else args.peer
        guest = subprocess.Popen([
            "qemu-system-x86_64", "-machine", "q35", "-cpu", "qemu64,+rdrand",
            "-m", "768", "-boot", "d", "-display", "none", "-monitor", "none",
            "-serial", "stdio", "-no-reboot", "-cdrom", root / "target/x86-native/YarixOS-x86_64.iso",
            "-drive", f"if=none,id=userdata,format=raw,file={disk}", "-device", data_controller(False),
            "-netdev", f"socket,id=wire,fd={wire.fileno()}",
            "-device", f"{model},netdev=wire,mac=52:54:00:11:22:0{i}"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            pass_fds=(wire.fileno(),))
        wire.close()
        cleanup.callback(guest.wait)
        cleanup.callback(guest.kill)
        guests.append(guest)
    for guest in guests:
        wait_for(guest, b"network configured from /data/etc/net.conf", b"compositor: ready")
    a, b = guests
    for client, target in [(a, 2), (b, 1)]:
        send(client, f"ping -c 2 192.168.37.{target}")
        result = wait_for(client, b"packet loss")
        assert b"2 packets transmitted, 2 received" in result, result
    print("PASS: saved static configuration and bidirectional Ethernet ping", flush=True)
    send(b, r"printf 'HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nlan-test' | nc -l -v 8080")
    wait_for(b, b"listening on port 8080")
    send(a, "curl --max-time 10 http://192.168.37.2:8080/")
    wait_for(a, b"lan-test")
    print("PASS: guest-to-guest HTTP over TCP", flush=True)
    send(b, "sleep 20 | nc -l -u -v 8081")
    wait_for(b, b"listening on udp port 8081")
    send(a, "echo datagram-ok | nc -u -w 2 192.168.37.2 8081")
    wait_for(b, b"datagram-ok")
    print("PASS: UDP")
