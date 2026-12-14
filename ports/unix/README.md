# Native Unix tools

The builds use the [native C ports](../native-cli/README.md) and
[C++ SDK](../native-cxx/README.md) prerequisites, Meson, Ninja, pkgconf
and curl. Source archives are pinned by SHA-256. Each architecture has
its own configure and build trees. Use the repository root.

```sh
for arch in aarch64 x86_64; do
    ports/unix/build.sh "$arch" || exit 1
    python3 xtask/tests/unix_ports.py "$arch" || exit 1
done
```

The tests require the release images and the yarix-fs host tool. They
copy static executables from target/unix/<arch>/bin to a disposable data
disk. The tools remain optional. No service is added to the base image.

## Git 2.48.1

[probe-git.sh](probe-git.sh) compiles the command dispatcher, init-db,
hash-object, index, lockfile, object store, path, wrapper, object and two
hash implementation units from the upstream release. The standalone
git-hash-object front end links the upstream object hashing code and reads
a regular file through a private mapping. It prints a blob ID without
writing to a repository.

```sh
/data/git-hash-object hello
/data/git-hash-object --sha256 hello
```

The complete modern command dispatcher is not linked. To reproduce the
remaining process compatibility errors, run
`GIT_EXTRA_UNITS=run-command ports/unix/probe-git.sh aarch64`.
The launcher expects fork, execve, additional signals and pthread cancellation.
A future port could route child launches through posix_spawn file actions.

## Legacy local Git

**Use only with trusted, disposable local data.** The separate git binary
uses upstream [Git v0.99](https://github.com/git/git/tree/v0.99) from 2005.
It lacks modern security fixes. Keep it out of your normal PATH. Meson
links the original C commands and target zlib into one executable. Native
links and extended stat fields now allow these source files to compile
without the previous metadata and rename substitutions.

```sh
/data/git init
echo hello > hello
/data/git hash-object -w hello
/data/git cat-file blob ce013625030ba8dba906f756967f9e9ca394464a
/data/git update-cache --add hello
/data/git write-tree
```

There is no clone, fetch, push, checkout or commit.

## GNU nano 7.2

Start `/data/nano note`, type text, press Ctrl-X, Y and Enter. The
non-tiny editor enables UTF-8, the file browser, help, multiple buffers,
color, wrapping and nanorc parsing. The guest test enters Cyrillic and
Chinese text, deletes a wide character and verifies the saved UTF-8 bytes
including a combining accent.

The ANSI adapter batches writes, counts display cells and supports eight
colors. It assumes full-width windows and a fixed terminal size. There
is no mouse support, translated UI, libmagic or passwd enumeration.
External formatters, linters and spell checkers are not bundled. The
test covers serial editing and saving, not every interactive feature or
GUI font. The build uses musl and gnulib for character handling, globbing,
regex and option parsing. No Qt runtime process is needed.

## Midnight Commander preparation

compatcheck exercises file ownership, modes, directory rewind, link
metadata, shared and exclusive lock conflicts, UTF-8 conversion, Unicode
case mapping and terminal widths. unixcheck covers process and IPC calls.
The next port needs a reusable terminal backend with independent panels,
resize handling and function-key tests, plus a GLib compatibility assessment.
The nano-specific ANSI adapter cannot yet drive a two-panel file manager.

Keep upstream COPYING files, musl notices, matching sources and the build
scripts with redistributed binaries. The modern Git source is extracted
under git-modern/git-2.48.1 in each build tree.
