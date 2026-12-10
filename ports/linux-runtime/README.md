# Linux programs in YarixOS

In the ARM64 desktop Terminal, maximize the window with Alt+F10 and run
`linuxrun /shared/dn`. The Shared directory must contain the ARM64 Linux
Directory Navigator release as `dn`. The guest supplies its dynamic loader
and libraries under `/linux/lib`. The command inherits the shell's working
directory. F10 exits Directory Navigator.

A small Linux program and BusyBox are included in the ARM64 image. Try
`linuxrun /examples/linux/hello-aarch64` and
`linuxrun /linux/bin/busybox cat /examples/dos/RUN.BAT | linuxrun /linux/bin/busybox wc -c`.
The second command prints 22. The native x86-64 guest supports the static
hello example at `/examples/linux/hello-x86_64`.

In Directory Navigator, Utilities → System Information shows the guest release,
hostname and terminal descriptor targets. Alt+Y opens Memory Information and
F5 takes another snapshot. Linux programs can query memory using `sysinfo()`
or `/proc/meminfo`, and read their own resident size from `/proc/self/status`.
Total RAM counts pages managed by the guest allocator.

The ARM64 implementation covers the ELF and syscall paths exercised during
startup and interactive directory navigation. Applications that require
additional Linux services, including fork/exec, can still fail. Loading the
ALSA client library does not imply Linux audio device support.

## Runtime inputs

The eight ARM64 shared objects come from the Ubuntu root filesystem in
[yinbaiyuan/houzzkit-f1-opensource](https://github.com/yinbaiyuan/houzzkit-f1-opensource/tree/bda0e60bc3e9659cd26b74c18fe24a9273d92717/houzzkit-f1-rootfs-u2404/ubuntu-rootfs/usr/lib/aarch64-linux-gnu).
The ALSA library is packaged under its SONAME, libasound.so.2.
The static BusyBox comes from the arm64v8 musl rootfs in
[docker-library/busybox](https://github.com/docker-library/busybox/tree/fe3cdfb17e118bd901c26be42e44f4d59762dcef/latest/musl/arm64v8).
Package copyright notices are in `licenses/`. See `SHA256SUMS` for the
staged runtime digests. Directory Navigator is supplied separately.

After building the release guest images, run
`python3 xtask/tests/linux_compat.py arm64 --dn` and
`python3 xtask/tests/linux_compat.py x86_64` to exercise the binaries in QEMU.
