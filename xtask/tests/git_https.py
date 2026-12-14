"""Exercise installed Git against a disposable smart HTTPS remote and test DNS.

The QEMU receive filter forwards non-DNS traffic to user networking. The
fixture answers git.test itself, without forwarding names to external DNS.
No test key or private repository is exposed to the guest.
"""

import argparse
import hashlib
import http.server
import json
import os
import socket
import ssl
import struct
import subprocess
import tempfile
import threading
import time
import urllib.parse
from contextlib import ExitStack
from pathlib import Path

from linux_qt import guest_session, wait_for


class Backend(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        if url.path not in (
            "/test.git/info/refs",
            "/test.git/git-upload-pack",
            "/test.git/git-receive-pack",
        ):
            self.send_error(404)
            return
        length = int(self.headers.get("Content-Length", 0))
        if not 0 <= length <= 1024 * 1024 or self.headers.get("Transfer-Encoding"):
            self.send_error(413)
            return
        body = self.rfile.read(length)
        env = dict(
            os.environ,
            GIT_PROJECT_ROOT=str(self.server.directory),
            GIT_HTTP_EXPORT_ALL="1",
            PATH_INFO=url.path,
            REQUEST_METHOD=self.command,
            QUERY_STRING=url.query,
            CONTENT_TYPE=self.headers.get("Content-Type", ""),
            CONTENT_LENGTH=str(len(body)),
            REMOTE_ADDR="127.0.0.1",
        )
        raw = subprocess.check_output(
            ["git", "http-backend"], env=env, input=body, timeout=20
        )
        headers, data = raw.split(b"\r\n\r\n", 1)
        fields = dict(line.split(": ", 1) for line in headers.decode().splitlines())
        self.send_response(int(fields.pop("Status", "200 OK").split()[0]))
        for name, value in fields.items():
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_POST = do_GET


def send_frame(sock, packet):
    sock.sendall(struct.pack("!I", len(packet)) + packet)


def serve_dns(request, forward, answer, queries):
    # QEMU filter-redirector uses a 32-bit big-endian Ethernet frame length.
    def read(n):
        data = bytearray()
        while len(data) < n:
            chunk = request.recv(n - len(data))
            if not chunk:
                raise EOFError
            data.extend(chunk)
        return bytes(data)

    try:
        while True:
            length = struct.unpack("!I", read(4))[0]
            if length > 65536:
                return
            p = read(length)
            if (
                len(p) < 42
                or p[12:15] != b"\x08\x00\x45"
                or p[23] != 17
                or p[36:38] != b"\x00\x35"
            ):
                send_frame(forward, p)
                continue
            q = p[42 : 34 + struct.unpack("!H", p[38:40])[0]]
            if (
                p[30:34] != socket.inet_aton("10.0.2.3")
                or q[12:-4] != b"\x03git\x04test\0"
            ):
                continue
            is_a = q[-4:] == b"\0\1\0\1"
            if is_a:
                queries.append("git.test")
            data = q[:2] + struct.pack("!5H", 0x8180, 1, int(is_a), 0, 0) + q[12:]
            if is_a:
                data += (
                    b"\xc0\x0c"
                    + struct.pack("!HHIH", 1, 1, 60, 4)
                    + socket.inet_aton("10.0.2.2")
                )
            udp = p[36:38] + p[34:36] + struct.pack("!HH", 8 + len(data), 0) + data
            hdr = (
                struct.pack("!BBHHHBBH", 69, 0, 20 + len(udp), 1, 0, 64, 17, 0)
                + p[30:34]
                + p[26:30]
            )
            checksum = sum(struct.unpack("!10H", hdr))
            while checksum >> 16:
                checksum = (checksum & 65535) + (checksum >> 16)
            send_frame(
                answer,
                p[6:12]
                + p[:6]
                + p[12:14]
                + hdr[:10]
                + struct.pack("!H", 65535 - checksum)
                + hdr[12:]
                + udp,
            )
    except (EOFError, OSError):
        return


def exercise(arch, runs, payload_kib, memory):
    with ExitStack() as stack:
        path = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        public = path / "public"
        public.mkdir()

        def host(*args):
            return subprocess.check_output(args, cwd=path, timeout=30)

        host(
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            "key",
            "-out",
            "public/ca.pem",
            "-days",
            "2",
            "-subj",
            "/CN=git.test",
            "-addext",
            "subjectAltName=DNS:git.test",
        )
        host("git", "init", "-q", "-b", "main", "--bare", "test.git")
        host("git", "-C", "test.git", "config", "http.receivepack", "true")
        host("git", "init", "-q", "-b", "main", "seed")

        def payload(label):
            return hashlib.shake_256(label.encode()).digest(payload_kib * 1024)

        def commit(text):
            if payload_kib:
                (path / "seed/download").write_bytes(payload(text))
                host("git", "-C", "seed", "add", "download")
            (path / "seed/file").write_text(text + "\n")
            host("git", "-C", "seed", "add", "file")
            host(
                "git",
                "-C",
                "seed",
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                text,
            )
            host("git", "-C", "seed", "push", "-q", "../test.git", "main")

        commit("first")
        server = stack.enter_context(
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Backend)
        )
        server.directory = path
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(public / "ca.pem", path / "key")
        server.socket = ctx.wrap_socket(server.socket, server_side=True)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        pairs = [socket.socketpair() for _ in range(3)]
        for pair in pairs:
            for sock in pair:
                stack.enter_context(sock)
        queries = []
        threading.Thread(
            target=serve_dns, args=(*(p[0] for p in pairs), queries), daemon=True
        ).start()
        guest, _, _ = stack.enter_context(
            guest_session(
                arch, shared=public, memory=memory, network_wire=[p[1] for p in pairs]
            )
        )

        def run(line, want=b"", code=0):
            start = time.monotonic()
            guest.stdin.write((line + "; echo rc-$?-done-$((5+8))\n").encode())
            guest.stdin.flush()
            result = wait_for(guest, b"done-13").replace(b"\r", b"")
            elapsed = round(1000 * (time.monotonic() - start))
            print(line, elapsed, flush=True)
            if (
                f"rc-{code}-done-13".encode() not in result
                or want.lower() not in result.lower()
            ):
                raise RuntimeError(result[-1200:])
            return elapsed

        run("cd /data")
        run("cp /shared/ca.pem /data/ca.pem")
        time.sleep(1.5)
        run("linuxrun /linux/bin/busybox cat /etc/resolv.conf", b"nameserver 10.0.2.3")
        url = f"https://git.test:{server.server_port}/test.git"
        git = "git -c http.sslCAInfo=/data/ca.pem "
        run("git ls-remote " + url, b"certificate", 128)
        run(
            git + "ls-remote " + url.replace("git.test", "10.0.2.2"),
            b"certificate",
            128,
        )
        samples = []
        for i in range(runs):
            if i:
                host(
                    "git",
                    "-C",
                    "seed",
                    "pull",
                    "-q",
                    "--ff-only",
                    "../test.git",
                    "main",
                )
            before = len(queries)
            clone = run(git + f"clone {url} repo{i}")
            if len(queries) == before:
                raise RuntimeError("missing DNS query")
            run(f"cd repo{i}")
            if payload_kib:
                run(
                    "git hash-object download",
                    host("git", "-C", "seed", "rev-parse", "HEAD:download").strip(),
                )
            commit(f"second{i}")
            pull = run(git + "pull --ff-only")
            run("cat file", f"second{i}".encode())
            if payload_kib:
                run(
                    "git hash-object download",
                    host("git", "-C", "seed", "rev-parse", "HEAD:download").strip(),
                )
                (public / "upload").write_bytes(payload(f"third{i}"))
                run("cp /shared/upload upload")
                run("git add upload")
            run(f"echo third{i} >file")
            run("git -c user.name=Test -c user.email=t@example.org commit -am third")
            push = run(git + "push")
            if (
                host("git", "-C", "test.git", "show", "main:file")
                != f"third{i}\n".encode()
            ):
                raise RuntimeError("server content mismatch")
            if payload_kib and host(
                "git", "-C", "test.git", "show", "main:upload"
            ) != payload(f"third{i}"):
                raise RuntimeError("uploaded binary mismatch")
            run("cd /data")
            samples.append({"clone_ms": clone, "pull_ms": pull, "push_ms": push})
        return {
            "arch": arch,
            "dns_queries": len(queries),
            "runs": samples,
            "payload_kib": payload_kib,
        }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("--runs", type=int, choices=range(1, 11), default=1)
    parser.add_argument("--payload-kib", type=int, choices=(0, 64, 128, 256), default=0)
    parser.add_argument("--memory", type=int, default=768)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    result = json.dumps(
        exercise(args.arch, args.runs, args.payload_kib, args.memory), indent=2
    )
    print(result)
    if args.output:
        args.output.write_text(result + "\n")
