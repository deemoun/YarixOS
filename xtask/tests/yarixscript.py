"""Exercise open and closed apps, real toolkit input and cross-app waits in QEMU."""
from pathlib import Path
import struct
import zlib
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
    # Exercise both loopback stacks with the shared document loader.
    for flag, host in [("", "127.0.0.1"), ("-6 ", "[::1]")]:
        check(guest, f"""echo 'web("http://{host}:18083/").should_see("Remote fixture")' >/data/remote.ys""")
        response = r"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nRemote fixture"
        guest.stdin.write(f"printf '{response}' | nc {flag}-l -v 18083 >/data/request &\n".encode())
        guest.stdin.flush()
        wait_for(guest, b"listening on port 18083")
        check(guest, "ys /data/remote.ys")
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


def browser_images(guest):
    # Both links must be hit inside the decoded pixels, away from the alt text.
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    png = (b"\x89PNG\r\n\x1a\n"
           + chunk(b"IHDR", struct.pack(">IIBBBBB", 120, 88, 8, 6, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress((b"\0" + b"\x20\x60\xff\xcc" * 120) * 88))
           + chunk(b"IEND", b""))

    # Baseline grayscale JPEG. Each 8x8 block contains just DC=0 and EOB.
    def segment(marker, body):
        return bytes([255, marker]) + struct.pack(">H", len(body) + 2) + body

    table = bytes([1]) + bytes(16)
    jpg = (b"\xff\xd8" + segment(219, bytes([0]) + bytes([1]) * 64)
           + segment(192, bytes([8, 0, 88, 0, 128, 1, 1, 17, 0]))
           + segment(196, b"\0" + table + b"\x10" + table)
           + segment(218, bytes([1, 1, 0, 0, 63, 0])) + bytes(44) + b"\xff\xd9")
    fixtures = Path(__file__).resolve().parents[2] / "ports/webp/tests"
    for ext, data in [("png", png), ("jpg", jpg),
                      ("webp", (fixtures / "lossless.webp").read_bytes())]:
        encoded = "".join(f"\\{b:03o}" for b in data)
        check(guest, f"printf '{encoded}' >/data/photo.{ext}")
    check(guest, "echo '.center { text-align:center }' >/data/page.css")
    check(guest, """echo '<link rel="stylesheet" href="page.css"><style>.omit{display:none}</style><p class="omit"><a href="bad">Hidden</a></p><div class="center"><a href="second.html"><img src="photo.png" alt="PNG"></a></div>' >/data/index.html""")
    check(guest, """echo '<div style="text-align:center"><a href="guide.html"><img src="photo.jpg" alt="JPEG"></a></div><a href="index.html">Return</a>' >/data/second.html""")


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
                browser_images(guest)
                check(guest, """echo '<a href="end.html"><img src="page.css" alt="Continue reading"></a><h2>Guide</h2><a href="index.html">Start</a><a href="second.html">Back</a>' >/data/guide.html""")
                check(guest, """echo '<style>div.photo {text-align:center}</style><div class="photo"><a href="external.html"><img src="photo.webp"></a></div>' >/data/end.html""")
                check(guest, """echo '<svg viewBox="0 0 60 44" width="120" height="88"><path d="M0 0 H60 V44 H0 Z" fill="#369"/></svg>' >/data/art.svg""")
                check(guest, """echo '<a href="inline.html"><img src="art.svg" style="text-align:center"></a><a href="index.html">Start</a>' >/data/external.html""")
                check(guest, """echo '<a href="done.html"><svg width="120" height="88" style="text-align:center"><circle cx="60" cy="44" r="40" fill="red"/></svg></a>' >/data/inline.html""")
                check(guest, """echo '<style>.row{display:flex;gap:20px;padding:12px;margin:10px;justify-content:space-between}.card{border:2px solid #369;border-radius:12px;padding:18px;width:120px;background:#def}</style><div class="row"><a class="card" href="bad">Left</a><a class="card" href="column.html">Right</a></div>' >/data/done.html""")
                check(guest, """echo '<div style="display:flex;flex-direction:column;gap:20px;width:200px;margin:0 auto"><div style="height:40px">First</div><a href="finish.html" style="padding:20px">Next</a></div>' >/data/column.html""")
                check(guest, """echo '<div style="display:flex;flex-wrap:wrap;width:220px;gap:20px"><a href="bad" style="width:140px;height:40px">First</a><a href="wrapped.html" style="width:140px;padding:16px">Wrapped</a></div>' >/data/finish.html""")
                check(guest, """echo '<div style="display:grid;width:80%;margin:0 auto;grid-template-columns:repeat(3, 1fr);gap:8px 12px;grid-auto-rows:64px"><a href="grid.html" style="grid-column:span 2">Wide</a><a href="bad">Right</a><a href="bad">Next row</a></div>' >/data/wrapped.html""")
                check(guest, """echo '<div style="display:grid;grid-template-columns:25% 1fr;grid-template-rows:50px 90px;gap:12px"><span>Logo</span><span>Menu</span><span>Left</span><a href="reverse.html">Article</a></div>' >/data/grid.html""")
                check(guest, """echo '<div style="display:flex;flex-direction:row-reverse;height:120px;align-items:flex-end"><a href="last.html" style="flex:0 0 30%;padding:8px;align-self:center">Right</a><a href="bad" style="flex:1">Left</a></div>' >/data/reverse.html""")
                check(guest, """echo '<div style="display:grid;grid-template-columns:repeat(3, 1fr);grid-auto-rows:70px;gap:10px"><span>Auto</span><a href="order.html" style="grid-column:2 / 4;grid-row:1 / 3">Across</a><span>Second</span></div>' >/data/last.html""")
                check(guest, """echo '<div style="display:flex"><a href="bad" style="flex:1">First</a><a href="align.html" style="order:-1;flex:1">Second</a></div>' >/data/order.html""")
                check(guest, """echo '<div style="display:grid;grid-template-columns:repeat(2, 1fr);grid-auto-rows:150px;place-items:center"><span>Start</span><a href="end-layout.html" style="width:100px;padding:12px">Center</a></div>' >/data/align.html""")
                # The sidebar is clickable on the right only if the breakpoint,
                # custom property, fractional tracks and aside grouping all apply.
                check(guest, """echo '<style>:root{--rail:320px}.hero{display:grid;gap:20px}@media(min-width:950px){.hero{grid-template-columns:minmax(0,1.08fr) minmax(var(--rail),.92fr)}}.hero aside>a{display:block;padding:24px}</style><section class="hero"><div>Title</div><aside><a href="complete.html">Details</a></aside></section>' >/data/end-layout.html""")
                check(guest, "echo done >/data/complete.html")
                check(guest, "browser /data/index.html &")
                steps = [
                    'let b = wait window(app: "Browser", timeout: 5s)',
                    'b.wait("Links: 1")',
                    'b.click_at(570, 116)',
                    'b.wait("Links: 2")',
                    'expect b.read("@address").ends_with("/second.html")',
                    'b.click_at(570, 116)',
                    'b.wait("Links: 3")',
                    'expect b.read("@address").ends_with("/guide.html")',
                    'b.click("Back")',
                    'b.wait("Links: 2")',
                    'expect b.read("@address").ends_with("/second.html")',
                    'b.click("@address")', 'b.press("Ctrl+A")',
                    'b.type("ftp://example.org")', 'b.click("Go")',
                    'b.wait("Load failed: unsupported URL")',
                    'expect b.read("@address").ends_with("/second.html")',
                    'b.click("Forward")',
                    'b.wait("Links: 3")',
                    'expect b.read("@address").ends_with("/guide.html")',
                    'b.click_at(60, 84)',
                    'b.wait("Links: 1")',
                    'expect b.read("@address").ends_with("/end.html")',
                    'b.click_at(570, 116)',
                    'b.wait("Links: 2")',
                    'expect b.read("@address").ends_with("/external.html")',
                    'b.click_at(570, 116)',
                    'b.wait("Links: 1")',
                    'expect b.read("@address").ends_with("/inline.html")',
                    'b.click_at(570, 116)',
                    'b.wait("Links: 2")',
                    'expect b.read("@address").ends_with("/done.html")',
                    'b.click_at(1015, 122)',
                    'b.wait("Links: 1")',
                    'expect b.read("@address").ends_with("/column.html")',
                    'b.click_at(570, 160)',
                    'b.wait("Links: 2")',
                    'expect b.read("@address").ends_with("/finish.html")',
                    'b.click_at(112, 157)',
                    'b.wait("Links: 3")',
                    'expect b.read("@address").ends_with("/wrapped.html")',
                    'b.click_at(480, 105)',
                    'b.wait("Links: 1")',
                    'expect b.read("@address").ends_with("/grid.html")',
                    'b.click_at(580, 181)',
                    'b.wait("Links: 2")',
                    'expect b.read("@address").ends_with("/reverse.html")',
                    'b.click_at(950, 132)',
                    'b.wait("Links: 1")',
                    'expect b.read("@address").ends_with("/last.html")',
                    'b.click_at(750, 195)',
                    'b.wait("Links: 2")',
                    'expect b.read("@address").ends_with("/order.html")',
                    'b.click_at(160, 84)',
                    'b.wait("Links: 1")',
                    'expect b.read("@address").ends_with("/align.html")',
                    'b.click_at(840, 148)',
                    'b.wait("Links: 1")',
                    'expect b.read("@address").ends_with("/end-layout.html")',
                    'b.click_at(840, 114)',
                    'b.wait("Links: 0")',
                    'expect b.read("@address").ends_with("/complete.html")',
                    'b.close()',
                ]
                for i in range(0, len(steps), 12):
                    lines = " ".join(f"'{s}'" for s in steps[i:i + 12])
                    check(guest, "printf '%s\\n' " + lines + " >>/data/browser.ys")
                check(guest, "ys /data/browser.ys")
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
