# Git HTTPS on LinuxRun

The baseline already includes Git 2.39.5 and MC. Git allowed only the file transport.
Tests ran in disposable QEMU guests on the same host with one emulated CPU and
768 MiB of RAM unless noted. Times are wall-clock milliseconds from writing the
command on serial to its exit marker. Compare within an architecture.

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| System image (MiB) | 157.92 | 170.49 | 187.02 | 199.0 |
| Git --version | 30 | 28 | 270 | 209 |
| Local clone | 101 | 97 | 822 | 608 |
| Local fast-forward pull | 309 | 317 | 2909 | 1845 |
| Local push | 262 | 279 | 2637 | 1752 |
| MC panels | 135 | 135 | 927 | 432 |
| HTTPS clone | unavailable | 484 | unavailable | 1566 |
| HTTPS pull | unavailable | 577 | unavailable | 2290 |
| HTTPS push | unavailable | 437 | unavailable | 1576 |

Git --version uses five launches. The remaining local figures are single
observations in each build. Small differences can be scheduling noise. The
system image excludes separately loaded kernel code. The main addition is
the HTTPS helper with libcurl, GnuTLS, its transitive libraries and CA roots.
The image packer deduplicates identical library bytes.

HTTPS timings are medians of three cycles against the host's loopback Git
smart HTTP backend over TLS. Each cycle clones the current one-file history,
pulls a new commit and pushes another. History grows between cycles. Each
guest resolved git.test through a private DNS fixture. Tests required
untrusted and name-mismatched certificates to fail. The host verified the
pushed file. These numbers do not measure WAN latency or large repositories.

An initial x86_64 build exhausted memory forking fetch-pack on a 512 MiB
guest. The final build shares full read-only system-image pages and copies
them on writable protection changes. A separate 128 KiB incompressible-file
test passed at 512 MiB on x86_64 and 768 MiB on ARM64. It checked the clone
and pull using Git object IDs and the pushed file byte for byte on the host.

## Reproduce

Run the local test on both builds, then the HTTPS tests on the new build.
Use x86_64 or aarch64 as ARCH. The x86_64 low-memory run adds --memory 512.

```sh
python3 xtask/tests/workbench.py ARCH --image
python3 xtask/tests/git_https.py ARCH --runs 3
python3 xtask/tests/git_https.py ARCH --payload-kib 128
```

See [raw measurements](git-https-benchmarks.json) and the [usage guide](../ports/workbench/README.md).
