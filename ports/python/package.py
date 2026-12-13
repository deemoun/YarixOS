"""Repack pinned Debian binaries and pure Python modules for offline image builds."""
from pathlib import Path
import gzip, hashlib, shutil, subprocess, tempfile, urllib.request, tarfile, io
ROOT = Path(__file__).resolve().parent
OUT = ROOT / "packages"

def build(work):
    for line in (ROOT / "SHA256SUMS").read_text().splitlines():
        digest, name = line.split()
        url = ("debian/pool/main/z/zlib/" if name.startswith("zlib") else
               "debian-security/pool/updates/main/p/python3.11/")
        package = work / name
        if not package.exists():
            urllib.request.urlretrieve("https://deb.debian.org/" + url + name, package)
        if hashlib.sha256(package.read_bytes()).hexdigest() != digest:
            raise ValueError(name)
        dest = work / ("std" if "stdlib" in name else name.split("_")[-1][:-4])
        dest.mkdir(exist_ok=True)
        data = subprocess.check_output(["bsdtar", "-xOf", package, "data.tar*"])
        subprocess.run(["bsdtar", "-xf", "-", "-C", dest], input=data, check=True)
    OUT.mkdir(exist_ok=True)
    for cpu, arch in [("amd64","x86_64"), ("arm64","aarch64")]:
        for lib, f in [("python3", work/cpu/"usr/bin/python3.11"),
                       ("libz.so.1", next((work/cpu/"lib").glob("*/libz.so.1")))]:
            (OUT / f"{lib}-{arch}.gz").write_bytes(gzip.compress(f.read_bytes(), mtime=0))
    for name in ["python3.11-minimal","zlib1g"]:
        shutil.copyfile(work/"amd64/usr/share/doc"/name/"copyright",OUT/(name+".txt"))
    modules = {}
    for part in ["std", "amd64"]:
        lib = work/part/"usr/lib/python3.11"
        for f in lib.rglob("*.py"):
            path = f.relative_to(lib).as_posix()
            if not f.is_symlink() and not path.startswith(("_sysconfigdata", "config-", "test/", "idlelib/", "tkinter/")):
                modules[path] = f
    with tarfile.open(OUT/"stdlib.tar.gz","w:gz",mtime=0) as archive:
        for path, f in sorted(modules.items()):
            data = f.read_bytes()
            entry = tarfile.TarInfo(path)
            entry.size = len(data)
            archive.addfile(entry,io.BytesIO(data))

if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        build(Path(tmp))
