"""Verify NetSurf's table foster parenting and a real Browser navigation in YarixOS."""
import sys
import time
from linux_qt import guest_session, screenshot
from guest_serial import wait_for


def check(guest, command):
    separator = " " if command.endswith("&") else "; "
    guest.stdin.write((command + separator + "printf 'dom-%s-%d' status $?\r").encode())
    guest.stdin.flush()
    wait_for(guest, b"dom-status-0")


def run(arch):
    with guest_session(arch) as (guest, monitor, tmp):
        # HTML5 moves the link before the table even though it occurs after the cell.
        destination = '<body style="background:#339955">Destination</body>'
        page = ('<table><tr><td>inside</td></tr><a style="background:#cc3355;padding:8px" '
                'href="http://127.0.0.1:18084/done.html">Continue</a></table>')
        if arch == "x86_64":
            # The x86 guest currently reports UNSUPPORTED for a loopback bind.
            page = page.replace("http://127.0.0.1:18084/done.html", "done.html")
            check(guest, f"echo '{page}' >/data/start.html")
            check(guest, f"echo '{destination}' >/data/done.html")
            check(guest, "browser /data/start.html &")
        else:
            for port, body in [(18083, page), (18084, destination)]:
                response = (f"HTTP/1.1 200 OK\\r\\nContent-Type: text/html\\r\\n"
                            f"Content-Length: {len(body)}\\r\\nConnection: close\\r\\n\\r\\n{body}")
                command = f"printf '{response}' | nc -l -v {port} >/data/request-{port} &\r"
                guest.stdin.write(command.encode())
                guest.stdin.flush()
                wait_for(guest, f"listening on port {port}".encode())
            check(guest, "browser http://127.0.0.1:18083/start.html &")
        if arch == "x86_64":
            # The x86 serial shell lacks desktop automation authority. Drive its PS/2 mouse.
            def frame_with(rgb):
                for i in range(40):
                    path = tmp / f"{rgb.hex()}-{i}.ppm"
                    pixels = screenshot(monitor, path)
                    if pixels.count(rgb) > 128:
                        width, height = map(int, path.read_bytes().split(b"\n", 2)[1].split())
                        start = pixels.index(rgb) // 3
                        return width, height, start % width + 4, start // width + 4
                    path.unlink()
                    time.sleep(.15)
                raise RuntimeError(f"Missing page color {rgb.hex()}")

            def move(dx, dy):
                while dx or dy:
                    x = max(-80, min(dx, 80))
                    y = max(-80, min(dy, 80))
                    monitor.sendall(f"mouse_move {x} {y}\n".encode())
                    dx -= x
                    dy -= y
                    time.sleep(.025)

            width, height, x, y = frame_with(bytes.fromhex("cc3355"))
            move(-width, -height)
            move(x, y)
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.12)
            monitor.sendall(b"mouse_button 0\n")
            frame_with(bytes.fromhex("339955"))
            print(f"{arch} Browser painted the link and opened its destination")
            return
        steps = ['let b = wait window(app: "Browser", timeout: 10s)',
                 'b.wait("Links: 1")', 'b.click_at(60, 84)',
                 'b.wait("Links: 0")', 'expect b.read("@address").ends_with("/done.html")', 'b.close()']
        for line in steps:
            check(guest, f"echo '{line}' >>/data/browser.ys")
        check(guest, "ys /data/browser.ys")
        print(f"{arch} Browser parsed the repaired table and opened the link", flush=True)


if __name__ == "__main__":
    run(sys.argv[1])
