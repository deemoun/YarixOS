//! Only the live EFI application calls these bindings. No ExitBootServices.
use super::efi::*;
use core::{
    alloc::{GlobalAlloc, Layout},
    ptr::{null, null_mut},
    sync::atomic::{AtomicPtr, Ordering},
};
static SERVICES: AtomicPtr<BootServices> = AtomicPtr::new(null_mut());
#[global_allocator]
static POOL: Pool = Pool;
struct Pool;
// SAFETY: single firmware application thread, using LoaderData pool through return.
unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let bs = SERVICES.load(Ordering::Acquire);
        let align = l.align().max(8);
        let Some(len) = l.size().checked_add(align + 8) else {
            return null_mut();
        };
        if bs.is_null() {
            return null_mut();
        }
        let mut raw = null_mut();
        // SAFETY: allocation includes padding and one aligned slot for the pool address.
        unsafe {
            if ((*bs).allocate_pool)(2, len, &mut raw) != 0 {
                return null_mut();
            }
            let p = raw.add(8);
            let p = p.add(p.align_offset(align));
            p.cast::<*mut u8>().sub(1).write(raw);
            p
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        // SAFETY: the allocation header above contains the exact firmware pointer.
        unsafe {
            ((*SERVICES.load(Ordering::Acquire)).free_pool)(p.cast::<*mut u8>().sub(1).read());
        }
    }
}
#[repr(C)]
struct Keyboard {
    reset: usize,
    read: unsafe extern "efiapi" fn(*mut Keyboard, *mut [u16; 2]) -> Status,
    event: Handle,
}
#[repr(C)]
struct Mouse {
    reset: unsafe extern "efiapi" fn(*mut Mouse, u8) -> Status,
    read: unsafe extern "efiapi" fn(*mut Mouse, *mut State) -> Status,
    event: Handle,
    mode: usize,
}
#[derive(Default)]
#[repr(C)]
struct State {
    x: i32,
    y: i32,
    z: i32,
    left: u8,
    right: u8,
}
const POINTER: Guid = Guid(
    0x31878c87,
    0x0b75,
    0x11d5,
    [0x9a, 0x4f, 0, 0x90, 0x27, 0x3f, 0xc1, 0x4d],
);
#[repr(C)]
struct Runtime {
    hdr: TableHeader,
    before_reset: [usize; 10],
    reset: unsafe extern "efiapi" fn(u32, usize, usize, Handle) -> !,
}
static RUNTIME: AtomicPtr<Runtime> = AtomicPtr::new(null_mut());
fn reset(kind: u32) -> ! {
    let r = RUNTIME.load(Ordering::Acquire);
    if !r.is_null() {
        // SAFETY: UEFI runtime ResetSystem, no optional reset data.
        unsafe { ((*r).reset)(kind, 0, 0, null_mut()) }
    }
    loop {
        // SAFETY: terminal failure before system table initialization, EFI runs at CPL0.
        unsafe { core::arch::asm!("cli", "hlt", options(nomem, nostack)) }
    }
}
pub fn abort() -> ! {
    reset(2)
}
pub enum Input {
    Key(u16, u16),
    Mouse(i32, i32, [bool; 2]),
    Timer,
}
pub struct Firmware {
    pub size: (i32, i32),
    bs: &'static BootServices,
    gop: *mut Gop,
    keys: *mut Keyboard,
    mouse: *mut Mouse,
    timer: Handle,
    ticks_per_ms: u64,
    epoch: u64,
}
impl Firmware {
    pub unsafe fn start(table: *mut SystemTable) -> Option<Self> {
        // SAFETY: system table and protocols are firmware-owned for the entire live session.
        unsafe {
            let st = table.as_ref()?;
            let bs = st.boot_services.as_ref()?;
            RUNTIME.store(st.runtime_services.cast(), Ordering::Release);
            SERVICES.store(st.boot_services, Ordering::Release);
            (bs.set_watchdog_timer)(0, 0, 0, null());
            let mut graphics = null_mut();
            if (bs.locate_protocol)(&GOP_GUID, null_mut(), &mut graphics) != 0 {
                return None;
            }
            let gop = graphics.cast::<Gop>();
            let mode = (*gop).mode.as_ref()?;
            let mut size = None;
            for index in 0..mode.max_mode.min(512) {
                let mut bytes = 0;
                let mut ptr = null();
                if ((*gop).query_mode)(gop, index, &mut bytes, &mut ptr) != 0 {
                    continue;
                }
                let info = ptr.as_ref()?;
                let (w, h) = (info.horizontal_resolution, info.vertical_resolution);
                (bs.free_pool)(ptr.cast_mut().cast());
                if (800..=2560).contains(&w) && (600..=1600).contains(&h) {
                    let score = w.abs_diff(1024) + h.abs_diff(768);
                    if size.is_none_or(|(s, _, _, _)| score < s) {
                        size = Some((score, index, w, h))
                    }
                }
            }
            let (_, idx, w, h) = size?;
            if ((*gop).set_mode)(gop, idx) != 0 {
                return None;
            }
            let mut mouse = null_mut();
            if (bs.locate_protocol)(&POINTER, null_mut(), &mut mouse) != 0 {
                mouse = null_mut()
            }
            if !mouse.is_null() {
                let pointer = mouse.cast::<Mouse>();
                ((*pointer).reset)(pointer, 0);
            }
            let mut timer = null_mut();
            if (bs.create_event)(0x80000000, 0, 0, null_mut(), &mut timer) != 0 {
                return None;
            }
            // Calibrate once against a 50 ms firmware one-shot. The timestamp
            // counter keeps input timing independent of the keyboard repeat rate.
            let before = core::arch::x86_64::_rdtsc();
            let mut fired = 0;
            if (bs.set_timer)(timer, 2, 500_000) != 0
                || (bs.wait_for_event)(1, &mut timer, &mut fired) != 0
            {
                return None;
            }
            let epoch = core::arch::x86_64::_rdtsc();
            let ticks_per_ms = (epoch.checked_sub(before)? / 50).max(1);
            let keys = st.con_in.cast::<Keyboard>();
            keys.as_ref()?;
            Some(Self {
                size: (w as i32, h as i32),
                bs,
                gop,
                keys,
                mouse: mouse.cast(),
                timer,
                epoch,
                ticks_per_ms,
            })
        }
    }
    pub fn present(&self, source: &[u32], damage: &[yarixos_gfx::Rect]) {
        let (w, h) = self.size;
        assert_eq!(source.len(), (w * h) as usize);
        for rect in damage {
            let r = rect.intersect(&yarixos_gfx::Rect::new(0, 0, w, h));
            if r.w <= 0 || r.h <= 0 {
                continue;
            }
            // SAFETY: BufferToVideo reads clipped BGRA rows from our packed staging buffer.
            unsafe {
                if ((*self.gop).blt)(
                    self.gop,
                    source.as_ptr(),
                    2,
                    r.x as usize,
                    r.y as usize,
                    r.x as usize,
                    r.y as usize,
                    r.w as usize,
                    r.h as usize,
                    w as usize * 4,
                ) != 0
                {
                    abort()
                }
            }
        }
    }
    pub fn power(&self, reboot: bool) -> ! {
        reset(if reboot { 0 } else { 2 })
    }
    pub fn now(&self) -> u64 {
        // SAFETY: the single x64 EFI application runs at firmware privilege.
        unsafe { core::arch::x86_64::_rdtsc() }.saturating_sub(self.epoch) / self.ticks_per_ms
    }
    pub fn wait(&self, delay: Option<u64>) -> Option<Input> {
        // SAFETY: wait list contains only live firmware events. Read one signalled device.
        unsafe {
            let mut events = [(*self.keys).event, self.timer, null_mut()];
            let n = if self.mouse.is_null() {
                2
            } else {
                events[2] = (*self.mouse).event;
                3
            };
            if (self.bs.set_timer)(
                self.timer,
                if delay.is_some() { 2 } else { 0 },
                delay.unwrap_or(0).saturating_mul(10000),
            ) != 0
            {
                return None;
            }
            let mut idx = 0;
            if (self.bs.wait_for_event)(n, events.as_mut_ptr(), &mut idx) != 0 {
                return None;
            }
            if idx == 1 {
                return Some(Input::Timer);
            }
            if idx == 0 {
                let mut key = [0; 2];
                if ((*self.keys).read)(self.keys, &mut key) == 0 {
                    return Some(Input::Key(key[0], key[1]));
                }
            } else {
                let mut state = State::default();
                if ((*self.mouse).read)(self.mouse, &mut state) == 0 {
                    return Some(Input::Mouse(
                        state.x,
                        state.y,
                        [state.left != 0, state.right != 0],
                    ));
                }
            }
            Some(Input::Timer)
        }
    }
}

// UEFI PCI I/O and USB I/O protocol prefixes through the methods used here.
#[repr(C)]
struct PciIo {
    before_config: [usize; 6],
    read: unsafe extern "efiapi" fn(*mut Self, u32, u32, usize, *mut u32) -> Status,
    through_flush: [usize; 7],
    location: unsafe extern "efiapi" fn(
        *mut Self,
        *mut usize,
        *mut usize,
        *mut usize,
        *mut usize,
    ) -> Status,
}
#[repr(C)]
struct UsbIo {
    transfers: [usize; 6],
    descriptor: unsafe extern "efiapi" fn(*mut Self, *mut u8) -> Status,
    _config_descriptor: usize,
    interface: unsafe extern "efiapi" fn(*mut Self, *mut u8) -> Status,
}
impl Firmware {
    pub fn devices(&self, list: &mut crate::inspector::Inventory) {
        let pci = Guid(
            0x4cf5b200,
            0x68b8,
            0x4ca5,
            [0x9e, 0xec, 0xb2, 0x3e, 0x3f, 0x50, 0x02, 0x9a],
        );
        let usb = Guid(
            0x2b2f68d6,
            0x0cd2,
            0x44cf,
            [0x8e, 0x8b, 0xbb, 0xa2, 0x0b, 0x1b, 0x5b, 0x75],
        );
        // SAFETY: LocateHandleBuffer ByProtocol returns a firmware pool array.
        // HandleProtocol gives the matching protocol for the duration of this
        // synchronous boot snapshot. Descriptor buffers match the USB wire sizes.
        unsafe {
            let locate: unsafe extern "efiapi" fn(
                u32,
                *const Guid,
                *const u8,
                *mut usize,
                *mut *mut Handle,
            ) -> Status = core::mem::transmute(self.bs.locate_handle_buffer);
            for guid in [pci, usb] {
                let mut n = 0;
                let mut handles = null_mut();
                if locate(2, &guid, null(), &mut n, &mut handles) != SUCCESS || handles.is_null() {
                    continue;
                }
                for i in 0..n {
                    let mut ptr = null_mut();
                    if (self.bs.handle_protocol)(*handles.add(i), &guid, &mut ptr) != SUCCESS
                        || ptr.is_null()
                    {
                        continue;
                    }
                    if guid == pci {
                        let p = ptr.cast::<PciIo>();
                        let mut data = [0u32; 3];
                        let (mut seg, mut bus, mut dev, mut fun) = (0, 0, 0, 0);
                        if ((*p).location)(p, &mut seg, &mut bus, &mut dev, &mut fun) == SUCCESS
                            && ((*p).read)(p, 2, 0, 3, data.as_mut_ptr()) == SUCCESS
                            && data[0] as u16 != 0xffff
                        {
                            list.pci(
                                alloc::format!("{seg:04x}:{bus:02x}:{dev:02x}.{fun}"),
                                data[0],
                                data[2] >> 8,
                            );
                        }
                    } else {
                        let p = ptr.cast::<UsbIo>();
                        let mut d = [0u8; 18];
                        let mut iface = [0u8; 9];
                        if ((*p).descriptor)(p, d.as_mut_ptr()) == SUCCESS
                            && d[..2] == [18, 1]
                            && ((*p).interface)(p, iface.as_mut_ptr()) == SUCCESS
                            && iface[..2] == [9, 4]
                        {
                            list.usb(
                                i,
                                u32::from_le_bytes([d[8], d[9], d[10], d[11]]),
                                iface[5],
                                iface[6],
                                iface[7],
                            );
                        }
                    }
                }
                (self.bs.free_pool)(handles.cast());
            }
        }
    }
}
