"""Exercise signed DSOs on test images containing the matching /etc/ypkg.pub."""

import argparse
import os
import subprocess
import tempfile
from pathlib import Path

from linux_qt import guest_session, root, wait_for


def run(arch, seed):
    with tempfile.TemporaryDirectory() as tmp:
        share = Path(tmp)

        def build(*args):
            subprocess.run(
                args, check=True, cwd=root, env=dict(os.environ, YARIX_ARCH=arch)
            )

        def sign(name, elf, spec):
            manifest = share / "manifest"
            manifest.write_text(spec)
            build(
                "cargo",
                "run",
                "-q",
                "-p",
                "yarix-update",
                "--example",
                "ypkg",
                "--",
                seed,
                manifest,
                elf,
                share / (name + ".ypkg"),
            )

        a, b = share / "libarith.so.1", share / "libcalc.so.1"
        src = share / "lib.c"

        def arith(version, code):
            src.write_text(code)
            build("sdk/c/so", src, "-o", a)
            sign(
                ["arith", "upgrade", "bad"][version - 1],
                a,
                f"arith {version} none 8 100 0 - library",
            )

        arith(1, "int twice(int x){return x*2;} int twice_direct(int x){return x*2;}")
        src.write_text(
            "extern int twice(int); static int k=3; int *ptr=&k; int compute(int x){return twice(x)+(*ptr)++;}"
        )
        build("sdk/c/so", src, "-o", b, a)
        sign("calc", b, "calc 1 none 8 100 0 arith@1 library")
        arith(2, "int twice(int x){return x*3;} int twice_direct(int x){return x*3;}")
        original = a.read_bytes()
        arith(3, "int twice(int x){return x*3;}")
        src.write_text(r"""
#include <dlfcn.h>
#include <stdio.h>
int main(void) {
    if (dlopen("../outside.so", RTLD_NOW) || !dlerror()) return 1;
    void *a=dlopen("libcalc.so.1", RTLD_NOW);
    if (!a) { puts(dlerror()); return 2; }
    void *b=dlopen("libarith.so.1", RTLD_NOW);
    if (!b || dlclose(b)) return 3;
    int (*compute)(int) = (int (*)(int))dlsym(a,"compute");
    int (*twice)(int) = (int (*)(int))dlsym(a,"twice");
    if (!compute || !twice || dlsym(a,"missing") || !dlerror()) return 4;
    if (dlsym(RTLD_DEFAULT,"compute") || !dlerror()) return 10;
    void *global=dlopen("libcalc.so.1",RTLD_NOLOAD|RTLD_GLOBAL|RTLD_NOW);
    void *self=dlopen(NULL,RTLD_LAZY);
    if (global!=a || !self || dlsym(self,"compute")!=(void *)compute ||
        dlsym(RTLD_DEFAULT,"twice")!=(void *)twice) return 11;
    if (dlclose(self) || dlclose(global)) return 12;
    if (dlsym(RTLD_DEFAULT,"compute")!=(void *)compute ||
        dlsym(RTLD_DEFAULT,"twice")!=(void *)twice) return 14;
    extern int twice_direct(int);
    if(twice_direct(5)!=twice(5)) return 9;
    int first=compute(5);
    if (first!=twice(5)+3 || compute(5)!=first+1) return 5;
    if (dlclose(a) || !dlclose(a)) return 6;
    if (dlsym(RTLD_DEFAULT,"compute") || !dlerror()) return 13;
    a=dlopen("libcalc.so.1",RTLD_NOW);
    if(!a) return 7;
    compute=(int (*)(int))dlsym(a,"compute");
    if(!compute || compute(5)!=first || dlclose(a)) return 8;
    printf("DSO result %d\n",first); return 0;
}
""")
        a.write_bytes(original)
        build("sdk/c/cc", src, "-o", share / "probe", a)
        sign("probe", share / "probe", "probe 1 none 64 100 0 calc@1,arith@1")
        sign("undeclared", share / "probe", "undeclared 1 none 64 100 0 calc@1")
        (share / "index").write_text("probe\ncalc\narith\n")
        with guest_session(arch, shared=share, memory=768) as (guest, _, _):

            def check(command, marker="", rc=0):
                guest.stdin.write(
                    (command + "; echo result-$?-end-$((5+5))\n").encode()
                )
                guest.stdin.flush()
                log = wait_for(guest, b"end-10")
                print(arch, log[-350:].decode(errors="replace"), flush=True)
                assert f"result-{rc}-end".encode() in log and marker.encode() in log, (
                    log[-1000:]
                )

            check("ldd /Applications/FeatherPad.app/bin/featherpad", "libyarixqt")
            check("ldd /shared/libcalc.so.1", "libarith.so.1")
            check("ldd /shared/probe", "twice_direct")
            check("ypkg update /shared", "Verified 3")
            check(
                "ypkg install /shared/undeclared.ypkg", "undeclared startup library", 1
            )
            check("ypkg install probe", "Committed")
            check("ypkg libs probe", "libarith.so.1")
            check("ypkg why arith", "calc requires arith@1")
            check("ypkg run calc", "cannot be launched", 1)
            check("ypkg run probe", "DSO result 13")
            check("ypkg remove arith", "dependency", 1)
            check("ypkg install /shared/upgrade.ypkg", "Committed")
            check("ypkg run probe", "DSO result 18")
            check("ypkg install /shared/bad.ypkg", "incompatible", 1)
            check("ypkg rollback", "Committed")
            check("ypkg run probe", "DSO result 13")
            check("ypkg verify", "Verified")
            for name in ("probe", "calc", "arith"):
                check("ypkg remove " + name, "Committed")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("arch", choices=["aarch64", "x86_64"])
    p.add_argument("seed", type=Path)
    args = p.parse_args()
    run(args.arch, args.seed.resolve())
