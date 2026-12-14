# SQLite, Lua and posixcheck

These are optional, statically linked native YarixOS programs. They use the
C SDK and ordinary guest filesystem permissions. No Linux runner or background
service is involved.

## Build and verify

Build the two release images first. Install the [SDK prerequisites](../../docs/sdk.md#native-c-ports).
The build reuses SQLite 3.49.1 from the Qt 6.8.3 source cache. Set SQLITE_SRC
to a matching directory containing sqlite3.c and sqlite3.h for an offline
build. The script verifies both files. Lua 5.4.7 is downloaded from lua.org
or read from LUA_ARCHIVE and verified before extraction. Run sequentially
because the builds share a source cache.

```sh
set -e
for arch in aarch64 x86_64; do
    sdk/install "$arch"
    ports/native10/build.sh "$arch"
    python3 xtask/tests/phase10.py "$arch" --bench
done
```

Each target/native10/<arch> directory contains three executables and the Lua
and math licenses. The test uses a temporary user disk and copies the tools
from a shared directory. For manual use, share the matching directory or
extract the matching tarball into the guest share. Run the following in YarixOS.

```sh
cp /shared/sqlite3 /data/sqlite3
cp /shared/lua /data/lua
cp /shared/posixcheck /data/posixcheck
chmod 755 /data/sqlite3
chmod 755 /data/lua
chmod 755 /data/posixcheck
/data/posixcheck
/data/lua -e 'print(math.sqrt(81))'
/data/sqlite3 /data/demo.db 'create table if not exists notes(body text);'
/data/sqlite3 /data/demo.db 'select count(*) from notes;'
```

## sqlite3

The command takes a database name and an SQL string. Use an absolute path
or :memory:. Rows are printed with pipe separators. The upstream SQLite engine
uses a native VFS with positioned I/O, file synchronization and rollback
journals. This is a small command frontend. Dot commands, extensions, ATTACH,
WAL, threaded access and local time conversion are unavailable. Temporary
tables are memory-backed. SQLite uses pread and pwrite. The separate posixcheck
program exercises shared mappings.

A single exclusive /data/.yarix-sqlite.lock file serializes disk sessions
even on different databases. Other SQLite implementations do not honor this
lock. Avoid concurrent external writers. An interrupted process may leave a
stale lock. Verify that no instance remains before manually removing a stale
lock. Leave the rollback journal for SQLite recovery. Directory sync and
power-loss recovery have not been validated. Use test data.

## lua

Run a script filename, -e with a chunk, or -v. The upstream VM includes
base, coroutine, math, string, table and UTF-8 libraries. The frontend
provides arg. Package loading, OS, I/O and debug libraries and an interactive
REPL are omitted. The base library can still load files with guest permissions.
The port supplies protected-call register saves for each ABI and decimal
conversion for numeric output. The SDK's small printf does not implement
all floating-point string.format conversions.

## posixcheck

Checks environment updates and PATH search, child exit status, raw PTY
handoff through spawn, local sockets, timed semaphores, shared file aliases,
signal masks and thread-local storage. The companion
`python3 xtask/tests/posix_suite.py ARCH` also checks shell profiles and job
status handling on a disposable guest disk.

The program prints the first failed assertion and returns a
nonzero status on failure. Launch by absolute path so the child verification
can re-execute the same file. It requires a writable /data directory and
permission to spawn a child and thread. The PARTIAL and UNSUPPORTED lines
describe known limits, not a POSIX certification. See the
[SDK semantics](../../docs/sdk.md#shared-files-and-threading) and
[benchmark results](../../docs/phase10-performance.md).
