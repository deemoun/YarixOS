"""Exercise IPv6 between two isolated YarixOS guests over a socket pair."""
import socket
from contextlib import ExitStack
from guest_serial import boot, build, wait_for

build()
with ExitStack() as cleanup:
    links = socket.socketpair()
    guests = []
    for idx, link in enumerate(links, 1):
        guest = boot(link, f"52:54:00:00:00:0{idx}")
        guests.append(guest)
        cleanup.callback(guest.wait)
        cleanup.callback(guest.kill)
        link.close()
    for guest in guests:
        wait_for(guest, b"compositor: ready")
    for idx, guest in enumerate(guests):
        target = f"fe80::5054:ff:fe00:{2 - idx}%eth0"
        for addr in ["::1", target]:
            guest.stdin.write(f"ping -6 -c 2 {addr}\n".encode())
            guest.stdin.flush()
            wait_for(guest, b"2 packets transmitted, 2 received")
    server = guests[1]
    server.stdin.write(b"printf 'HTTP/1.1 200 OK\\r\\nContent-Length: 9\\r\\nConnection: close\\r\\n\\r\\nv6-result' | nc -6 -l -v 8080\n")
    server.stdin.flush()
    wait_for(server,b"listening on port 8080")
    guests[0].stdin.write(b"curl --max-time 8 'http://[fe80::5054:ff:fe00:2]:8080/'\n")
    guests[0].stdin.flush()
    wait_for(guests[0],b"v6-result")
    print("IPv6 loopback, bidirectional link-local echo and IPv6-only HTTP passed")

    routed = boot(None, "52:54:00:00:00:03")
    cleanup.callback(routed.wait)
    cleanup.callback(routed.kill)
    wait_for(routed, b"compositor: ready")
    routed.stdin.write(b"ifconfig --wait-ipv6 15 && ifconfig\n")
    routed.stdin.flush()
    wait_for(routed, b"inet6 default via")
    routed.stdin.write(b"ping -6 -c 1 fec0::2\n")
    routed.stdin.flush()
    wait_for(routed, b"1 packets transmitted, 1 received")
    print("Router discovery, SLAAC and event-driven readiness passed")
