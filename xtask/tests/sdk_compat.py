"""Build native and glibc probes, then run on a disposable guest disk."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from guest_serial import root, wait_for
from linux_qt import guest_session


def run(arch, seed=None, plugins=False):
    env = dict(os.environ, YARIX_ARCH=arch)

    def host(*args):
        subprocess.run(args, check=True, cwd=root, env=env)

    def rustc(*args):
        return subprocess.check_output(["rustc", *args], cwd=root, text=True).strip()

    with tempfile.TemporaryDirectory() as tmp:
        share = Path(tmp)
        programs = [
            ("sdk/c/cc", "sdk/c/tests/posix.c", "probe", b"POSIX PASS uid="),
            ("sdk/c/cc", "sdk/c/examples/worker.cpp", "cpp", b"C++ worker result 36"),
            ("sdk/rust/build", "sdk/rust/hello.rs", "rs", b"Rust SDK pid="),
        ]
        if plugins:
            programs.append(("sdk/c/cc", "sdk/c/examples/plugin.c", "plugin", b"Native DSO PASS"))
        for driver, source, name, _ in programs:
            host(driver, source, "-o", share / name)
        machine = rustc("-vV").split("host: ")[1].splitlines()[0]
        lld = Path(rustc("--print", "sysroot")) / "lib/rustlib" / machine / "bin/rust-lld"
        loader = "/lib/ld-linux-aarch64.so.1" if arch == "aarch64" else "/lib64/ld-linux-x86-64.so.2"
        # Keep the restricted package's thread test independent of process creation.
        for name, flags in [("worker", []), ("process-worker", ["-DPROCESS_CHECKS"])]:
            host("clang", "--target=" + arch + "-linux-gnu", "-ffreestanding", "-fPIE", "-Os",
                 *flags, "-c", "xtask/tests/linux_worker.c", "-o", share / "worker.o")
            host(lld, "-flavor", "gnu", "-pie", "--dynamic-linker", loader, "-z", "max-page-size=4096",
                 "-z", "separate-loadable-segments", share / "worker.o",
                 root / "ports/linux-runtime" / arch / "lib/libc.so.6", "-o", share / name)
        if seed:
            if share in seed.resolve().parents:
                raise ValueError("Keep signing material outside the guest share")
            (share / "manifest").write_text("worker 1 read,threads 96 80 30 - linux")
            host("cargo", "run", "-q", "-p", "yarix-update", "--example", "ypkg", "--",
                 seed.resolve(), share / "manifest", share / "worker", share / "worker.ypkg")

        with guest_session(arch, shared=share, memory=768) as (guest, _, _):
            def check(command, marker=b"", status=0):
                guest.stdin.write((command + "; echo rc-$?-end-$((5+5))\n").encode())
                guest.stdin.flush()
                log = wait_for(guest, b"end-10")
                assert f"rc-{status}-end".encode() in log and marker in log, log[-1600:]
                print("PASS", arch, command, flush=True)

            def copy(name):
                check(f"cp /shared/{name} /data/{name} && chmod 755 /data/{name}")

            for _, _, name, marker in programs:
                copy(name)
                args = f" /lib/test-{arch}.so" if name == "plugin" else ""
                check("/data/" + name + args, marker)
            if plugins:
                other = "x86_64" if arch == "aarch64" else "aarch64"
                check(f"/data/plugin /lib/test-{other}.so", b"incompatible", 2)
            copy("worker")
            check("linuxrun /data/worker", b"Linux worker PASS")
            copy("process-worker")
            check("linuxrun /data/process-worker", b"Linux process PASS")
            check("linuxrun --compat", b"busybox [present]")
            check("ypkg install busybox")
            check("ypkg run busybox env", b"HOME=/data/.ypkg/apps/busybox")
            check("ypkg run busybox pwd", b"/apps/busybox")
            if seed:
                check("ypkg install /shared/worker.ypkg")
                check("ypkg run worker", b"worker denied", 13)
                check("linuxrun --missing", b"errno=13")
                check("ypkg permit worker threads on")
                check("ypkg run worker", b"Linux worker PASS")
                check("ypkg permit worker threads off")
                check("ypkg run worker", b"worker denied", 13)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("arch", choices=["aarch64", "x86_64"])
    parser.add_argument("--seed", type=Path, help="test seed matching the image's ypkg.pub")
    parser.add_argument("--plugins", action="store_true", help="image contains both test-ARCH.so libraries")
    run(**vars(parser.parse_args()))
