# Linux programs in YarixOS

In the ARM64 desktop Terminal, maximize the window with Alt+F10 and run
`linuxrun /shared/dn`. The Shared directory must contain the ARM64 Linux
Directory Navigator release as `dn`. The guest supplies its dynamic loader
and libraries under `/linux/lib`. The command inherits the shell's working
directory. F10 exits Directory Navigator.

Opening a file in DN submits its absolute guest path to /bin/xdg-open.
The guest opens text files in Editor and DOS programs in DOSBox Pure.
The ARM64 glibc runtime preloads libyarix-desktop.so for this specific
posix_spawnp request. Rebuild it with ports/linux-runtime/build-desktop-shim.sh.

Open **Linux Shell** from the ARM64 or x86-64 desktop launcher for an interactive BusyBox shell.
Commands use the Linux ABI and look for programs in /linux/bin. Try
`printf hello | wc -c` or `printf hello > /data/message; wc -c < /data/message`.
Linux local time follows the fixed offset in Settings → Date & time. The guest
publishes it through `/etc/localtime` at startup and whenever the offset changes.
DN refreshes its clock while running. Use `busybox date` to check local time and
`busybox date -u` for UTC. BusyBox job control is currently unavailable.

A small Linux program and BusyBox are included in the ARM64 image. Try
`linuxrun /examples/linux/hello-aarch64` and
`linuxrun /linux/bin/busybox cat /examples/dos/RUN.BAT | linuxrun /linux/bin/busybox wc -c`.
The second command prints 22. The x86-64 guest also has a static hello example at `/examples/linux/hello-x86_64`.

In Directory Navigator, Utilities → System Information shows the guest release,
hostname and terminal descriptor targets. Alt+Y opens Memory Information and
F5 takes another snapshot. Linux programs can query memory using `sysinfo()`
or `/proc/meminfo`, and read their own resident size from `/proc/self/status`.
Total RAM counts pages managed by the guest allocator.

The ARM64 implementation covers the ELF and syscall paths exercised during
startup and interactive directory navigation. Applications that require
additional Linux services can still fail. Fork snapshots writable private mappings,
and exec replaces a single-threaded caller. Full signal delivery and process groups
are still missing. Loading the
ALSA client library does not imply Linux audio device support.

## Linux Qt windows

Both guest images include the unmodified Linux Qt Analog Clock. In the YarixOS
Terminal run `cd /data` and `tar -xf /examples/linux/QtClock.tar.gz` once.
Then run `linuxrun --window /data/QtClock/analogclock`.
[Display support and package details](../linux-qt/README.md).

## Runtime inputs

The eight ARM64 shared objects come from the Ubuntu root filesystem in
[yinbaiyuan/houzzkit-f1-opensource](https://github.com/yinbaiyuan/houzzkit-f1-opensource/tree/bda0e60bc3e9659cd26b74c18fe24a9273d92717/houzzkit-f1-rootfs-u2404/ubuntu-rootfs/usr/lib/aarch64-linux-gnu).
The ALSA library is packaged under its SONAME, libasound.so.2.
The static BusyBox comes from the arm64v8 musl rootfs in
[docker-library/busybox](https://github.com/docker-library/busybox/tree/fe3cdfb17e118bd901c26be42e44f4d59762dcef/latest/musl/arm64v8).
The x86-64 image uses the upstream static musl BusyBox 1.35.0 binary.
[Binary](https://busybox.net/downloads/binaries/1.35.0-x86_64-linux-musl/busybox) · [Source](https://busybox.net/downloads/busybox-1.35.0.tar.bz2).

Package copyright notices are in `licenses/`. See `SHA256SUMS` for the
staged runtime digests. Directory Navigator is supplied separately.

After building the release guest images, run
`python3 xtask/tests/linux_compat.py arm64 --dn` and
`python3 xtask/tests/linux_compat.py x86_64` to exercise the binaries in QEMU.

The x86-64 loader and its `libc.so.6` and `libm.so.6` come from the glibc
variant of the Docker Official BusyBox image. They are extracted from
`latest/glibc/amd64/rootfs.tar.gz` in `docker-library/busybox` at commit
`dec58942832433fa853dead124714cb80c730571`. The archive SHA-256 is
`37bb94b0940bd40749eced2b83080d1b9912f281ac499a7247e4ce7c385792cc`.

The x86-64 DN runtime also uses Debian libasound2 1.2.8-1+b1 and the
libgcc_s.so.1 already staged for QtClock. The desktop spawn shim and the
freestanding Linux open command are built from the adjacent sources with
`sh ports/linux-runtime/build-desktop-shim.sh aarch64` or the x86_64 argument.
The Linux helpers submit the resolved path to the same native opener as Files.
Test a local DN release with `python3 xtask/tests/file_opener.py x86_64 --dn PATH`
or substitute aarch64 and the corresponding Linux executable.

The x86-64 libpthread compatibility object comes from Debian Bookworm
libc6 2.36-9+deb12u14 (amd64). Its notice is in licenses/x86-libpthread.txt.
app-command.c builds the Linux Shell command template for each guest.
