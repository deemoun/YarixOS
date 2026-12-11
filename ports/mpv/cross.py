"""Write the Meson guest toolchain using the existing native Qt SDK."""
from pathlib import Path
import sys

arch = sys.argv[1]
root = Path.cwd()
sdk = root / "target/qt-sdk" / arch
out = root / "target/player" / arch
headers = root / "target/player/cxx-headers"
flags = [f"--target={arch}-none-elf", "-ffreestanding", "-femulated-tls",
         "-fdata-sections", "-ffunction-sections", "-D_GNU_SOURCE",
         f"-isystem{sdk}/musl-headers/include"]
if arch == "x86_64":
    flags.extend(["-mcmodel=large", "-mno-red-zone"])
cpp_flags = ["-include", str(sdk / "stl/qt-site.h"), f"-idirafter{sdk}/stl", *flags]
link = [f"--target={arch}-linux-gnu", f"--ld-path={sdk}/ld.lld", "-nostdlib",
        "-static", "-Wl,--gc-sections,-e,_start"]
link.extend(str(sdk / lib) for lib in ("open.o", "stdio.o", "strings.o", "libqt_c.a",
                                       "libqt_cxx.a", "libpthread.a", "libyarix_c.a"))
(out / "cross.ini").write_text(f"""[binaries]
c = 'clang'
cpp = ['clang++', '-nostdinc++', '-I{headers}']
ar = '{sdk}/llvm-ar'
pkg-config = '{root}/target/player-sources/pkgconf-2.3.0/build/bin/pkgconf'
[host_machine]
system = 'yarix'
cpu_family = '{arch}'
cpu = '{arch}'
endian = 'little'
[built-in options]
c_args = {flags!r}
cpp_args = {cpp_flags!r}
c_link_args = {link!r}
cpp_link_args = {link!r}
[properties]
needs_exe_wrapper = true
pkg_config_libdir = '{out}/sysroot/lib/pkgconfig'
""")
