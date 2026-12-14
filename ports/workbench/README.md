# Terminal workbench on YarixOS

Open Terminal and type `bash`, `git`, `mc`, `vim`, `htop`, `tmux` or `screen`.
All are enabled by default on ARM64 and x86_64. Vim uses the Debian Tiny
build. See [tested terminal workflows](../../docs/phase14-fs-terminal.md)
for multiplexer examples and limitations. No shared folder or archive installation is needed. Use a writable
directory such as /data for repositories.

```sh
git --version
mc
ypkg info git
ypkg info mc
```

The /bin aliases share ypkg's image pages. They check the current account's
installation state on every invocation. Use `ypkg remove mc` to disable the
launcher and `ypkg install mc` to restore it. Git works the same way.
Removal does not free immutable image space or restrict direct access to
the underlying executable. The bundled tools inherit the current directory,
terminal and account permissions. Only immutable system catalog entries
use this path. Third-party packages still use their normal sandbox.

Bash Terminal launches `/bin/terminal /bin/bash -i`. The ypkg alias
sets the library path for libtinfo and preloads the existing terminal
adapter. Readline uses its pselect-to-ppoll translation. The packaged
Bash copyright file is at /linux/workbench/share/bash-copyright.
Debian source packages are [bash](https://deb.debian.org/debian/pool/main/b/bash/)
and [ncurses](https://deb.debian.org/debian/pool/main/n/ncurses/).

These ports run Debian Bookworm's GNU Bash 5.2.15, Git 2.39.5 and GNU Midnight
Commander 4.8.29 as same-architecture LinuxRun processes on the YarixOS
kernel. The static SDK ports in [unix](../unix/README.md) remain separate.
Use trusted local repositories and files. These are pinned compatibility
builds running with your shell's permissions, without a private sandbox.

## Build and test

Run from the repository root with Python 3, curl, bsdtar, Clang and Rust
installed. The builder verifies each Debian archive against packages.json,
uses the existing guest loader and libc, and stages only the shared libraries
reachable from the selected binaries. Downloads go under target/workbench.
If a pinned archive disappears from a mirror, supply the same verified deb
in target/workbench/cache. Rebuild both guest images before testing.

```sh
for arch in aarch64 x86_64; do
    python3 xtask/tests/workbench.py "$arch" --image
done
```

The normal image build invokes build.py with --image. The standalone
archive below is only needed for separate testing. Build it with
`python3 ports/workbench/build.py aarch64` or substitute x86_64.
Omit --image from the test command to test that archive instead.

## Standalone archive

Expose target/workbench/aarch64 or target/workbench/x86_64 as the matching
guest's /shared. In a fresh data directory, run these commands from the
YarixOS shell. Copying to local storage first also works on x86_64 where
LinuxRun cannot read the shared mount directly.

```sh
cd /data
cp /shared/core.tar pkg.tar
linuxrun /linux/bin/busybox tar -xf pkg.tar
rm pkg.tar
chmod 755 workbench/bin/* workbench/libexec/*
/data/workbench/bin/git --version
/data/workbench/bin/mc /data /data/workbench
```

Use Tab to change panels, F3 to view, q to leave the viewer, F5 to copy
and F10 to quit. The launcher uses S-Lang, ASCII borders and no subshell.
The local select adapter translates descriptor sets to LinuxRun poll.
External filesystem plugins are omitted. A warning about /usr/lib/mc/extfs.d
is expected. External editors, external commands and remote panels are untested.

For local Git work, invoke /data/workbench/bin/git in place of git.
Set user.name and user.email in the repository before committing.
The regression test creates a repository, clones it, pushes another commit
to a bare repository and pulls it into the clone. It checks the file and
working tree, then drives MC's viewer and copies a file between panels.
Upload and receive helpers reuse the same executable. Index and pack threads
are limited to one. Run maintenance manually for long-lived repositories.

## HTTPS repositories

The image includes Git's HTTPS helper, libcurl with GnuTLS and the Debian
Mozilla CA bundle. The launcher permits file and HTTPS transports.
The ARM64 launcher has networking on by default. On x86_64 start QEMU
with `./run-x86.sh --ethernet e1000`. Wait for DHCP. Check `ifconfig` for an
IPv4 address, gateway and DNS server. In the guest, replace the example
URL with a repository you can read and write.

```sh
cd /data
git clone https://git.example.org/team/project.git
cd project
git pull --ff-only
git push
```

For an internal CA, supply the trusted PEM file for the command using
`git -c http.sslCAInfo=/data/team-ca.pem clone URL`. The same option applies
to pull and push. Certificate verification stays enabled. The fixtures
test anonymous read and write to a disposable repository. Private hosting
provider sign-in, credential helpers, SSH and large repository performance
are outside this test. Do not put credentials in the URL or shell history.

LinuxRun maps IPv4 stream and connected datagram sockets onto the native
network stack. Glibc reads the current nameservers from /etc/resolv.conf
and uses ordinary connected UDP queries. The compatibility layer supports
nonblocking connect, poll readiness, SO_ERROR and local and peer addresses.
The IP_RECVERR request enables the resolver to use the native connected
socket error path. There is no separate Linux ancillary error queue.
IPv6 and general Internet server socket APIs remain outside this subset.
The restricted Linux package profile still denies Internet socket creation.

## Network regression tests

The tests use Python 3, OpenSSL with -addext, QEMU and host Git with
git-http-backend. The local server binds to loopback. Only the test CA
certificate is shared with the disposable guest. A QEMU network filter
answers git.test without consulting public DNS. The test checks rejection
of an untrusted CA and a hostname mismatch before transferring commits.

```sh
for arch in aarch64 x86_64; do
    python3 xtask/tests/git_https.py "$arch" --runs 3
    python3 xtask/tests/git_https.py "$arch" --payload-kib 128
done
```

For standalone archives, pass --https to build.py to generate https.tar.
Extract it after core.tar and repeat the chmod step. The standalone
workbench.py --https test is an offline loader and error propagation check.
Use git_https.py for actual transfers with the installed image commands.

These archives are for local testing. Consult the corresponding Debian source
packages and copyright files for redistribution requirements.
