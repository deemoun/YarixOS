# Phase 14.4 and 14.5 on ARM64 and x86_64

## Memory mappings

The native disk cache identifies each mapped page by filesystem, inode and
page offset. Two overlapping MAP_SHARED views can start at different offsets
and come from different descriptors. Read-only views see stores without
msync and retain their own protection ceiling. The file descriptor must
authorize access on every cache lookup. A shared semaphore uses the same
wait key through both aliases, including after fork.

ARM64 shares a page identity before a zero page has a physical frame.
x86_64 shares a reference-counted frame and keeps ordinary VMO page lists
compact. The last backing reference releases the physical page. Weak
metadata is pruned during mapping and release, with additional cleanup
under pressure on x86_64. There is no background cache daemon.

Use msync(MS_SYNC) for durability. SDK write and pwrite update mapped
disk pages. Ordinary reads by another process can still require the writer
to synchronize. This cache covers native mapped files and descriptor
writes. It does not unify LinuxRun, every filesystem and the disk block
cache. A writable SDK view retains a comparison buffer. Coordinate
concurrent writers, size the file before mapping and unmap shared views
in full.

Private whole pages in immutable system files can share image storage.
ARM64 faults them in from a frozen image and copies a page directly on a
write fault. x86_64 uses read-only image translations and allocates private
frames on write. Private files on writable disks still load at mapping time.
Their contents are staged in page-sized chunks. ARM64 can leave all-zero
pages uncommitted. The x86_64 sandbox retains charged allocations.

On native mmap ranges, MADV_WILLNEED requests population and MADV_DONTNEED
discards unlocked private anonymous pages. NORMAL, RANDOM and SEQUENTIAL
validate the range without changing readahead. mlock and munlock round to
pages. YarixOS has no swap. A lock prevents SDK discard and does not
guarantee that a later copy-on-write fault will never allocate. Discarding
part of a mapping can leave backing storage referenced by other views.
The x86_64 discard path requires a lazy reservation. No automatic eviction
of live dirty pages is implemented.

## Native libraries and packages

Use `ypkg libs NAME` for a package's library closure and `ypkg why NAME`
for installed dependents and minimum versions. A program still receives
only the libraries reached through its signed dependency graph. Global
symbol lookup never searches arbitrary writable paths.

Use RTLD_GLOBAL to promote a provider. RTLD_DEFAULT and the handle returned
by dlopen(NULL, RTLD_NOW) search promoted libraries and their dependencies.
A library bound through a global provider holds a reference until unload.
RTLD_NOLOAD can promote an already loaded handle. dlerror state is local
to the calling thread. Native objects use eager relocation and the existing
12-library limit. The main executable's static symbol table is outside this
lookup scope.

C executables built with the SDK now use the same emulated TLS machinery
as hosted C++. Tests cover initialized and aligned C TLS, isolated workers,
C++ thread-local destructors and selective reverse-order __cxa_finalize.
The C runtime adds posix_memalign, asprintf, strsep and strlcat. The native
pkgconf port uses SDK strlcpy and strlcat. DSOs still use the restricted
native ELF profile. ELF TLS inside DSOs, symbol versioning, cross-DSO
exceptions and general Linux dynamic linking remain outside this profile.

## Reproduction

Build release images first. Run the guest suites with disposable data disks.
Build native ports sequentially because they share extracted source trees.

```sh
cargo xtask test --timeout 900
for arch in aarch64 x86_64; do
    sdk/install "$arch" --cxx
    ports/native-cli/build.sh "$arch"
    ports/native-cxx/build.sh "$arch"
    ports/native10/build.sh "$arch"
    for suite in posix_suite sdk_compat native_cli native_cxx phase10; do
        python3 "xtask/tests/$suite.py" "$arch"
    done
    python3 xtask/tests/workbench.py "$arch" --image
    python3 xtask/tests/process_bench.py "$arch" --fork
done
```

For signed libraries, use [disposable key fixtures](sdk.md#compatibility-checks)
and run `python3 xtask/tests/native_dso.py ARCH SEED`. Remove the test
public key and rebuild both release images. The signed test exercises two
libraries, a startup import, symbol visibility, an incompatible update,
rollback and dependency removal. The native C++ suite separately checks
the expected loader error when optional providers are absent.

## Measurements

The baseline was 475278d. Each QEMU guest had 768 MiB. Startup is the
median of three batches of 21 calls to posix_spawn, measured to the first
timestamp in child main. Fork metrics use three samples. Free memory is
guest-wide MemFree after batch three.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| Startup, ms | 5.342 | 4.884 | 10 | 10 |
| Fork to child, ms | 0.232 | 0.436 | <10 | <10 |
| Free memory, KiB | 543,040 | 543,056 | 88,988 | 88,920 |
| Clean fork cost, KiB | 40 | 40 | 80 | 84 |
| Dirtying 1 MiB, additional KiB | 1,024 | 1,024 | 1,028 | 1,028 |

ARM64 startup was 8.6% faster in this sample. The higher fork median
deserves follow-up. Two repeat runs on the new image measured 0.436 and
0.480 ms, with individual times from 0.220 to 1.286 ms. The baseline
itself ranged from 0.226 to 1.352 ms. The x86_64 clock ticks every 10 ms.

Mapping 512 KiB of /bin/ypkg privately consumed 0 KiB on ARM64 and
4 KiB on x86_64 before touching the mapping in the final run. Writing
one byte per page cost another 512 KiB on both. The test verified the
underlying executable remained unchanged. The anonymous 4 MiB probe used
0 and 8 KiB respectively before writes.

The ARM64 full suite passed 152 kernel and 301 userspace tests in 419 s
on rerun. A prior run during concurrent builds missed a 10 ms scheduler
bound. The unchanged test measured 2.53–2.56 ms on rerun. Both release
images passed the native POSIX suite after the last changes. Targeted
checks also covered signed library packages, SQLite, Lua, pkgconf, zlib,
Hunspell utilities, the SDK, Bash, Git, Directory Navigator and Midnight
Commander. Both release system directories were checked for the absence
of etc/ypkg.pub. The x86_64 EFI, IMG and ISO hashes matched their sidecars.
