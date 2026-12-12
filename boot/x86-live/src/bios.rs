//! Single boot CPU. IRQ stubs only update the low memory event slots.
use core::{
    alloc::{GlobalAlloc, Layout},
    arch::asm,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
#[global_allocator]
static HEAP: Heap = Heap;
struct Heap;
static NEXT: AtomicUsize = AtomicUsize::new(0x1400000);
static FREE: [AtomicUsize; 27] = [const { AtomicUsize::new(0) }; 27];
fn class(l: Layout) -> usize {
    l.size().max(l.align()).max(8).next_power_of_two().ilog2() as usize
}
// SAFETY: only the boot thread allocates. E820 validated 20..96 MiB.
// Free blocks store one aligned link and are reused only within their class.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let k = class(l);
        let Some(head) = FREE.get(k) else {
            return core::ptr::null_mut();
        };
        let p = head.load(Relaxed);
        if p != 0 {
            // SAFETY: this is the unallocated head of this size class.
            head.store(unsafe { (p as *const usize).read() }, Relaxed);
            return p as _;
        }
        let n = 1usize << k;
        let start = NEXT.load(Relaxed).next_multiple_of(n);
        if start + n > 0x6000000 {
            return core::ptr::null_mut();
        }
        NEXT.store(start + n, Relaxed);
        start as _
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let head = &FREE[class(l)];
        // SAFETY: caller relinquishes an aligned block at least one word long.
        unsafe { p.cast::<usize>().write(head.load(Relaxed)) }
        head.store(p as usize, Relaxed);
    }
}
pub fn abort() -> ! {
    loop {
        // SAFETY: terminal halt on the boot CPU.
        unsafe { asm!("cli", "hlt") }
    }
}
#[allow(dead_code)]
pub enum Input {
    Key(u16, u16),
    Timer,
    Mouse(i32, i32, [bool; 2]),
}
pub struct Firmware {
    pub size: (i32, i32),
    fb: *mut u32,
}
impl Firmware {
    pub fn now(&self) -> u64 {
        // SAFETY: BIOS loader reserves this tick counter for IRQ0, PIT default rate.
        unsafe { (0x4000 as *const u64).read_volatile() * 54925 / 1000 }
    }
    pub fn wait(&self, _: Option<u64>) -> Option<Input> {
        // SAFETY: loader installed IRQ0/1. Interrupts only run during this halt.
        let key = unsafe {
            asm!("sti", "hlt", "cli");
            let p = 0x4008 as *mut u8;
            let k = p.read_volatile();
            p.write_volatile(0);
            k
        };
        Some(match key {
            72 => Input::Key(1, 0),
            80 => Input::Key(2, 0),
            77 => Input::Key(3, 0),
            75 => Input::Key(4, 0),
            61..=64 => Input::Key(key as u16 - 48, 0),
            59 => Input::Key(11, 0),
            60 => Input::Key(12, 0),
            68 => Input::Key(20, 0),
            28 | 57 => Input::Key(0, 13),
            1 => Input::Key(23, 0),
            _ => Input::Timer,
        })
    }
    pub fn present(&self, source: &[u32], damage: &[yarixos_gfx::Rect]) {
        assert_eq!(source.len(), 1024 * 768);
        for rect in damage {
            let r = rect.intersect(&yarixos_gfx::Rect::new(0, 0, 1024, 768));
            if r.w <= 0 {
                continue;
            }
            for y in r.y..r.y + r.h {
                let i = (1024 * y + r.x) as usize;
                // SAFETY: clipped row within the loader's packed VBE framebuffer.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        source.as_ptr().add(i),
                        self.fb.add(i),
                        r.w as usize,
                    )
                }
            }
        }
    }
    pub fn power(&self, reboot: bool) -> ! {
        // SAFETY: QEMU PIIX4 and ICH9 soft-off ports, then halt if unsupported.
        unsafe {
            if reboot {
                asm!("out 0x64,al",in("al")0xfeu8)
            } else {
                for port in [0x604u16, 0xb004] {
                    asm!("out dx,ax",in("dx")port,in("ax")0x2000u16)
                }
            }
        }
        abort()
    }
}
#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(fb: usize) -> ! {
    if fb >= 0x6000000 && fb <= 0x1_0000_0000 - 1024 * 768 * 4 {
        super::desktop(&mut Firmware {
            size: (1024, 768),
            fb: fb as _,
        });
    }
    abort()
}

impl Firmware {
    pub fn devices(&self, list: &mut crate::inspector::Inventory) {
        fn read(addr: u32) -> u32 {
            let value: u32;
            // SAFETY: single boot CPU owns PCI mechanism 1. IRQ stubs never access PCI.
            unsafe {
                asm!("out dx,eax",in("dx")0xcf8u16,in("eax")addr);
                asm!("in eax,dx",in("dx")0xcfcu16,out("eax")value)
            }
            value
        }
        let mut buses = [false; 256];
        buses[0] = true;
        for bus in 0..256 {
            if !buses[bus] {
                continue;
            }
            for slot in 0..32 {
                for f in 0..8 {
                    let addr = 0x80000000 | (bus as u32) << 16 | slot << 11 | f << 8;
                    let ids = read(addr);
                    if ids as u16 != 0xffff {
                        let class = read(addr + 8) >> 8;
                        list.pci(alloc::format!("{bus:02x}:{slot:02x}.{f}"), ids, class);
                        if class >> 8 == 0x0604 {
                            buses[((read(addr + 24) >> 8) & 255) as usize] = true;
                        }
                    } else if f == 0 {
                        break;
                    }
                    if f == 0 && read(addr + 12) & 0x800000 == 0 {
                        break;
                    }
                }
            }
        }
    }
}
