# Memory and scheduling measurements

These measurements compare the local Phase 7 release images with the Phase 8 changes. Each run used a fresh data disk, the graphical desktop, QEMU 11.1.4, one emulated CPU and 512 MiB configured RAM. Boot reservations differ by platform, so compare each architecture with its own baseline. The guest reports allocator memory, not host RSS.

## Results

| Metric | ARM64 before | ARM64 after | x86_64 before | x86_64 after |
|---|---:|---:|---:|---:|
| Free RAM after warmup, KiB | 353,624 | 353,692 | 77,496 | 79,820 |
| Free RAM after five samples, KiB | 353,680 | 353,680 | 77,496 | 79,820 |
| Allocation and page touches, ms | 81.072 | 81.714 | 140 | 130 |
| Mean wakeup delay, ms | 1.973 | 2.432 | 0.312 | < 1 tick |
| Peak wakeup delay, ms | 2.835 | 2.962 | 10 | < 1 tick |
| Thread workload, ms | 397.398 | 412.394 | 330 | 320 |

The timing rows are medians of five runs. Each run allocates an 8 MiB buffer, touches every 4 KiB page and frees the buffer. It repeats that sequence twelve times. Then two compute threads run alongside a thread taking 32 ten-millisecond sleeps. Wakeup delay is elapsed time beyond the requested sleep. The peak row is the median of per-run maxima. See [all samples](phase8-benchmarks.json).

Free RAM on x86_64 rose by 2,324 KiB. Its clock reports 10 ms ticks, so the allocation difference is one tick. Mean wakeup delay on ARM rose by 459 microseconds and thread work took 3.8% longer. The test includes emulation and host scheduling noise. It does not isolate scheduler cost or establish a speedup. The workload primarily measures light contention. Use the kernel scheduler stress tests for deeper queues and SMP.

## Eight-worker stress check

A separate stress probe after the initial changes used eight competing threads. ARM64 finished with a median peak wakeup delay of 2.618 ms. The x86_64 port initially delayed the sleeper by seven ticks (70 ms) behind equally ranked workers. Letting a due timer win a tie at the head of the queue eliminated all observable late ticks in both x86_64 workloads. A zero in the raw data means the clock did not detect a late tick. Sub-tick latency remains unknown. The eight-worker median elapsed time increased from 810 to 830 ms with this change. This comparison isolates the timer change within Phase 8.

A separate 25-run ARM64 stress check started with 353,676 KiB free. It reached 351,616 KiB by run six and remained there at the subsequent checkpoints through run 25. This is consistent with retaining a kernel arena, but the probe cannot identify the owner of the retained memory.

## Repeat

Build the release images and the filesystem utility, then run the probes sequentially on an otherwise idle host.

```sh
cargo build -p yarix-fs --features std --example yarix-fs
cargo xtask build --release
./build-x86.sh --native --both
python3 xtask/tests/pressure.py aarch64
python3 xtask/tests/pressure.py x86_64
python3 xtask/tests/pressure.py aarch64 --stress
python3 xtask/tests/pressure.py x86_64 --stress
```

## What changed

- Both kernels track nonempty buddy orders with one bitmap. System Monitor shows the largest contiguous free block alongside free memory. A small largest block can explain failures of large contiguous allocations even when total free RAM looks adequate.
- ARM64 releases spare slabs before refusing a user page at the memory reserve. Its existing tickless scheduler keeps 10 ms slices with up to three contenders, 5 ms with four to seven, and 2.5 ms with eight or more. Idle CPUs receive no new timers.
- x86_64 packs small kernel objects into slabs and returns empty pages immediately. Concurrent native launches of the same immutable system executable can share read-only segments. Writable segments remain private. Process accounting excludes page tables and includes mapped buffers, with proportional accounting by mapping owner. A partially mapped buffer shared across processes is an estimate.
- The x86_64 scheduler bounds sleeper credit to one normal tick and starts new tasks at the current virtual runtime floor. This port still uses one scheduling CPU.
- In System Monitor, **Processes → Lower priority** sets nice to at least 10 for the process lifetime. It requires the process-management resource and matching ownership or root. Existing sandbox quotas continue to apply.

## Scope

The full bundled release did not reach the test workload with 256 MiB configured. The ARM initrd exceeded the QEMU boot layout and x86_64 stopped in firmware. Testing at 512 MiB does not establish a minimum hardware requirement. The probe does not measure audio underruns, disk cache reclamation, swap, fork cost or real hardware power consumption.
