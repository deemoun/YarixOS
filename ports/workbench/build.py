"""Build optional LinuxRun packages using the existing guest dynamic loader."""

import argparse
import hashlib
import json
import shutil
import struct
import subprocess
import tarfile
import tempfile
from pathlib import Path

here = Path(__file__).resolve().parent
root = here.parents[1]



def unpack(filename, digest, dest, cache):
    name = Path(filename).name
    source = root / "target/linux-qt" / ("deb-" + cache) / name
    if not source.exists():
        source = root / "target/workbench/cache" / name
        source.parent.mkdir(parents=True, exist_ok=True)
        if not source.exists():
            subprocess.run(
                [
                    "curl",
                    "-fsSL",
                    "--retry",
                    "2",
                    "https://deb.debian.org/debian/" + filename,
                    "-o",
                    source,
                ],
                check=True,
            )
    if hashlib.sha256(source.read_bytes()).hexdigest() != digest:
        raise ValueError(source)
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(["bsdtar", "xf", source], cwd=tmp, check=True)
        subprocess.run(
            ["bsdtar", "xf", next(Path(tmp).glob("data.tar.*")), "-C", dest], check=True
        )


def needed(path):
    # DT_NEEDED from ELF64 little-endian program headers, without running ldd.
    b = path.read_bytes()
    off = struct.unpack_from("<Q", b, 32)[0]
    size, n = struct.unpack_from("<HH", b, 54)
    headers = [struct.unpack_from("<IIQQQQQQ", b, off + i * size) for i in range(n)]
    dyn = next(h for h in headers if h[0] == 2)
    entries = list(struct.iter_unpack("<QQ", b[dyn[2] : dyn[2] + dyn[5]]))
    addr = next(v for k, v in entries if k == 5)
    seg = next(h for h in headers if h[0] == 1 and h[3] <= addr < h[3] + h[5])
    start = seg[2] + addr - seg[3]
    return [b[start + v :].split(b"\0", 1)[0].decode() for k, v in entries if k == 1]


def stage(arch, https, tmp, image=False):
    prefix = "/linux/workbench" if image else "/data/workbench"
    cpu = {"aarch64": "arm64", "x86_64": "amd64"}[arch]
    lock = json.loads((here / "packages.json").read_text())
    runtime = here.parent / "linux-runtime" / arch
    out = root / "target/workbench" / arch
    out.mkdir(exist_ok=True, parents=True)
    installed = {p.name for p in (runtime / "lib").iterdir()}
    for tier in ["core", "https"] if https or image else ["core"]:
        for key in ("all", cpu):
            for filename, digest in lock[key][tier].items():
                unpack(filename, digest, tmp, "amd64" if key == "all" else cpu)
        pkg = tmp / tier
        lib = pkg / "lib"
        exe = pkg / "libexec"
        for d in (lib, exe):
            d.mkdir(parents=True)
        if tier == "core":
            for sub in (
                "bin",
                "templates",
                "tmp",
                "share/skins",
                "share/x",
                "share/help",
                "share/hints",
            ):
                (pkg / sub).mkdir(parents=True)
            shutil.copy(tmp / "bin/bash", exe / "bash")
            shutil.copy(tmp / "usr/share/doc/bash/copyright", pkg / "share/bash-copyright")
            for name in ("git", "mc"):
                shutil.copy(tmp / "usr/bin" / name, exe / name)
            for name in (
                "mc.charsets",
                "mc.lib",
                "skins/default.ini",
                "hints/mc.hint",
                "help/mc.hlp",
            ):
                shutil.copy(tmp / "usr/share/mc" / name, pkg / "share" / name)
            for f in (tmp / "etc/mc").iterdir():
                if f.is_file():
                    shutil.copy(f, pkg / "share" / f.name)
            shutil.copy(tmp / "lib/terminfo/x/xterm-256color", pkg / "share/x")
            proxy = (runtime / "app-command").read_bytes()
            for token, value in [
                ("EXECUTABLE", prefix + "/libexec/git"),
                ("LIBRARY_PATH", f"LD_LIBRARY_PATH={prefix}/lib:/linux/lib"),
            ]:
                i = proxy.index(f"YARIX_APP_{token}_V1".encode())
                proxy = proxy[:i] + value.encode().ljust(512, b"\0") + proxy[i + 512 :]
            for op in ("upload", "receive"):
                (exe / f"git-{op}-pack").write_bytes(proxy)
            host = (
                subprocess.check_output(["rustc", "-vV"], text=True)
                .split("host: ")[1]
                .splitlines()[0]
            )
            lld = (
                Path(
                    subprocess.check_output(
                        ["rustc", "--print", "sysroot"], text=True
                    ).strip()
                )
                / "lib/rustlib"
                / host
                / "bin/rust-lld"
            )
            subprocess.run(
                [
                    "clang",
                    f"--target={arch}-linux-gnu",
                    "-Os",
                    "-fPIC",
                    "-ffreestanding",
                    "-c",
                    here / "select.c",
                    "-o",
                    tmp / "select.o",
                ],
                check=True,
            )
            subprocess.run(
                [
                    lld,
                    "-flavor",
                    "gnu",
                    "-shared",
                    "-s",
                    "-soname",
                    "libterm.so",
                    "-o",
                    lib / "libterm.so",
                    tmp / "select.o",
                ],
                check=True,
            )
            env = f"#!/bin/sh\nlinuxrun /linux/bin/env LD_LIBRARY_PATH={prefix}/lib:/linux/lib PATH={prefix}/libexec:/linux/bin "
            (pkg / "bin/git").write_text(
                env
                + f'GIT_EXEC_PATH={prefix}/libexec GIT_TEMPLATE_DIR={prefix}/templates GIT_PAGER=cat GIT_ALLOW_PROTOCOL=file:https GIT_SSL_CAINFO={prefix}/share/ca.pem {prefix}/libexec/git -c pack.threads=1 -c index.threads=1 -c gc.auto=0 -c maintenance.auto=false "$@"\n'
            )
            (pkg / "bin/mc").write_text(
                env
                + f'LD_PRELOAD={prefix}/lib/libterm.so TERMINFO={prefix}/share MC_DATADIR={prefix}/share MC_KEYMAP={prefix}/share/mc.default.keymap TMPDIR={prefix}/tmp {prefix}/libexec/mc -u -a "$@"\n'
            )
            shutil.copytree(tmp / "usr/lib/locale/C.utf8", pkg / "locale/C.utf8")
            queue = [exe / "bash", exe / "mc", exe / "git"]
            for name in ("vim", "htop", "tmux", "screen"):
                package = "vim-tiny" if name == "vim" else name
                src = "vim.tiny" if name == "vim" else name
                shutil.copy(tmp / "usr/bin" / src, exe / name)
                shutil.copy(tmp / "usr/share/doc" / package / "copyright", pkg / "share" / (name+"-copyright"))
                queue.append(exe / name)
            for name in ("screen", "tmux"):
                term = pkg / "share" / name[0]
                term.mkdir(exist_ok=True)
                shutil.copy(tmp / "lib/terminfo" / name[0] / name, term / name)
        else:
            shutil.copy(
                tmp / "usr/lib/git-core/git-remote-http", exe / "git-remote-https"
            )
            (pkg / "share").mkdir()
            (pkg / "share/ca.pem").write_bytes(
                b"\n".join(
                    f.read_bytes()
                    for f in sorted(
                        (tmp / "usr/share/ca-certificates/mozilla").glob("*.crt")
                    )
                )
            )
            queue = [exe / "git-remote-https"]
        while queue:
            for name in needed(queue.pop()):
                if name in installed:
                    continue
                src = next(
                    (
                        d / f"{arch}-linux-gnu" / name
                        for d in [tmp / "lib", tmp / "usr/lib"]
                        if (d / f"{arch}-linux-gnu" / name).exists()
                    ),
                    None,
                )
                if not src:
                    raise ValueError(name)
                shutil.copy(src, lib / name)
                installed.add(name)
                queue.append(lib / name)
        if image:
            dest = out / "image"
            if tier == "core":
                # Image packing discards empty directories.
                (pkg / "templates/description").write_text("Unnamed repository\n")
                shutil.rmtree(pkg / "bin")
                if dest.exists():
                    shutil.rmtree(dest)
            shutil.copytree(pkg, dest, dirs_exist_ok=True)
            continue
        archive = out / f"{tier}.tar"
        with tarfile.open(archive, "w", format=tarfile.USTAR_FORMAT) as tar:
            for f in sorted(pkg.rglob("*")):
                info = tar.gettarinfo(str(f), "workbench/" + str(f.relative_to(pkg)))
                info.mode = (
                    0o755 if f.is_dir() or f.parent in (exe, pkg / "bin") else 0o644
                )
                info.uid = info.gid = info.mtime = 0
                info.uname = info.gname = ""
                if f.is_dir():
                    tar.addfile(info)
                else:
                    with f.open("rb") as stream:
                        tar.addfile(info, stream)
        print(archive, archive.stat().st_size)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("arch", choices=["aarch64", "x86_64"])
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--https", action="store_true")
    mode.add_argument("--image", action="store_true")
    args = p.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        stage(args.arch, args.https, Path(tmp), args.image)
