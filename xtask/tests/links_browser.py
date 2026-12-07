"""Run Links' keyboard navigation and network rendering in two isolated guests."""
from contextlib import ExitStack
import socket

from guest_serial import boot, build, wait_for


def send(guest, data):
    guest.stdin.write(data)
    guest.stdin.flush()


def serve(guest, ipv6=False, body="<h1>Remote fixture</h1>"):
    flag = "-6 " if ipv6 else ""
    reply = f"HTTP/1.1 200 OK\\r\\nContent-Length: {len(body)}\\r\\nConnection: close\\r\\n\\r\\n{body}"
    send(guest, f"printf '{reply}' | nc {flag}-l -v 8080\n".encode())
    wait_for(guest, b"listening on port 8080")


build()
with ExitStack() as cleanup:
    client_wire, server_wire = socket.socketpair()

    def launch(wire, index):
        with wire:
            guest = boot(wire, f"52:54:00:00:00:0{index}", f"ip=10.0.0.{index}/24")
        cleanup.callback(guest.wait)
        cleanup.callback(guest.kill)
        return guest

    client = launch(client_wire, 1)
    server = launch(server_wire, 2)
    for guest in (client, server):
        wait_for(guest, b"compositor: ready")

    send(client, b"links -dump /share/links/keys.html\n")
    wait_for(client, b"Open selected link")
    send(client, b"links\n")
    wait_for(client, b"q: quit")
    send(client, b"\r")
    wait_for(client, b"Open selected link")
    send(client, b"b")
    wait_for(client, b"Use Tab to select")
    send(client, b"g/share/links/keys.html\r")
    wait_for(client, b"Open selected link")
    send(client, b"q")
    wait_for(client, b"\x1b[?1049l")

    for addr, ipv6 in (("10.0.0.2", False), ("[fe80::5054:ff:fe00:2]", True)):
        serve(server, ipv6)
        send(client, f"links -dump http://{addr}:8080/\n".encode())
        wait_for(client, b"Remote fixture")
    serve(server)
    send(client, b"links -dump 10.0.0.2:8080/index.html\n")
    wait_for(client, b"Remote fixture")
    serve(server, body='<p>Network home</p><a href="second.html">Next page</a>')
    send(client, b"links http://10.0.0.2:8080/first.html\n")
    wait_for(client, b"q: quit")
    serve(server, body="<h1>Network destination</h1>")
    send(client, b"\r")
    wait_for(client, b"Network destination")
    send(client, b"b")
    wait_for(client, b"Network home")
    send(client, b"q")
    wait_for(client, b"\x1b[?1049l")
    print("PASS: Links rendered local HTML and HTTP over IPv4 and IPv6, followed a link, and went back.")
