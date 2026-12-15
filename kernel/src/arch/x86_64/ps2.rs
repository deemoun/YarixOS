//! Boot CPU i8042 driver. IRQ1 and IRQ12 feed fixed queues without allocating.
use super::console::{read, write};
use core::{arch::asm, cell::UnsafeCell};
use yarixos_abi::{InputEvent, input::*};

struct Ring<T: Copy, const N: usize> {
    data: [T; N],
    head: usize,
    len: usize,
}
impl<T: Copy, const N: usize> Ring<T, N> {
    const fn new(value: T) -> Self {
        Self {
            data: [value; N],
            head: 0,
            len: 0,
        }
    }
    fn push(&mut self, value: T) {
        if self.len < N {
            self.data[(self.head + self.len) % N] = value;
            self.len += 1;
        }
    }
    fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let v = self.data[self.head];
        self.head = (self.head + 1) % N;
        self.len -= 1;
        Some(v)
    }
}
const EMPTY: InputEvent = InputEvent {
    time_ns: 0,
    device: 0,
    kind: 0,
    ev_type: 0,
    code: 0,
    _reserved: 0,
    value: 0,
    raw: 0,
};
struct Controller {
    keys: Ring<u8, 256>,
    events: Ring<InputEvent, 1024>,
    extended: bool,
    pause: u8,
    shift: u8,
    caps: bool,
    ctrl: u8,
    pad: Option<crate::touchpad::Pad>,
    packet: [u8; 3],
    index: usize,
    buttons: u8,
}
struct Local(UnsafeCell<Controller>);
// SAFETY: only the boot CPU runs and every access occurs with IRQs masked.
unsafe impl Sync for Local {}
static STATE: Local = Local(UnsafeCell::new(Controller {
    keys: Ring::new(0),
    events: Ring::new(EMPTY),
    extended: false,
    pause: 0,
    shift: 0,
    caps: false,
    ctrl: 0,
    pad: None,
    packet: [0; 3],
    index: 0,
    buttons: 0,
}));
fn access<R>(f: impl FnOnce(&mut Controller) -> R) -> R {
    // SAFETY: interrupt gates and their kernel callers run with IF clear; no reference escapes.
    unsafe { f(&mut *STATE.0.get()) }
}
impl Controller {
    fn event(&mut self, kind: u8, ty: u16, code: u16, value: i32) {
        self.events.push(InputEvent {
            kind,
            device: kind,
            ev_type: ty,
            code,
            value,
            raw: value,
            ..EMPTY
        })
    }
    fn key(&mut self, b: u8) {
        if self.pause > 0 {
            self.pause -= 1;
            return;
        }
        if b == 0xe1 {
            self.pause = 5;
            return;
        }
        if b == 0xe0 {
            self.extended = true;
            return;
        }
        let ext = core::mem::take(&mut self.extended);
        let k = b & 127;
        let down = b & 128 == 0;
        let code = if ext {
            match k {
                0x1d => 97,
                0x38 => 100,
                0x48 => 103,
                0x50 => 108,
                0x4b => 105,
                0x4d => 106,
                0x1c => 96,
                0x53 => 111,
                0x47 => 102,
                0x4f => 107,
                0x49 => 104,
                0x51 => 109,
                _ => return,
            }
        } else {
            k as u16
        };
        self.key_event(code,down);
    }
    fn key_event(&mut self,code:u16,down:bool){
        self.event(KIND_KEYBOARD, EV_KEY, code, i32::from(down));
        self.event(KIND_KEYBOARD, EV_SYN, SYN_REPORT, 0);
        if code == 42 || code == 54 {
            let bit = if code == 42 { 1 } else { 2 };
            if down {
                self.shift |= bit
            } else {
                self.shift &= !bit;
            }
            return;
        }
        if code == 29 || code == 97 {
            let bit = if code==97 { 2 } else { 1 };
            if down {
                self.ctrl |= bit
            } else {
                self.ctrl &= !bit;
            }
            return;
        }
        if !down {
            return;
        }
        if code == 58 {
            self.caps = !self.caps;
            return;
        }
        let shift = self.shift != 0;
        let mut c = match code {
            2..=13 => {
                (if shift {
                    b"!@#$%^&*()_+"
                } else {
                    b"1234567890-="
                })[(code - 2) as usize]
            }
            16..=25 => b"qwertyuiop"[(code - 16) as usize],
            30..=38 => b"asdfghjkl"[(code - 30) as usize],
            44..=50 => b"zxcvbnm"[(code - 44) as usize],
            28 | 96 => 13,
            14 => 127,
            15 => 9,
            57 => 32,
            1 => 27,
            26 | 27 | 39 | 40 | 41 | 43 | 51 | 52 | 53 => {
                let n = [26, 27, 39, 40, 41, 43, 51, 52, 53]
                    .iter()
                    .position(|v| *v == code)
                    .unwrap();
                (if shift { b"{}:\"~|<>?" } else { b"[];'`\\,./" })[n]
            }
            _ => return,
        };
        if c.is_ascii_alphabetic() {
            if self.ctrl != 0 {
                c &= 31;
            } else if shift ^ self.caps {
                c = c.to_ascii_uppercase();
            }
        }
        if !super::screen::graphical() { self.keys.push(c); }
    }
    fn mouse(&mut self, b: u8) {
        if let Some(pad)=&mut self.pad {
            let Some(m)=pad.feed(b,crate::tasks::uptime_ms()+10*crate::tasks::nested_ticks()) else{return};
            if m.wheel!=0{self.event(KIND_MOUSE,EV_REL,REL_WHEEL,m.wheel)}
            if m.horizontal!=0{self.event(KIND_MOUSE,EV_REL,REL_HWHEEL,m.horizontal)}
            if m.dx!=0{self.event(KIND_MOUSE,EV_REL,REL_X,m.dx)}
            if m.dy!=0{self.event(KIND_MOUSE,EV_REL,REL_Y,m.dy)}
            for (mask,code) in [(1,BTN_LEFT),(2,BTN_RIGHT)]{
                if (m.buttons^self.buttons)&mask!=0{self.event(KIND_MOUSE,EV_KEY,code,i32::from(m.buttons&mask!=0))}
            }
            self.buttons=m.buttons;
            if m.tap{
                self.event(KIND_MOUSE,EV_KEY,BTN_LEFT,1);
                self.event(KIND_MOUSE,EV_SYN,SYN_REPORT,0);
                self.event(KIND_MOUSE,EV_KEY,BTN_LEFT,0);
            }
            self.event(KIND_MOUSE,EV_SYN,SYN_REPORT,0);
            return
        }
        if self.index == 0 && b & 8 == 0 {
            return;
        }
        self.packet[self.index] = b;
        self.index += 1;
        if self.index < 3 {
            return;
        }
        self.index = 0;
        let [flags, x, y] = self.packet;
        for (mask, code) in [(1, BTN_LEFT), (2, BTN_RIGHT), (4, BTN_MIDDLE)] {
            if (flags ^ self.buttons) & mask != 0 {
                self.event(KIND_MOUSE, EV_KEY, code, i32::from(flags & mask != 0));
            }
        }
        self.buttons = flags & 7;
        if flags & 0xc0 == 0 {
            let dx = x as i32 - if flags & 16 != 0 { 256 } else { 0 };
            let dy = y as i32 - if flags & 32 != 0 { 256 } else { 0 };
            if dx != 0 {
                self.event(KIND_MOUSE, EV_REL, REL_X, dx);
            }
            if dy != 0 {
                self.event(KIND_MOUSE, EV_REL, REL_Y, -dy);
            }
        }
        self.event(KIND_MOUSE, EV_SYN, SYN_REPORT, 0);
    }
}
pub fn key_ready() -> bool {
    access(|s| s.keys.len != 0)
}
pub fn clear_keys(){access(|s| {while s.keys.pop().is_some() {}});}
pub fn key() -> Option<u8> {
    access(|s| s.keys.pop())
}
pub fn event_ready() -> bool {
    access(|s| s.events.len != 0)
}
pub fn event() -> Option<InputEvent> {
    access(|s| s.events.pop())
}
#[unsafe(no_mangle)]
extern "sysv64" fn ps2_interrupt() {
    let status = read(0x64);
    if status & 1 != 0 {
        let b = read(0x60);
        if status & 0xc0 == 0 {
            access(|s| {
                if status & 32 != 0 {
                    if PROBING.load(Ordering::Relaxed){
                        let n=COUNT.load(Ordering::Relaxed);
                        if n<4{REPLY[n].store(b,Ordering::Relaxed);COUNT.store(n+1,Ordering::Release)}
                    }else{s.mouse(b)}
                } else {
                    s.key(b)
                }
            });
        }
    }
}
// Bound controller handshakes in PIT wakeups. Runtime input is IRQ driven.
fn status(mask: u8, value: u8) -> bool {
    for _ in 0..5 {
        if read(0x64) & mask == value {
            return true;
        }
        // SAFETY: the installed PIT gate wakes the boot CPU and preserves its context.
        unsafe {
            asm!("sti", "hlt", "cli", options(nostack));
        }
    }
    false
}
fn send(port: u16, b: u8) -> bool {
    if !status(2, 0) {
        return false;
    }
    write(port, b);
    true
}
static ACTIVE:core::sync::atomic::AtomicBool=core::sync::atomic::AtomicBool::new(false);
pub fn active()->bool{ACTIVE.load(core::sync::atomic::Ordering::Relaxed)}
pub fn init() -> bool {
    if read(0x64) == 255 {
        return false;
    }
    if !send(0x64, 0xad) || !send(0x64, 0xa7) {
        return false;
    }
    for _ in 0..32 {
        if read(0x64) & 1 == 0 {
            break;
        }
        read(0x60);
    }
    if !send(0x64, 0x20) || !status(1, 1) {
        return false;
    }
    let config = read(0x60);
    if !send(0x64, 0x60)
        || !send(0x60, (config | 0x43) & !0x30)
        || !send(0x64, 0xae)
        || !send(0x64, 0xa8)
    {
        return false;
    }
    if !send(0x60, 0xf4) || !status(1, 1) || read(0x60) != 0xfa {
        return false;
    }
    let mouse=if crate::platform::safe(){
        send(0x64, 0xd4) && send(0x60, 0xf4) && status(1, 1) && read(0x60) == 0xfa
    }else{
        PROBING.store(true,Ordering::Release);
        write(0x21,read(0x21)&!4);write(0xa1,read(0xa1)&!16);
        if aux(0xf5,0){
            let synaptics=sliced(0)&&aux(0xe9,3)&&REPLY[2].load(Ordering::Acquire)==0x47 &&
               REPLY[3].load(Ordering::Acquire)&15>=4;
            let multi=synaptics && sliced(2) && aux(0xe9,3) && REPLY[1].load(Ordering::Acquire)&128!=0
                && REPLY[3].load(Ordering::Acquire)&2!=0;
            let mode=|value|sliced(value)&&aux(0xf3,0)&&aux(20,0);
            let width=multi && mode(0xc1);
            if synaptics && (width || mode(0xc0)){
                access(|s|s.pad=Some(crate::touchpad::Pad::with_width_mode(width)));
                crate::warn!("Synaptics PS/2 touchpad: absolute mode, two-finger scroll={width}");
            }else{let _=aux(0xf6,0);}
        }
        let ok=aux(0xf4,0);
        PROBING.store(false,Ordering::Release);
        ok
    };
    if mouse {
        write(0xa1, 0xef);
    }
    ACTIVE.store(true,core::sync::atomic::Ordering::Relaxed);
    crate::bootlog::append(b"i8042 keyboard ready\n");
    crate::warn!("i8042 keyboard active, mouse={mouse}");
    true
}

/// Deliver one USB report atomically with respect to the native input consumer.
pub fn usb_pointer(absolute: bool, x: i32, y: i32, previous: u8, buttons: u8, wheel: i32) {
    access(|s| {
        if absolute {
            if let Some(mode) = super::screen::info() {
                s.event(KIND_MOUSE, EV_ABS, ABS_X, x.clamp(0,32767) * (mode.width as i32 - 1) / 32767);
                s.event(KIND_MOUSE, EV_ABS, ABS_Y, y.clamp(0,32767) * (mode.height as i32 - 1) / 32767);
            }
        } else {
            s.event(KIND_MOUSE, EV_REL, REL_X, x);
            s.event(KIND_MOUSE, EV_REL, REL_Y, y);
        }
        for (mask, code) in [(1,BTN_LEFT),(2,BTN_RIGHT),(4,BTN_MIDDLE)] {
            if (previous ^ buttons) & mask != 0 { s.event(KIND_MOUSE, EV_KEY, code, i32::from(buttons & mask != 0)); }
        }
        if wheel != 0 { s.event(KIND_MOUSE, EV_REL, REL_WHEEL, wheel); }
        s.event(KIND_MOUSE, EV_SYN, SYN_REPORT, 0);
    })
}

pub fn usb_keyboard(old:[u8;8], new:[u8;8]){
    access(|s|yarixos_abi::hid::keyboard(&old,&new,|key,v|s.key_event(key,v!=0)));
}
pub fn usb_mouse(previous:u8,report:&[u8]){
    access(|s|{yarixos_abi::hid::mouse(previous,report,|ty,c,v|s.event(KIND_MOUSE,ty,c,v));s.event(KIND_MOUSE,EV_SYN,SYN_REPORT,0);});
}

use core::sync::atomic::{AtomicBool,AtomicU8,AtomicUsize,Ordering};
static PROBING:AtomicBool=AtomicBool::new(false);
static COUNT:AtomicUsize=AtomicUsize::new(0);
static REPLY:[AtomicU8;4]=[const{AtomicU8::new(0)};4];
fn aux(byte:u8,count:usize)->bool{
    COUNT.store(0,Ordering::Relaxed);
    send(0x64,0xd4)&&send(0x60,byte)&&crate::pcio::wait(5,||COUNT.load(Ordering::Acquire)>count)
        &&REPLY[0].load(Ordering::Relaxed)==0xfa
}
fn sliced(v:u8)->bool{
    aux(0xe6,0)&&(0..4).rev().all(|i|aux(0xe8,0)&&aux((v>>(2*i))&3,0))
}
pub fn touchpad()->bool{access(|s|s.pad.is_some())}
