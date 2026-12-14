# Phase 14.6 and 14.7 on ARM64 and x86_64

## Filesystem

YarixFS already held unlinked inodes open and replaced names in one
filesystem operation. The native regression now exercises both paths with
live descriptors, including a zero link count on the replaced inode. It
checks file contents after unlink and ownership changes through an open
descriptor. This is a live namespace test, not a new power-loss guarantee.

- Use `flock` for shared and exclusive whole-file advisory locks. A
  conflicting request waits for release unless it specifies `LOCK_NB`.
  Duplicates share ownership. Lock conversion can release the old lock
  before acquiring the new one. POSIX byte-range locks remain unsupported.
- Use `SEEK_DATA` and `SEEK_HOLE` to walk allocated extents. A gap reads
  as zeros. Allocated blocks containing zeros count as data. The end of
  the file terminates the last data extent. Seeking at or beyond EOF with
  either operation returns ENXIO. No disk format migration is needed.
- Native `fchown` accepts -1 to preserve each ID independently and uses
  inode permissions even after unlink. The test also checks mode changes
  and rejection of an unauthorized UID change.
- File Activity reports successful native operations, including ownership,
  mode changes, locking and rename destinations. The single privileged
  observer receives a drop count when the bounded stream overflows.
  Paths on existing descriptors describe the original open. Direct LinuxRun
  calls can bypass this feed. It does not implement Linux inotify.

## Terminal workbench

The image ships `vim` (Vim Tiny), `htop`, `tmux` and GNU `screen` through
ypkg and LinuxRun. Run `ypkg info vim` or `man tmux` in Terminal. The old
native process viewer is available as `ytop`. htop uses a partial procfs
view. CPU accounting is approximate. LinuxRun supplies /proc/loadavg with
1, 5 and 15 minute averages of runnable threads. Samples use existing
scheduler events at five-second intervals. The first few seconds normally
show zeros. YarixOS does not classify blocked I/O as Linux D-state tasks.

In Directory Navigator, open Utilities → Network Information to inspect
the external interface (eth0) and loopback (lo). LinuxRun supports
read-only route netlink queries for interface discovery, SIOCGIFINDEX
and per-interface sysfs traffic counters. An idle interface shows 0 B/s.
The link state alone does not demonstrate Internet access.

Run `python3 xtask/tests/linux_monitoring.py ARCH` with aarch64 or x86_64
after building release media to check both applications on an isolated LAN.

```sh
vim /data/notes.txt
htop -C
tmux -L test new-session -d -s probe
tmux -L test send-keys 'echo pane-$((21+22))' Enter
tmux -L test capture-pane -p
tmux -L test kill-server
screen -dmS probe /linux/workbench/libexec/bash -i
screen -ls
screen -S probe -X quit
```

The serial console and desktop Terminal use a bidirectional slave for
interactive shells. In tmux use Ctrl-B followed by D to detach, then run
`tmux attach -t probe` for a session named probe on the default server.
Phase 15 added repeated Screen reattachment with `screen -ln -r probe`.
Named reattachments now check for a live detached session on hangup. See [Phase 15](phase15-posix.md).

Numbered PTYs are kernel-managed and owner-restricted. Open the unlocked
slave by name from a separate process, including after exec. There are
128 slots. A master retains a never-opened slave until first use. Do not
rely on directory enumeration or reopening after the last slave closes.
Packet mode supplies the data prefix without all flow-control events.
Local socket marker files may survive an abnormal server exit.

The interactive Bash check stops and resumes a pipeline, then interrupts
it. Native handlers cover QUIT, ALRM, TTIN and TTOU in addition to the
earlier signals. Explicit ALRM delivery does not provide interval timers.
The packaged compatibility library dispatches ordinary unblocked
self-signals synchronously for single-threaded applications. LinuxRun
still lacks general asynchronous Linux signal frames, queued real-time
delivery and full terminal background-access enforcement. SSH accepts
additional named signal requests alongside window changes. A live remote
client session remains to be validated.

## Reproduce

Build the release images and install the SDK for both targets first.

```sh
for arch in aarch64 x86_64
do
    python3 xtask/tests/posix_suite.py "$arch"
    python3 xtask/tests/sdk_compat.py "$arch"
    python3 xtask/tests/workbench.py "$arch" --image
done
cargo test -p yarixos-ssh
cargo xtask test --timeout 900
```
