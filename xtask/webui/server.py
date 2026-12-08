"""A local browser display for the run command. QMP stays on an inherited socket."""
import hmac
import json
import os
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PAGE = Path(__file__).with_name("desktop.html").read_bytes()


class Display:
    def __init__(self, channel, folder):
        self.stream = channel.makefile("rwb", buffering=0)
        self.lock = threading.Lock()
        self.frame = Path(folder) / "display.png"
        if "QMP" not in self.read():
            raise RuntimeError("QEMU did not provide a monitor")
        self.command("qmp_capabilities")

    def read(self):
        line = self.stream.readline()
        if not line:
            raise ConnectionError("QEMU disconnected")
        return json.loads(line)

    def command(self, name, **args):
        self.stream.write(json.dumps({"execute": name, "arguments": args}).encode() + b"\n")
        while True:
            reply = self.read()
            if "error" in reply:
                raise ValueError(reply["error"]["desc"])
            if "return" in reply:
                return

    def screenshot(self):
        with self.lock:
            self.command("screendump", filename=str(self.frame), format="png")
            return self.frame.read_bytes()

    def input(self, events):
        if not isinstance(events, list) or not 1 <= len(events) <= 128:
            raise ValueError("Invalid input batch")
        batch = []
        for event in events:
            kind, code, value = event
            if kind == "abs" and code in ("x", "y") and type(value) is int and 0 <= value <= 32767:
                data = {"axis": code, "value": value}
            elif kind == "btn" and code in ("left", "middle", "right", "wheel-up", "wheel-down") and type(value) is bool:
                data = {"button": code, "down": value}
            elif kind == "key" and isinstance(code, str) and code.isascii() and code.replace("_", "").isalnum() and len(code) <= 20 and type(value) is bool:
                data = {"key": {"type": "qcode", "data": code}, "down": value}
            else:
                raise ValueError("Invalid input event")
            batch.append({"type": kind, "data": data})
        with self.lock:
            self.command("input-send-event", events=batch)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, body=b"", mime="text/plain"):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("X-Frame-Options", "DENY")
        self.end_headers()
        self.wfile.write(body)

    def authorized(self):
        return hmac.compare_digest(self.headers.get("Authorization", "").encode(),
                                   self.server.authorization)

    def do_GET(self):
        if self.path == "/":
            self.reply(200, PAGE, "text/html; charset=utf-8")
        elif self.path != "/frame":
            self.reply(404)
        elif not self.authorized():
            self.reply(403)
        else:
            try:
                frame = self.server.display.screenshot()
            except (ValueError, OSError):
                self.reply(503)
                return
            self.reply(200, frame, "image/png")

    def do_POST(self):
        if self.path != "/input" or not self.authorized():
            self.reply(403)
            return
        try:
            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= 8192:
                self.reply(413)
                return
            self.server.display.input(json.loads(self.rfile.read(size)))
        except (ValueError, TypeError, OSError):
            self.reply(400)
            return
        self.reply(204)


def main():
    bind, port, timeout = sys.argv[1:4]
    parent = os.getppid()
    stop = threading.Event()
    for sig in (signal.SIGTERM, signal.SIGINT):
        signal.signal(sig, lambda *_: stop.set())
    local, guest = socket.socketpair()
    with local, guest, ThreadingHTTPServer((bind, int(port)), Handler) as http, tempfile.TemporaryDirectory() as folder:
        args = sys.argv[4:] + ["-chardev", f"socket,id=webui,fd={guest.fileno()},server=off",
                              "-mon", "chardev=webui,mode=control"]
        proc = subprocess.Popen(args, pass_fds=(guest.fileno(),))
        guest.close()
        try:
            local.settimeout(10)
            http.display = Display(local, folder)
            token = secrets.token_urlsafe(24)
            http.authorization = ("Bearer " + token).encode()
            host = "127.0.0.1" if bind == "0.0.0.0" else bind
            threading.Thread(target=http.serve_forever, daemon=True).start()
            print(f"YarixOS desktop: http://{host}:{http.server_port}/#{token}", flush=True)
            end = time.monotonic() + int(timeout)
            while proc.poll() is None:
                if stop.wait(0.2) or os.getppid() != parent or (int(timeout) and time.monotonic() >= end):
                    return 0
            return proc.returncode
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, RuntimeError, ValueError) as error:
        sys.exit(f"YarixOS Web UI: {error}")
