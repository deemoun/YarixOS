"""Exercise open and closed apps, real toolkit input and cross-app waits in QEMU."""
from pathlib import Path
import subprocess
import tempfile

from guest_serial import build, image, wait_for


def check(guest, command, status=0):
    # Split the marker so the serial console's echo cannot satisfy the check.
    separator = " " if command.endswith("&") else "; "
    command += f"{separator}printf '\\nYS-%s-%d\\n' result $?\n"
    guest.stdin.write(command.encode())
    guest.stdin.flush()
    wait_for(guest, f"YS-result-{status}\r\n".encode())


def web_checks(guest):
    # Use a deterministic guest HTTP endpoint for the sample's public URL.
    check(guest, """sed 's|https://httpbin.org/post|http://127.0.0.1:18082/post|' /examples/post.html >/data/post.html""")
    check(guest, """sed 's|/examples/post.html|/data/post.html|' /examples/web.ys >/data/sample.ys""")
    guest.stdin.write(br"""printf 'HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nDemo' | nc -l -v 18082 >/data/sample-request &
""")
    guest.stdin.flush()
    wait_for(guest, b"listening on port 18082")
    check(guest, "sh -c 'ys /data/sample.ys' >/data/feedback")
    check(guest, "grep -F 'POST http://127.0.0.1:18082/post -> 200' /data/feedback")
    check(guest, "grep -F Demo /data/feedback")
    check(guest, "grep -F 'message=Hello+from+YarixScript' /data/sample-request")
    check(guest, """echo '<a href="a.html">Next</a> <a href="b.html">Next</a>' >/data/duplicates.html""")
    check(guest, """echo 'web("/data/duplicates.html").link("Next").click()' >/data/duplicate.ys""")
    check(guest, "ys /data/duplicate.ys 2>/data/error", 1)
    check(guest, "grep -F 'multiple links' /data/error")
    for method, port in [("get", 18080), ("post", 18081)]:
        form = (f'<form method="{method}" action="http://127.0.0.1:{port}/search">'
                '<input type="hidden" name="lang" value="en"><input name="q">'
                '<input type="submit" value="Search"></form>')
        check(guest, f"echo '{form}' >/data/form.html")
        script = ['let p = web("/data/form.html")', 'p.fill("q", "a & b")',
                  'expect p.status() == ""', 'p.submit("Search")', 'p.should_see("Found results")',
                  'expect p.status() == "200"', 'expect p.requests().ends_with(" -> 200")']
        check(guest, "printf '%s\\n' " + " ".join(f"'{line}'" for line in script) + " >/data/form.ys")
        # Delay the fixture body. The user script itself contains no timing instructions.
        response = r"HTTP/1.1 200 OK\r\nContent-Length: 20\r\nConnection: close\r\n\r\n"
        command = (f"""sh -c 'printf "{response}"; sleep 1; printf "<p>Found results</p>"' """
                   f"| nc -l -v {port} >/data/request &\n")
        guest.stdin.write(command.encode())
        guest.stdin.flush()
        wait_for(guest, f"listening on port {port}".encode())
        check(guest, "ys /data/form.ys")
        check(guest, "grep -F 'lang=en&q=a+%26+b' /data/request")
        check(guest, f"grep -F '{method.upper()} /search' /data/request")


def main():
    build()
    with tempfile.TemporaryDirectory() as tmp:
        disk = Path(tmp) / "data.img"
        with disk.open("wb") as f:
            f.truncate(64 << 20)
        cmd = [
            "qemu-system-aarch64", "-machine", "virt,gic-version=3", "-cpu", "cortex-a72",
            "-accel", "tcg", "-m", "512", "-nodefaults", "-serial", "stdio", "-monitor", "none",
            "-display", "none", "-kernel", image / "kernel.bin", "-initrd", image / "system.img",
            "-global", "virtio-mmio.force-legacy=false", "-device", "virtio-gpu-device",
            "-device", "virtio-keyboard-device", "-device", "virtio-tablet-device",
            "-drive", f"if=none,id=d,format=raw,file={disk}", "-device", "virtio-blk-device,drive=d",
        ]
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT) as guest:
            try:
                wait_for(guest, b"first frame on screen")
                web_checks(guest)
                check(guest, "ys /examples/counter.ys")
                check(guest, "ys inspect Counter | grep '@increment'")
                check(guest, "yarixscript /examples/calculator.ys")
                check(guest, "ys call Calculator result | grep 42")
                check(guest, "echo 'let e = launch(\"Editor\")' > /data/editor.ys")
                check(guest, "ys /data/editor.ys")
                check(guest, "echo hello > /data/notes.txt")
                check(guest, "ys /examples/edit-note.ys")
                check(guest, "grep 'Edited by YarixScript' /data/notes.txt")
                check(guest, "ys inspect Editor", 1)  # ambiguous instances
                check(guest, "echo 'launch(\"About\")' > /data/closed.ys")
                check(guest, "ys /data/closed.ys", 1)
                # A copied open executable obeys its new bundle's closed manifest.
                check(guest, "mkdir -p /data/Private.app/bin")
                check(guest, "cp /bin/counter /data/Private.app/bin/counter")
                check(guest, """sed 's/"open"/"closed"/' /Applications/Counter.app/app.json > /data/Private.app/app.json""")
                check(guest, """echo 'launch("/data/Private.app")' > /data/private.ys""")
                check(guest, "ys /data/private.ys", 1)
                check(guest, "YARIX_FUNCTIONS=closed /bin/counter &")
                check(guest, "ys call Counter value | grep 2")
                check(guest, "sh -c 'ys inspect Counter'", 1)  # ordinary children have no grant
                check(guest, "echo 'wait window(app: \"Missing\", timeout: 20ms)' > /data/wait.ys")
                check(guest, "ys /data/wait.ys", 1)
            finally:
                guest.kill()
    print("PASS: YarixScript discovery, input, app functions, permissions and window waits")


if __name__ == "__main__":
    main()
