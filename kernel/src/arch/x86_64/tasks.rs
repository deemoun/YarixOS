//! Timer preemption uses the shared virtual-runtime run queue. Two ring-3
//! workloads run at identical virtual addresses in separate page tables.
use crate::{
    memory::{self, NX, Root, USER, WRITE},
    rq::RunQueue,
};
use alloc::sync::Arc;
use core::{
    arch::{asm, global_asm},
    cell::UnsafeCell,
    sync::atomic::{AtomicU64, Ordering},
};
#[path = "../../proc/elf_header.rs"]
mod elf;
const CODE: usize = 0x1000000000;
const STACK: usize = CODE + 8192;
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct FpState([u8; 512]);
impl FpState {
    fn initial() -> Self {
        let mut state = Self([0; 512]);
        state.0[..2].copy_from_slice(&0x037fu16.to_le_bytes());
        state.0[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        state
    }
}
pub struct Thread {
    fp: UnsafeCell<FpState>,
    pub vruntime: AtomicU64,
    root: Root,
    context: UnsafeCell<Frame>,
    id: usize,
}
// SAFETY: only the bootstrap CPU runs tasks, with IRQs masked on kernel entry.
unsafe impl Sync for Thread {}
impl Thread {
    pub fn is_pinned(&self) -> bool {
        true
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Frame {
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rdi: u64,
    rsi: u64,
    rbp: u64,
    rbx: u64,
    rdx: u64,
    rcx: u64,
    rax: u64,
    vector: u64,
    error: u64,
    rip: u64,
    cs: u64,
    flags: u64,
    rsp: u64,
    ss: u64,
}
struct Scheduler {
    queue: RunQueue,
    current: Arc<Thread>,
    switches: usize,
    exited: usize,
    ticks: u64,
    faulted: bool,
}
struct Cpu(UnsafeCell<Option<Scheduler>>);
// SAFETY: IRQ gates mask interrupts and this port starts a single CPU.
unsafe impl Sync for Cpu {}
static CPU: Cpu = Cpu(UnsafeCell::new(None));
unsafe extern "C" {
    static program_start: u8;
    static program_end: u8;
    fn native_enter(root: usize, frame: *const Frame, fp: *const FpState);
    fn serial_irq();
    fn legacy_irq();
    fn syscall_gate();
    fn page_fault();
    fn general_fault();
    fn invalid_opcode();
    fn double_fault();
    fn default_fault();
}
fn thread(image: usize, id: usize) -> Arc<Thread> {
    let root = Root::kernel(image);
    let entry = if id == 3 || id == 4 {
        let data: &[u8] = if id == 3 {
            include_bytes!(concat!(env!("YARIX_NATIVE_PROGRAMS"), "/true"))
        } else {
            include_bytes!(concat!(env!("YARIX_NATIVE_PROGRAMS"), "/false"))
        };
        let parsed = elf::parse(
            &|offset, out| {
                out.copy_from_slice(&data[offset..offset + out.len()]);
                Ok(())
            },
            data.len(),
            62,
            CODE,
            (),
        )
        .expect("invalid native executable");
        for seg in parsed.segments {
            let end = seg.vaddr + seg.memsz;
            for page in ((seg.vaddr & !4095)..end).step_by(4096) {
                let frame = memory::pages(0);
                let lo = page.max(seg.vaddr);
                let hi = (page + 4096).min(seg.vaddr + seg.filesz);
                if lo < hi {
                    let offset = seg.offset + lo - seg.vaddr;
                    // SAFETY: validated segment bounds and exclusive zeroed destination frame.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            data.as_ptr().add(offset),
                            (frame + lo - page) as *mut u8,
                            hi - lo,
                        )
                    }
                }
                let mut flags = USER;
                if seg.flags & elf::PF_W != 0 {
                    flags |= WRITE;
                }
                if seg.flags & elf::PF_X == 0 {
                    flags |= NX;
                }
                root.map(page, frame, flags);
            }
        }
        parsed.entry
    } else {
        let code = memory::pages(0);
        let start = &raw const program_start as usize;
        let len = (&raw const program_end as usize) - start;
        assert!(len < 4096);
        // SAFETY: immutable linked user instructions copied to a fresh frame.
        unsafe { core::ptr::copy_nonoverlapping(start as *const u8, code as *mut u8, len) }
        root.map(CODE, code, USER);
        CODE
    };
    root.map(STACK, memory::pages(0), USER | WRITE | NX);
    Arc::new(Thread {
        fp: UnsafeCell::new(FpState::initial()),
        id,
        root,
        vruntime: AtomicU64::new(0),
        context: UnsafeCell::new(Frame {
            rip: entry as _,
            cs: 0x23,
            ss: 0x1b,
            rsp: (STACK + 4096 - 8) as _,
            flags: 0x202,
            rdi: if entry == CODE { id as _ } else { 0 },
            ..Frame::default()
        }),
    })
}
#[repr(C, packed)]
struct Pointer {
    limit: u16,
    base: u64,
}
pub fn boot(image: usize) -> ! {
    let first = thread(image, 1);
    let second = thread(image, 2);
    let mut queue = RunQueue::new();
    queue.insert(second);
    for id in 3..=5 {
        queue.insert(thread(image, id));
    }
    let root = first.root.0;
    let frame = first.context.get();
    let fp = first.fp.get();
    // SAFETY: all descriptor storage is permanently owned by the boot CPU.
    // Interrupts are disabled until the first IRETQ into userspace.
    unsafe {
        *CPU.0.get() = Some(Scheduler {
            queue,
            current: first,
            switches: 0,
            exited: 0,
            ticks: 0,
            faulted: false,
        });
        let stack = memory::pages(3) + 32768;
        let tss = memory::pages(0);
        ((tss + 4) as *mut u64).write_unaligned(stack as u64);
        ((tss + 102) as *mut u16).write_unaligned(104);
        let descriptor =
            103 | ((tss & 0xffffff) << 16) | (0x89usize << 40) | ((tss & 0xff000000) << 32);
        let gdt = memory::pages(0);
        let entries = [
            0,
            0x00af9a000000ffff,
            0x00cf92000000ffff,
            0x00cff2000000ffff,
            0x00affa000000ffff,
            descriptor,
            (tss >> 32),
        ];
        core::ptr::copy_nonoverlapping(entries.as_ptr(), gdt as *mut usize, 7);
        asm!("lgdt [{}]",in(reg)&Pointer{limit:55,base:gdt as _},options(nostack));
        asm!("mov ax,0x28","ltr ax",out("ax")_,options(nostack));
        let idt = memory::pages(0);
        for i in 0..256 {
            let addr = match i {
                6 => invalid_opcode,
                8 => double_fault,
                13 => general_fault,
                14 => page_fault,
                32 => legacy_irq,
                36 => serial_irq,
                128 => syscall_gate,
                _ => default_fault,
            } as *const () as usize;
            let gate = (idt + i * 16) as *mut u64;
            gate.write(
                (addr & 65535) as u64
                    | (8 << 16)
                    | ((if i == 128 { 0xee } else { 0x8e }) << 40)
                    | ((addr as u64 & 0xffff0000) << 32),
            );
            gate.add(1).write((addr >> 32) as u64);
        }
        asm!("lidt [{}]",in(reg)&Pointer{limit:4095,base:idt as _},options(nostack));
        // Remap PIC master/slave and program the PIT (~100 Hz).
        for (port, v) in [
            (0x20, 17),
            (0xa0, 17),
            (0x21, 32),
            (0xa1, 40),
            (0x21, 4),
            (0xa1, 2),
            (0x21, 1),
            (0xa1, 1),
            (0x21, 0xfe),
            (0xa1, 0xff),
            (0x43, 0x36),
            (0x40, 0x9c),
            (0x40, 0x2e),
        ] {
            asm!("out dx,al",in("dx")port as u16,in("al")v as u8,options(nostack));
        }
        crate::warn!("scheduler: entering ring 3");
        native_enter(root, frame, fp);
    }
    crate::platform::abort()
}
#[unsafe(no_mangle)]
extern "sysv64" fn native_trap(f: &mut Frame, fp: &mut FpState) -> usize {
    // SAFETY: only this boot CPU enters through interrupt gates, with IF clear.
    let s = unsafe { (&mut *CPU.0.get()).as_mut().unwrap() };
    let mut exited = false;
    match f.vector {
        32 => {
            // SAFETY: acknowledge the PIC master timer interrupt.
            unsafe { asm!("out 0x20,al",in("al")0x20u8,options(nostack)) };
            s.ticks += 1;
            s.current.vruntime.fetch_add(1, Ordering::Relaxed);
        }
        128 => match f.rax {
            vibe_abi::sys::NOP => {
                f.rax = 0;
                return s.current.root.0;
            }
            vibe_abi::sys::CLOCK_GET => {
                f.rax = s.ticks * 10_000_000;
                return s.current.root.0;
            }
            vibe_abi::sys::PROCESS_EXIT => {
                crate::warn!("process {} exit {}", s.current.id, f.rdi);
                assert_eq!(f.rdi, u64::from(s.current.id == 4));
                exited = true;
                s.exited += 1
            }
            _ => {
                f.rax = (-vibe_abi::err::UNSUPPORTED) as u64;
                return s.current.root.0;
            }
        },
        other => {
            crate::warn!(
                "exception {other} error={:#x} pc={:#x} cs={:#x}",
                f.error,
                f.rip,
                f.cs
            );
            if other != 14 || f.cs & 3 != 3 || s.current.id != 5 || f.error & 7 != 7 {
                crate::platform::abort()
            }
            exited = true;
            s.faulted = true;
        }
    }
    if !exited {
        // SAFETY: current owns its saved frame exclusively until queued.
        unsafe {
            *s.current.context.get() = *f;
            *s.current.fp.get() = *fp;
        };
        s.queue.insert(s.current.clone());
    }
    if let Some(next) = s.queue.pop_front() {
        if next.id != s.current.id {
            s.switches += 1
        }
        // SAFETY: the selected thread has a complete saved interrupt frame.
        unsafe {
            *f = *next.context.get();
            *fp = *next.fp.get();
        }
        s.current = next;
        s.current.root.0
    } else {
        assert!(s.switches >= 2 && s.exited == 4 && s.faulted && s.ticks >= 3);
        crate::warn!(
            "PASS native x86-64: ring3, address spaces, timer preemption, syscalls ({} switches)",
            s.switches
        );
        crate::console::shell()
    }
}
global_asm!(include_str!("traps.S"),nop=const vibe_abi::sys::NOP,clock=const vibe_abi::sys::CLOCK_GET,exit=const vibe_abi::sys::PROCESS_EXIT);
