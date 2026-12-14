# Native CLI ports

Use CMake 3.21+, Ninja and the [C SDK prerequisites](../../docs/sdk.md#native-c-ports).
The build reuses the player source cache. For a standalone build set
PKGCONF_ARCHIVE to the upstream pkgconf-2.3.0.tar.xz and ZLIB_ARCHIVE to
zlib-1.3.1.tar.gz. The build verifies SHA-256 before extraction. Build the
targets in sequence because they share the source cache.

```sh
set -e
for arch in aarch64 x86_64; do
    ports/native-cli/build.sh "$arch"
    python3 xtask/tests/native_cli.py "$arch"
    python3 xtask/tests/sdk_compat.py "$arch"
done
```

Guest tests require built OS images and QEMU. The first test compiles a
separate client using the staged zlib.pc and checks its ELF target, file
offsets, mappings and libc behavior. It then queries package metadata and
round-trips two files through the upstream zlib programs in a disposable guest.

The optional target/native-cli/<arch>/stage contains bin, development headers,
libz.a, pkg-config metadata and upstream licenses. Copy the desired executable
from bin through /shared to /data and run chmod 755 on the copy. For example,
share bin and copy zlib.pc from lib/pkgconfig into the shared directory.

```sh
cp /shared/pkgconf /data/pkgconf
chmod 755 /data/pkgconf
/data/pkgconf --libs /shared/zlib.pc
```

- pkgconf reads package metadata. The lite build disables tracing and uses
  16 KiB buffers to fit the x86_64 stack. Avoid very large metadata or deeply
  nested dependency graphs.
- minigzip -c file writes gzip data to stdout. Use -d -c to decompress.
  Without -c, minigzip can replace the input file.
- gzjoin one.gz two.gz > both.gz combines gzip streams.
- gzappend one.gz two appends an uncompressed file to a gzip file in place.
  Keep a backup before modifying an archive.
