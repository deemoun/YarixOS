//! Timer preemption uses the shared virtual-runtime run queue. Two ring-3
//! workloads run at identical virtual addresses in separate page tables.
use crate::{
    memory::{self, NX, Root, USER, WRITE},
    rq::RunQueue,
};
use alloc::{sync::Arc, vec::Vec};
#[path = "channel.rs"]
mod channel;
#[path = "userspace.rs"]
mod userspace;
use core::{
    arch::{asm, global_asm},
    cell::UnsafeCell,
    sync::atomic::{AtomicU64, Ordering},
};
use userspace::{Object, ProcessState};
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
    process: alloc::rc::Rc<UnsafeCell<ProcessState>>,
    waiting: core::cell::RefCell<Vec<yarixos_abi::WaitItem>>,
    deadline: core::cell::Cell<u64>,
    lock_wait: core::cell::Cell<Option<(u64, bool)>>,
    futex: core::cell::Cell<Option<usize>>,
    terminated: alloc::rc::Rc<core::cell::Cell<bool>>,
    fsbase: core::cell::Cell<u64>,
    clear_tid: core::cell::Cell<usize>,
    poll_deadline: core::cell::Cell<Option<u64>>,
    signal_mask: core::cell::Cell<u64>,
    cancel_entry: core::cell::Cell<usize>,
    directed: core::cell::Cell<u32>,
    interrupted: core::cell::RefCell<Option<alloc::boxed::Box<(Frame, FpState)>>>,
    errno_cell: core::cell::Cell<usize>,
    name: [u8;32],
    cpu_ticks: AtomicU64,
    pid: usize,
    fp: UnsafeCell<FpState>,
    pub schedule: AtomicU64,
    pub vruntime: AtomicU64,
    root: alloc::rc::Rc<Root>,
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
#[path="../../local_stream.rs"]
mod local_names;
struct Scheduler {
    scrub: Option<yarix_fs::Scrub>,
    ptys: Vec<channel::Published>,
    activity: Option<userspace::Activity>,
    file_locks: Vec<(u64, alloc::rc::Weak<crate::disk::OpenFile>, bool)>,
    local_names: local_names::Registry<channel::Endpoint>,
    services: Option<channel::Endpoint>,
    compositor: Option<channel::Endpoint>,
    audio: Option<channel::Endpoint>,
    updater: Option<alloc::rc::Weak<core::cell::Cell<Option<i64>>>>,
    queue: RunQueue,
    current: Arc<Thread>,
    min_vruntime: u64,
    switches: usize,
    exited: usize,
    retired: Option<Arc<Thread>>,
    image: usize,
    parked: Vec<Arc<Thread>>,
    file_pages: alloc::collections::BTreeMap<[u64; 3], alloc::rc::Weak<memory::FramePage>>,
    libraries: Vec<([u8;32],alloc::rc::Weak<userspace::Frames>)>,
    next_pid: usize,
    idle_ticks: u64,
    ticks: u64,
    faulted: bool,
}
impl Scheduler {
    fn enqueue_woken(&mut self, task: Arc<Thread>) {
        // A sleeper can lead by at most one normal tick. Preserve CPU debt.
        task.vruntime.fetch_max(self.min_vruntime.saturating_sub(5), Ordering::Relaxed);
        if task.deadline.get() <= self.ticks * 10_000_000 {
            self.queue.insert_due(task);
        } else {
            self.queue.insert(task);
        }
    }

    fn enqueue_new(&mut self, task: Arc<Thread>) {
        task.vruntime.fetch_max(self.min_vruntime, Ordering::Relaxed);
        self.queue.insert(task);
    }
}
struct Cpu(UnsafeCell<Option<Scheduler>>);
// SAFETY: IRQ gates mask interrupts and this port starts a single CPU.
unsafe impl Sync for Cpu {}
static CPU: Cpu = Cpu(UnsafeCell::new(None));
unsafe extern "C" {
    static program_start: u8;
    static program_end: u8;
    fn native_enter(root: usize, frame: *const Frame, fp: *const FpState);
    fn keyboard_irq();
    fn mouse_irq();
    fn xhci_irq(); fn spurious_irq(); fn pci_irq();
    fn pci_master_irq();
    fn serial_irq();
    fn legacy_irq();
    fn syscall_gate();
    fn page_fault();
    fn general_fault();
    fn invalid_opcode();
    fn double_fault();
    fn default_fault();
}
fn thread(
    image: usize,
    id: usize,
    program: Option<&[u8]>,
    args: &[u8],
    handles: Vec<Object>,
) -> Arc<Thread> {
    load_thread(image, id, program, args, handles, None, None)
}

fn load_thread(image: usize, id: usize, program: Option<&[u8]>, args: &[u8],
    handles: Vec<Object>, text: Option<alloc::rc::Rc<memory::Text>>,
    library: Option<(alloc::rc::Rc<memory::Text>, elf::Parsed)>) -> Arc<Thread> {
    let root = alloc::rc::Rc::new(Root::kernel(image));
    let entry = if let Some(data) = program {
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
        if let Some((mut group, provider)) = library {
            let fresh = group.pages.is_empty();
            let bytes = group.image;
            map_segments(&root, bytes, &provider, Some((&mut group, fresh)));
            let _ = root.4.set(group);
        }
        if let Some(mut group) = text {
            let fresh = group.pages.is_empty();
            map_segments(&root, data, &parsed, Some((&mut group, fresh)));
            let _ = root.3.set(group);
        } else {
            map_image(&root, data, &parsed);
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
    start_thread(root, entry, id, args, handles)
}

fn map_image(root: &Root, data: &[u8], parsed: &elf::Parsed) {
    map_segments(root, data, parsed, None);
}

fn map_segments(root: &Root, data: &[u8], parsed: &elf::Parsed,
    mut text: Option<(&mut alloc::rc::Rc<memory::Text>, bool)>) {
    let mut index = 0;
    let image = crate::image::immutable(data);
    for seg in &parsed.segments {
        let end = seg.vaddr + seg.memsz;
        for page in ((seg.vaddr & !4095)..end).step_by(4096) {
            let flags = USER | if seg.flags & elf::PF_W != 0 { WRITE } else { 0 }
                | if seg.flags & elf::PF_X == 0 { NX } else { 0 };
            if flags & WRITE == 0 && let Some((group, false)) = &text {
                root.map_borrowed(page, group.pages[index].0, flags);
                index += 1;
                continue;
            }
            let lo = page.max(seg.vaddr);
            let hi = (page + 4096).min(seg.vaddr + seg.filesz);
            // Keep partial pages private so bytes outside the segment stay zero.
            if text.is_none() && flags & WRITE == 0 && lo == page && hi == page + 4096
                && let Some(image) = image
            {
                let offset = seg.offset + (lo - seg.vaddr);
                if (image.as_ptr() as usize + offset) & 4095 == 0 {
                    root.map_image(page, &image[offset..offset + 4096], flags);
                    continue;
                }
            }
            let frame = memory::pages(0);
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
            if flags & WRITE == 0 && let Some((group, true)) = &mut text {
                alloc::rc::Rc::get_mut(group).unwrap().pages.push(memory::FramePage(frame));
                root.map_borrowed(page, frame, flags);
                continue;
            }
            root.map(page, frame, flags);
        }
    }
}

fn start_thread(root: alloc::rc::Rc<Root>, entry: usize, id: usize, args: &[u8], handles: Vec<Object>) -> Arc<Thread> {
    let size = if id >= 6 { 256 * 1024 } else { 4096 };
    for off in (0..size).step_by(4096) {
        root.map(STACK + off, memory::pages(0), USER | WRITE | NX);
    }
    let info = if id >= 6 {
        userspace::startup(&root, id, STACK, size, args, handles.len());
        STACK
    } else {
        0
    };

    make_thread(id, args, handles, root, Frame {
        rip: entry as _, cs: 0x23, ss: 0x1b, rsp: (STACK + size - 8) as _,
        flags: 0x202, rdi: if entry == CODE { id as _ } else { info as _ }, ..Frame::default()
    })
}
fn make_thread(id:usize,args:&[u8], handles:Vec<Object>,root:alloc::rc::Rc<Root>,frame:Frame)->Arc<Thread>{
    Arc::new(Thread {
        process: alloc::rc::Rc::new(UnsafeCell::new(ProcessState::new(handles))),
        waiting: Default::default(),
        deadline: core::cell::Cell::new(u64::MAX),
        lock_wait: Default::default(),
        futex: Default::default(),
        terminated: Default::default(),
        fsbase: Default::default(),
        clear_tid: Default::default(),
        poll_deadline: Default::default(),
        signal_mask: Default::default(),
        cancel_entry: Default::default(), directed: Default::default(), interrupted: Default::default(),
        errno_cell: Default::default(),
        cpu_ticks: AtomicU64::new(0),
        name: {
            let path=args.split(|&b| b==0).next().unwrap_or_default();
            let short=path.rsplit(|&b| b==b'/').next().unwrap_or_default();
            let mut name=[0;32];
            let len=short.len().min(31);
            name[..len].copy_from_slice(&short[..len]);
            name
        },
        pid: id,
        fp: UnsafeCell::new(FpState::initial()),
        id,
        root,
        schedule: AtomicU64::new(0),
        vruntime: AtomicU64::new(0),
        context: UnsafeCell::new(frame),
    })
}
#[repr(C, packed)]
struct Pointer {
    limit: u16,
    base: u64,
}
pub fn boot(image: usize) -> ! {
    let first = thread(image, 1, None, &[], Vec::new());
    let second = thread(image, 2, None, &[], Vec::new());
    let mut queue = RunQueue::new();
    queue.insert(second);
    for id in 3..=5 {
        queue.insert(thread(
            image,
            id,
            match id {
                3 => userspace::program(b"/bin/true"),
                4 => userspace::program(b"/bin/false"),
                _ => None,
            },
            &[],
            Vec::new(),
        ));
    }
    let root = first.root.0;
    let frame = first.context.get();
    let fp = first.fp.get();
    // SAFETY: all descriptor storage is permanently owned by the boot CPU.
    // Interrupts are disabled until the first IRETQ into userspace.
    unsafe {
        *CPU.0.get() = Some(Scheduler {
            services: None,
            compositor: None,
            audio: None,
            ptys: Vec::new(),
            activity: None,
            file_locks: Vec::new(),
            local_names: local_names::Registry::new(),
            updater: None,
            queue,
            current: first,
            min_vruntime: 0,
            switches: 0,
            exited: 0,
            retired: None,
            image,
            parked: Vec::new(),
            file_pages: Default::default(),
            libraries: Vec::new(),
            next_pid: 7,
            scrub: None,
            idle_ticks: 0,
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
                33 => keyboard_irq,
                44 => mouse_irq,
                36 => serial_irq,
                35 | 37..=39 => pci_master_irq,
                40..=43 | 45..=47 => pci_irq,
                48 => xhci_irq, 255 => spurious_irq, 128 => syscall_gate,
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
// Snapshot at kernel entry lets filesystem callbacks read time without borrowing the scheduler.
static ENTRY_TICKS: AtomicU64 = AtomicU64::new(0);
pub fn uptime_ms() -> u64 {
    ENTRY_TICKS.load(Ordering::Relaxed) * 10
}
pub fn file_time_ns() -> u64 {
    let ticks = ENTRY_TICKS.load(Ordering::Relaxed);
    crate::rtc::wall_ns(ticks).map_or(ticks * 10_000_000, |ns| ns as u64)
}
#[unsafe(no_mangle)]
static NESTED_TICKS: AtomicU64 = AtomicU64::new(0);
#[unsafe(no_mangle)]
extern "sysv64" fn native_trap(f: &mut Frame, fp: &mut FpState) -> usize {
    // SAFETY: only this boot CPU enters through interrupt gates, with IF clear.
    let s = unsafe { (&mut *CPU.0.get()).as_mut().unwrap() };
    s.ticks += NESTED_TICKS.swap(0, Ordering::Relaxed);
    ENTRY_TICKS.store(s.ticks, Ordering::Relaxed);
    crate::xhci::changes();
    crate::battery::update(s.ticks);
    crate::ethernet::process(s.ticks);
    if let Some(retired) = s.retired.take() {
        drop(retired);
        // Under pressure release weak metadata left by processes that exited
        // without closing their file mappings. Frames already drop at last use.
        if !s.file_pages.is_empty() && memory::available() < 2048 {
            s.file_pages.retain(|_, page| page.strong_count() != 0);
        }
    }
    let mut yielded = false;
    let mut exited = false;
    let mut parked = false;
    // SAFETY: the boot CPU exclusively owns the running process during a trap.
    let linux = unsafe { (*s.current.process.get()).linux };
    if f.vector == 14 && f.cs & 3 == 3 && f.error & 0x1f == 7 {
        let address: usize;
        // SAFETY: the boot CPU is handling a user write fault with interrupts masked.
        unsafe { core::arch::asm!("mov {}, cr2", out(reg) address, options(nostack, nomem)); }
        if s.current.root.resolve_write(address) {
            return s.current.root.0;
        }
    }
    if linux && f.vector == 128 {
        f.rax = (-38i64) as u64;
        return s.current.root.0;
    }
    if linux && f.vector == 6 && f.cs & 3 == 3 {
        let mut instruction = [0; 2];
        if s.current.root.copy_in(f.rip as usize, &mut instruction).is_ok() && instruction == [0x0f, 0x05] {
            f.rip += 2;
            f.rcx = f.rip;
            f.r11 = f.flags;
            let nr = f.rax;
            // SAFETY: the boot CPU owns the current process during this trap.
            let policy = unsafe { &(*s.current.process.get()).sandbox };
            if nr == 435 && policy.bits() != 0 {
                f.rax = (-38i64) as u64;
                return s.current.root.0;
            }
            if !policy.linux_call(nr,false) || (nr == 56 && !policy.linux_clone(f.rdi)) {
                // SAFETY: the scheduler retains exclusive access to the current process.
                let image = unsafe { &(*s.current.process.get()).lx.image_name };
                crate::bootlog::linux_call(s.current.pid as u64, image, nr, f.rdi, None, -13);
                f.rax=(-13i64) as u64;
                return s.current.root.0;
            }
            let arg = f.rdi;
            let ptr = match nr {
                2 | 4 | 6 | 21 | 59 | 80 => Some(arg),
                257 | 258 | 262 | 267 | 269 | 332 | 439 => Some(f.rsi),
                _ => None,
            };
            let path = ptr.and_then(|p| userspace::linux::string(&s.current.root, p as usize).ok());
            let pid = s.current.pid as u64;
            // SAFETY: this CPU owns the running process; detach the name before dispatch.
            let image = unsafe { (&*s.current.process.get()).lx.image_name.clone() };
            let trace = |result| crate::bootlog::linux_call(pid, &image, nr, arg,
                path.as_deref().and_then(|p| core::str::from_utf8(p).ok()), result);
            match f.rax {
                24 => {
                    trace(0);
                    f.vector = 128;
                    f.rax = yarixos_abi::sys::THREAD_YIELD;
                }
                60 if s.current.id != s.current.pid => {
                    trace(0);
                    userspace::linux::clear_thread_tid(s);
                    f.vector = 128;
                    f.rax = yarixos_abi::sys::THREAD_EXIT;
                    f.rsi = 0;
                    f.rdx = 0;
                }
                60 | 231 => { trace(0); f.vector = 128; f.rax = yarixos_abi::sys::PROCESS_EXIT; f.rdi &= 255; }
                _ => match userspace::linux::call(s, f, fp) {
                    Ok(Some(n)) => {
                        trace(n);
                        f.rax=n as u64;
                        // SAFETY: only the boot CPU modifies the current process.
                        if unsafe {(&*s.current.process.get()).lx.vfork_wait.as_ref().is_some_and(|done| !done.get())} { parked=true; }
                        else {return s.current.root.0;}
                    }
                    Ok(None) => { f.rip -= 2; parked = true; }
                    Err(e) => { trace(e); f.rax = e as u64; return s.current.root.0; }
                }
            }
        }
    }
    match f.vector {
        6 if parked => {},
        32 => {
            // SAFETY: acknowledge the PIC master timer interrupt.
            unsafe { asm!("out 0x20,al",in("al")0x20u8,options(nostack)) };
            s.ticks += 1;
            let ticks = s.current.cpu_ticks.fetch_add(1, Ordering::Relaxed) + 1;
            // SAFETY: timer entry owns the boot CPU scheduler until interrupt return.
            let p = unsafe { &*s.current.process.get() };
            let ext=p.sandbox.bits() & yarixos_abi::sandbox::EXTENDED != 0;
            let (cpu,delay)=if ext {p.sandbox.account(s.ticks*10_000_000,10_000_000)}
                else {(p.sandbox.expired(ticks.saturating_mul(10_000_000)),0)};
            let over=ext && p.sandbox.oversized(s.current.root.private_bytes()+p.mappings.iter().map(|m|m.3 as u64).sum::<u64>());
            if cpu || over {
                userspace::finish(s, if over {yarixos_abi::sandbox::MEMORY_EXIT} else {yarixos_abi::sandbox::CPU_EXIT});
                exited = true;
                s.exited += 1;
            }
            if !exited && delay>0 {
                s.current.deadline.set(s.ticks*10_000_000+delay);
                s.current.waiting.borrow_mut().clear();
                s.parked.push(s.current.clone());
                parked=true;
            }
            // SAFETY: the boot CPU has exclusive scheduler access at the timer interrupt.
            let nice = unsafe { (*s.current.process.get()).nice };
            s.current.vruntime.fetch_add(5 + nice, Ordering::Relaxed);
        }
        128 => match f.rax {
            yarixos_abi::sys::NOP => {
                f.rax = 0;
                return s.current.root.0;
            }
            yarixos_abi::sys::CLOCK_GET => {
                f.rax = s.ticks * 10_000_000;
                return s.current.root.0;
            }
            yarixos_abi::sys::THREAD_EXIT if s.current.id != s.current.pid => {
                userspace::exit_worker(&s.current, f.rsi as usize, f.rdx as usize);
                exited = true;
            }
            yarixos_abi::sys::THREAD_YIELD => {
                f.rax = 0;
                yielded = true;
            }
            yarixos_abi::sys::PROCESS_EXIT => {
                crate::warn!("process {} exit {}", s.current.id, f.rdi);
                if !linux && s.current.id>=6 && f.rdi as i64==yarixos_abi::EXIT_PANIC {
                    crate::warn!("Panic exit pid={} build={}",s.current.pid-5,env!("YARIX_BUILD_ID"));
                    // SAFETY: CPU exception entry owns the current user process.
                    let state = unsafe { &*s.current.process.get() };
                    if state.auth == 0 && f.cs & 3 == 3 {
                        let regs = [
                            f.r15,
                            f.r14,
                            f.r13,
                            f.r12,
                            f.rbp,
                            f.rbx,
                            f.r11,
                            f.r10,
                            f.r9,
                            f.r8,
                            f.rax,
                            f.rcx,
                            f.rdx,
                            f.rsi,
                            f.rdi,
                            u64::MAX,
                            f.rip,
                            f.cs,
                            f.flags,
                            f.rsp,
                            f.ss,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                        ];
                        crate::crash::capture(state.uid, (s.current.pid - 5) as u64, 6, &regs, |a,b| s.current.root.copy_in(a,b).is_ok());
                    }
                    crate::disk::save_crash();
                }
                if s.current.id < 6 {
                    assert_eq!(f.rdi, u64::from(s.current.id == 4));
                }
                userspace::finish(s, f.rdi as i64);
                exited = true;
                s.exited += 1
            }
            _ => {
                match userspace::call(s, f, fp) {
                    Ok(Some(result)) => f.rax = result as u64,
                    Err(e) => f.rax = (-e) as u64,
                    Ok(None) => {
                        // A self-stop has completed. Other parked operations retry on wake.
                        if f.rax == yarixos_abi::sys::FS_IDENTITY && f.rdi == yarixos_abi::identity::SIGNAL {
                            f.rax = 0;
                        } else {
                            f.rip -= 2;
                        }
                        parked = true;
                    }
                }
                if !parked {
                    return s.current.root.0;
                }
            }
        },
        other => {
            crate::warn!(
                "exception {other} error={:#x} pc={:#x} cs={:#x}",
                f.error,
                f.rip,
                f.cs
            );
            if s.current.id>=6 {
                crate::warn!("Fault pid={} thread={} build={}",s.current.pid-5,s.current.id,env!("YARIX_BUILD_ID"));
                // SAFETY: CPU exception entry owns the current user process.
                let state = unsafe { &*s.current.process.get() };
                if state.auth == 0 && f.cs & 3 == 3 {
                    let regs = [
                        f.r15,
                        f.r14,
                        f.r13,
                        f.r12,
                        f.rbp,
                        f.rbx,
                        f.r11,
                        f.r10,
                        f.r9,
                        f.r8,
                        f.rax,
                        f.rcx,
                        f.rdx,
                        f.rsi,
                        f.rdi,
                        u64::MAX,
                        f.rip,
                        f.cs,
                        f.flags,
                        f.rsp,
                        f.ss,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                    ];
                    crate::crash::capture(
                        state.uid,
                        (s.current.pid - 5) as u64,
                        if other == 14 { 11 } else { 4 },
                        &regs, |a,b| s.current.root.copy_in(a,b).is_ok(),
                    );
                }
                crate::disk::save_crash();
            }
            if f.cs & 3 != 3
                || (s.current.id < 6 && (other != 14 || s.current.id != 5 || f.error & 7 != 7))
            {
                crate::platform::abort()
            }
            exited = true;
            if s.current.id == 5 {
                s.faulted = true;
            } else {
                userspace::finish(s, 128 + other as i64);
            }
        }
    }
    if !exited {
        // SAFETY: current owns its saved frame exclusively until queued.
        unsafe {
            *s.current.context.get() = *f;
            *s.current.fp.get() = *fp;
        };
        if !parked {
            s.queue.requeue(s.current.clone(), !yielded);
        }
    }
    if s.current.id < 6 && s.exited == 4 && s.faulted && s.queue.is_empty() {
        assert!(s.switches >= 2 && s.ticks >= 3);
        crate::warn!(
            "PASS native x86-64: ring3, address spaces, timer preemption, syscalls ({} switches)",
            s.switches
        );
        crate::bootlog::append(concat!("YarixOS native ", env!("YARIX_BUILD_ID"), "\n").as_bytes());
        crate::screen::milestone(4, b"System image ready - starting input");
        crate::console::init();
        crate::uhci::init();
        crate::xhci::init();
        if !crate::platform::safe(){
            crate::audio::init();
            crate::ethernet::init();
            crate::battery::init();
        }else{
            crate::console::output(b"Safe mode: RAM only, audio, network, MSI-X and dynamic ACPI disabled\n");
        }
        if crate::platform::diagnostics(){
            crate::console::output(b"Hardware diagnostics: RAM only. Use hardware --report to export.\n");
            for dev in crate::pci::devices(){
                let msg=alloc::format!("PCI {:02x}:{:02x}.{} {:04x}:{:04x} class {:06x}\n",dev.first>>8,(dev.first>>3)&31,dev.first&7,dev.ids>>16,dev.ids&65535,dev.second);
                crate::console::output(msg.as_bytes());
            }
        }
        crate::console::output(
            concat!(
                "YarixOS ",
                env!("CARGO_PKG_VERSION"),
                " ",
                env!("YARIX_BUILD_ID"),
                " native x86-64\n"
            )
            .as_bytes(),
        );
        if crate::platform::base_system() {
            crate::console::output(b"Boot base system: modules disabled\n");
        }
        crate::screen::milestone(5, if crate::ps2::active() || crate::uhci::keyboard() || crate::xhci::keyboard() { b"Keyboard detected - preparing data" } else { b"No supported keyboard - preparing data" });
        crate::disk::mount();
        if !crate::platform::try_mode() && crate::disk::stats().is_ok() {
            s.scrub = Some(Default::default());
        }
        if !crate::platform::try_mode() { crate::shared::mount(); }
        crate::screen::milestone(6, if crate::platform::try_mode() { b"Temporary /data ready - starting desktop" } else if crate::disk::stats().is_ok() { b"Disk /data ready - starting desktop" } else { b"No writable /data - starting desktop" });
        let mut handles = alloc::vec![Object::Console, Object::Input];
        if !crate::platform::base_system()
            && (crate::ps2::active() || crate::uhci::keyboard() || crate::xhci::keyboard())
            && let Some(mode) = crate::screen::info()
        {
            let pages = mode.fb_size as usize / 4096;
            if pages + 2048 < memory::available() {
                handles.push(Object::Display(
                    alloc::rc::Rc::new(core::cell::RefCell::new(alloc::rc::Rc::new(
                        (0..pages)
                            .map(|_| memory::FramePage(memory::pages(0)))
                            .collect(),
                    ))),
                    alloc::rc::Rc::new(core::cell::Cell::new(0)),
                ));
                crate::bootlog::append(b"Display and input passed to init\n");
                crate::warn!("init: graphical session enabled");
            }
        }
        if handles.len() == 2 { crate::screen::console_fallback(); }
        handles.push(Object::Resource(yarixos_abi::rights::BASIC | yarixos_abi::rights::MANAGE | yarixos_abi::rights::OPEN_PROCESS | yarixos_abi::rights::NET_ADMIN | yarixos_abi::rights::POWER | yarixos_abi::rights::DISK_RESIZE | yarixos_abi::rights::MEDIA_EJECT | yarixos_abi::rights::FILE_INSPECT | yarixos_abi::rights::DISK_READ));
        s.queue.insert(thread(
            s.image,
            6,
            userspace::program(b"/bin/init"),
            if crate::platform::try_mode() { b"/bin/init\0try=1" } else { b"/bin/init" },
            handles,
        ));
    }
    userspace::wake(s);
    while s.queue.is_empty() && !s.parked.is_empty() {
        // Only advance the finite boot scan when no user thread is runnable.
        if let Some(cursor) = s.scrub.as_mut() && crate::disk::scrub(cursor) {
            s.scrub = None;
        }
        crate::console::idle(s.scrub.is_some() || crate::ethernet::timed() || crate::battery::active() || s.parked.iter().any(|t| userspace::has_deadline(t)));
        crate::xhci::changes();
        let idle = NESTED_TICKS.swap(0, Ordering::Relaxed);
        s.idle_ticks += idle;
        s.ticks += idle;
        crate::loadavg::sample(s.ticks * 10_000_000, || 0);
        crate::battery::update(s.ticks);
        crate::ethernet::process(s.ticks);
        userspace::wake(s);
    }
    crate::loadavg::sample(s.ticks * 10_000_000, || s.queue.len());
    if let Some(next) = s.queue.pop_front() {
        s.min_vruntime = s.min_vruntime.max(next.vruntime.load(Ordering::Relaxed));
        if next.id != s.current.id {
            s.switches += 1
        }
        // SAFETY: the selected thread has a complete saved interrupt frame.
        unsafe {
            *f = *next.context.get();
            *fp = *next.fp.get();
        }
        if exited {
            s.retired = Some(s.current.clone());
        }
        userspace::linux::set_fs(next.fsbase.get());
        s.current = next;
        userspace::deliver(&s.current, f, fp);
        s.current.root.0
    } else {
        crate::platform::abort()
    }
}
global_asm!(include_str!("traps.S"),nop=const yarixos_abi::sys::NOP,clock=const yarixos_abi::sys::CLOCK_GET,exit=const yarixos_abi::sys::PROCESS_EXIT);

pub fn nested_ticks() -> u64 {
    NESTED_TICKS.load(Ordering::Relaxed)
}

pub(super) fn hw_random(bytes: &mut [u8]) -> bool { userspace::linux::hw_random(bytes) }
