use super::*;
use alloc::string::String;
mod alu;
mod audio;
mod child;
mod list;
use child::Child;
mod dialog;
mod fpu;
pub use dialog::{Control, ControlKind, Template};
mod drive;
mod messages;

mod visual;
pub use visual::{Draw, FontEffects};
mod clipboard;
mod interaction;
mod kernel;
mod shell;
mod user;
const GUEST_VERSION: u16 = 0x0b03;
mod workspace;

/// Presentation snapshot passed at a guest message wait.
pub struct Frame<'a> {
    pub local_bitmap: bool,
    pub mdi: bool,
    pub accepts_drop: bool,
    pub size: Option<(u16, u16)>,
    pub wrap: bool,
    pub title: &'a str,
    pub text: Option<&'a str>,
    pub selection: (usize, usize),
    pub commands: &'a [(u16, String)],
    pub menu_flags: &'a [(u16, u16)],
    pub groups: &'a [(String, usize, usize)],
    pub accels: &'a [u8],
    pub drawing: &'a [Draw],
}
#[derive(Default)]
pub struct Input {
    /// Message, wParam, low and high lParam. None means deadline reached.
    pub event: Option<[u16; 4]>,
    pub edit: Option<(String, usize, usize)>,
}
pub trait Host {
    /// Rasterize a text run into an offscreen GDI bitmap when a font backend is available.
    fn bitmap_text(
        &self,
        _pixels: &mut [u32],
        _stride: usize,
        _pos: [i32; 2],
        _text: &str,
        _height: u16,
        _fixed: bool,
        _effects: FontEffects,
        _color: u32,
    ) -> bool {
        false
    }
    /// Logical pixel advance. A graphical host measures the same face it draws.
    fn text_width(&self, text: &str, height: u16, fixed: bool) -> u16 {
        text.chars()
            .map(|c| {
                if fixed {
                    height.div_ceil(2)
                } else {
                    match c {
                        'i' | 'l' | '!' | '.' | ' ' => height.div_ceil(4),
                        'W' | 'M' | '@' => height.saturating_mul(4) / 5,
                        _ => height.div_ceil(2),
                    }
                }
            })
            .fold(0, u16::saturating_add)
    }
    /// One user-supplied snapshot, consumed only on a host drop event.
    fn take_drop(&mut self) -> Option<(String, Vec<u8>)> {
        None
    }
    /// Read-only package snapshot. Never resolve guest requests against the host.
    /// Optional registration data scoped to one standalone guest.
    fn registration(&mut self) -> Option<Vec<u8>> {
        None
    }
    fn package_files(&mut self) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }
    fn settings(&mut self) -> Option<(String, package::Settings)> {
        None
    }
    fn load_drive(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
    fn save_drive(&mut self, _bytes: Vec<u8>) -> Result<()> {
        Ok(())
    }
    fn save_settings(&mut self, _settings: package::Settings) {}
    fn image_name(&self) -> &str {
        "APP.EXE"
    }
    fn audio_available(&self) -> bool {
        false
    }
    fn audio_submit(&mut self, _samples: Vec<i16>, _asynchronous: bool) -> bool {
        false
    }
    fn audio_stop(&mut self) {}
    /// Read only bitmap resources from a locally supplied card library.
    fn card_library(&self) -> Option<Vec<u8>> {
        None
    }
    /// Open a sibling NE executable through the host's launch policy.
    fn launch(&mut self, _file: &str, _args: &str) -> u16 {
        2
    }
    /// DOS year, month/day, weekday, hour/minute and second/hundredths.
    fn clock(&self) -> [u16; 5] {
        [1980, 0x101, 2, 0, 0]
    }
    fn find_text(&mut self) {}
    fn key_state(&mut self, _vk: u16) -> u16 {
        0
    }
    fn take_paste(&mut self, _command: u16) -> Option<String> {
        None
    }
    fn clipboard(&mut self, _text: Option<&str>) {}
    /// Dynamic lookups may probe optional features. Keep the requested export
    /// separate from a missing module handle and from static import failures.
    fn lookup_miss(
        &mut self,
        at: (u16, u16),
        module: &[u8],
        handle: u16,
        symbol: Option<&[u8]>,
        ordinal: u16,
    ) {
        let _ = handle;
        self.trace(at, module, symbol.unwrap_or(b"MISSING_PROC"), ordinal);
    }
    fn trace(&mut self, _at: (u16, u16), _module: &[u8], _name: &[u8], _ordinal: u16) {}
    fn fault(&mut self, _regs: [u16; 8], _segments: [u16; 4], _flags: u16, _bytes: &[u8]) {}
    fn modal(&mut self, _window: &mut Template) -> Result<u16> {
        Err(Error::UnsupportedDialog)
    }
    fn input(&mut self, frame: Frame<'_>, deadline: Option<u64>) -> Result<Input> {
        if let Some(end) = deadline {
            let delay = end.saturating_sub(self.millis());
            if delay > 0 {
                self.wait_ms(delay)?;
            }
            return Ok(Input::default());
        }
        let mut input = Input::default();
        let cmd = if let Some(text) = frame.text {
            let (edited, cmd) = self.editor(frame.title, text, frame.commands, frame.accels)?;
            input.edit = Some((edited, 0, 0));
            cmd
        } else {
            self.paint(frame.title, frame.drawing)?;
            None
        };
        input.event = Some(cmd.map_or([16, 0, 0, 0], |id| [0x111, id, 0, 0]));
        Ok(input)
    }
    fn millis(&self) -> u64 {
        0
    }
    fn wait_ms(&mut self, _n: u64) -> Result<()> {
        Err(Error::UnsupportedWindow)
    }
    fn editor(
        &mut self,
        title: &str,
        text: &str,
        _commands: &[(u16, String)],
        _accels: &[u8],
    ) -> Result<(String, Option<u16>)> {
        self.edit(title, text).map(|s| (s, None))
    }
    fn paint(&mut self, _title: &str, _ops: &[Draw]) -> Result<()> {
        Err(Error::UnsupportedWindow)
    }
    fn choose(&mut self, _save: bool) -> bool {
        false
    }

    // Host owns the file handle. No guest path is ever a host path.
    fn open_document(&mut self, _name: &str, _create: bool) -> bool {
        false
    }
    fn seek_document(&mut self, _delta: i32, _origin: u16) -> Option<u32> {
        None
    }
    fn close_document(&mut self) -> bool {
        false
    }
    fn read_document(&mut self, _out: &mut [u8]) -> Option<usize> {
        None
    }
    fn write_document(&mut self, _data: &[u8]) -> Option<usize> {
        None
    }

    fn edit(&mut self, _title: &str, _text: &str) -> Result<String> {
        Err(Error::UnsupportedWindow)
    }

    fn question(&mut self, _title: &str, _text: &str) -> Result<u16> {
        Err(Error::UnsupportedDialog)
    }
    fn help(&mut self, _file: &str) -> bool {
        false
    }
    fn message(&mut self, title: &str, text: &str) -> Result<u16>;
}
// All reads (including FPU and string operands) see the same alias base.
struct SegmentView<'a> {
    bytes: &'a [u8],
    data: bool,
}
struct Cpu {
    drive: drive::Drive,
    messages: messages::Messages,
    menu: visual::Menu,
    graphics: visual::Graphics,
    heap: kernel::Heap,
    image: Image,
    user: user::State,
    last: (u16, u16),
    remaining: usize,
    flags: u16,
    es: u16,
    depth: u8,
    // AX CX DX BX SP BP SI DI
    upper: [u16; 8],
    reg: [u16; 8],
}
impl Image {
    // Allow larger programs to decode their resource streams, but keep a
    // finite instruction limit between host events even for large images.
    fn step_budget(&self) -> usize {
        if self.segments.len() > 55 {
            60_000_000
        } else {
            300_000
        }
    }
    pub fn run(self, host: &mut impl Host) -> Result<u16> {
        self.run_diagnostic(host).map_err(|f| f.2)
    }
    pub fn run_diagnostic(
        self,
        host: &mut impl Host,
    ) -> core::result::Result<u16, (u16, u16, Error)> {
        let start = (self.cs, self.ip);
        let mut reg = [0; 8];
        reg[4] = self.sp;
        let remaining = self.step_budget();
        let mut c = Cpu {
            drive: Default::default(),
            messages: Default::default(),
            menu: Default::default(),
            graphics: Default::default(),
            heap: kernel::Heap::default(),
            upper: [0; 8],
            image: self,
            reg,
            user: user::State::default(),
            last: start,
            remaining,
            flags: 0,
            es: 0,
            depth: 0,
        };
        let persistent = if let Some((dir, settings)) = host.settings() {
            let entries = host.package_files();
            c.drive.mount(dir, settings.ini, entries);
            c.user.tools.keys = settings.registry;
            true
        } else {
            false
        };
        // Staged apps import registration each time but keep their private
        // documents across clean exits. Never mount the shared directory.
        let registered = if !persistent && let Some(data) = host.registration() {
            c.user.tools.import_classes(&data);
            c.drive.registered = true;
            true
        } else {
            false
        };
        if (persistent || registered)
            && let Some(bytes) = host.load_drive().map_err(|e| (0, 0, e))?
        {
            c.drive.restore(&bytes).ok_or((0, 0, Error::Format))?;
        }
        // A far return to 0:0 exits the initial invocation.
        let result = c
            .initialize_libraries(host)
            .and_then(|_| c.push(0))
            .and_then(|_| c.push(0))
            .and_then(|_| c.execute(host))
            .or_else(|e| match e {
                Error::Exit(code) => Ok(code),
                other => Err(other),
            })
            .map_err(|e| {
                let bytes = c
                    .seg(c.last.0)
                    .ok()
                    .and_then(|s| s.bytes.get(c.last.1 as usize..))
                    .unwrap_or_default();
                host.fault(
                    c.reg,
                    [c.last.0, c.image.ds, c.image.ss, c.es],
                    c.flags,
                    &bytes[..bytes.len().min(8)],
                );
                (c.last.0, c.last.1, e)
            });
        if (persistent || registered) && result == Ok(0) {
            host.save_drive(c.drive.snapshot()).map_err(|e| (0, 0, e))?;
        }
        if persistent && result == Ok(0) {
            let mut ini = c.drive.files;
            ini.retain(|k, v| {
                k.ends_with(".INI") && k.split('\\').all(package::leaf) && v.len() <= 65535
            });
            host.save_settings(package::Settings {
                ini,
                registry: c.user.tools.keys,
            });
        }
        result
    }
}
impl Cpu {
    fn initialize_libraries(&mut self, host: &mut impl Host) -> Result<()> {
        fn visit(
            cpu: &mut Cpu,
            host: &mut impl Host,
            i: usize,
            seen: &mut [bool; 16],
        ) -> Result<()> {
            if core::mem::replace(&mut seen[i], true) {
                return Ok(());
            }
            for j in 0..cpu.image.libraries[i].dependencies.len() {
                visit(cpu, host, cpu.image.libraries[i].dependencies[j], seen)?;
            }
            let lib = &cpu.image.libraries[i];
            if let Some(entry) = lib.init {
                let saved = (cpu.image.ds, cpu.reg);
                cpu.image.ds = lib.data;
                cpu.reg[1] = lib.heap;
                cpu.reg[7] = if lib.data == 0 {
                    128 + i as u16
                } else {
                    lib.data
                };
                let status = cpu.invoke_words(entry, &[], host)?;
                (cpu.image.ds, cpu.reg) = saved;
                if status == 0 {
                    return Err(Error::LibraryInit);
                }
            }
            Ok(())
        }
        let mut seen = [false; 16];
        for i in 0..self.image.libraries.len() {
            visit(self, host, i, &mut seen)?;
        }
        Ok(())
    }
    fn execute(&mut self, host: &mut impl Host) -> Result<u16> {
        while self.remaining > 0 {
            self.last = (self.image.cs, self.image.ip);
            self.remaining -= 1;
            match self.byte()? {
                0xcd => {
                    let int = self.byte()?;
                    match (int, self.reg[0]) {
                        (0x21, _) => self.dos(host)?,
                        // DOS absolute read leaves a flags word on the stack. No raw disk access.
                        (0x25, _) => {
                            self.push(self.flags)?;
                            self.flags |= 1;
                            self.reg[0] = 0x0201;
                        }
                        // MSCDEX installation check. The virtual C: drive has no CD-ROM.
                        (0x2f, 0x1684) => {
                            self.es = 0;
                            self.reg[7] = 0;
                        } // No VxD entry point.
                        (0x2f, 0x1500) => {
                            self.reg[3] = 0;
                            self.reg[1] = 0;
                        }
                        _ => return Err(Error::Opcode(0xcd)),
                    }
                }
                0x90 | 0x9b => (),
                0x1e => self.push(self.image.ds)?,
                0x68 => {
                    let x = self.imm()?;
                    self.push(x)?;
                }
                0x6a => {
                    let x = self.byte()? as i8 as u16;
                    self.push(x)?;
                }
                op @ 0xb8..=0xbf => self.reg[(op - 0xb8) as usize] = self.imm()?,
                op @ 0x50..=0x57 => self.push(self.reg[(op - 0x50) as usize])?,
                op @ 0x58..=0x5f => self.reg[(op - 0x58) as usize] = self.pop()?,
                0xea => {
                    let off = self.imm()?;
                    let sel = self.imm()?;
                    self.far_jump(sel, off, host)?;
                }
                0x9a => {
                    let off = self.imm()?;
                    let sel = self.imm()?;
                    self.far(sel, off, host)?;
                }
                0xe8 => {
                    let rel = self.imm()?;
                    self.push(self.image.ip)?;
                    self.image.ip = self.image.ip.wrapping_add(rel);
                }
                0xe9 => {
                    let rel = self.imm()?;
                    self.image.ip = self.image.ip.wrapping_add(rel);
                }
                0xc9 => {
                    self.reg[4] = self.reg[5];
                    self.reg[5] = self.pop()?;
                }
                op @ (0xc3 | 0xc2) => {
                    let n = if op == 0xc2 { self.imm()? } else { 0 };
                    self.image.ip = self.pop()?;
                    self.reg[4] = self.reg[4].wrapping_add(n);
                }
                op @ (0xcb | 0xca) => {
                    let n = if op == 0xca { self.imm()? } else { 0 };
                    let ip = self.pop()?;
                    let cs = self.pop()?;
                    self.reg[4] = self.reg[4].wrapping_add(n);
                    if (cs, ip) == (0, 0) {
                        return Ok(self.reg[0]);
                    }
                    self.image.cs = cs;
                    self.image.ip = ip;
                }
                op => self.instruction(op, host)?,
            }
        }
        Err(Error::Budget)
    }
    fn seg(&self, sel: u16) -> Result<SegmentView<'_>> {
        // Read-only compatibility pages for BIOS equipment and ROM probes.
        if matches!(sel, 0xf007 | 0xf00f) {
            return Ok(SegmentView {
                data: true,
                bytes: &[0; 65536],
            });
        }
        let (sel, base) = self.address(sel);
        if sel & 7 != 7 {
            return Err(Error::Selector);
        }
        let s = &self.image.segments[index(sel >> 3, self.image.segments.len())?];
        Ok(SegmentView {
            data: s.data,
            bytes: s.bytes.get(base..).ok_or(Error::Address)?,
        })
    }
    fn byte(&mut self) -> Result<u8> {
        let s = self.seg(self.image.cs)?;
        if s.data {
            return Err(Error::Address);
        }
        let x = *s.bytes.get(self.image.ip as usize).ok_or(Error::Address)?;
        self.image.ip = self.image.ip.wrapping_add(1);
        Ok(x)
    }
    fn imm(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }
    fn push(&mut self, x: u16) -> Result<()> {
        self.reg[4] = self.reg[4].wrapping_sub(2);
        let p = self.reg[4] as usize;
        self.image.segments[(self.image.ss >> 3) as usize - 1]
            .bytes
            .get_mut(p..p + 2)
            .ok_or(Error::Stack)?
            .copy_from_slice(&x.to_le_bytes());
        Ok(())
    }
    fn pop(&mut self) -> Result<u16> {
        let x = word(&self.seg(self.image.ss)?.bytes, self.reg[4] as usize)
            .map_err(|_| Error::Stack)?;
        self.reg[4] = self.reg[4].wrapping_add(2);
        Ok(x)
    }
    fn ptr(&mut self) -> Result<(u16, u16)> {
        let off = self.pop()?;
        Ok((self.pop()?, off))
    }
    fn string_bytes(&self, (sel, off): (u16, u16)) -> Result<&[u8]> {
        let b = self
            .seg(sel)?
            .bytes
            .get(off as usize..)
            .ok_or(Error::Address)?;
        let n = b
            .iter()
            .take(32767)
            .position(|x| *x == 0)
            .ok_or(Error::Address)?;
        Ok(&b[..n])
    }
    fn string(&self, p: (u16, u16)) -> Result<&str> {
        core::str::from_utf8(self.string_bytes(p)?).map_err(|_| Error::Format)
    }
    fn resource_read(&mut self, p: (u16, u16), n: usize) -> Result<u16> {
        let Some((i, pos)) = self.user.resource else {
            return Ok(65535);
        };
        let bytes = &self.image.strings[i].2;
        let data = bytes[pos..bytes.len().min(pos + n)].to_vec();
        self.buffer(p, data.len())?.copy_from_slice(&data);
        self.user.resource = Some((i, pos + data.len()));
        Ok(data.len() as u16)
    }
    fn dos(&mut self, host: &mut impl Host) -> Result<()> {
        let ax = self.reg[0];
        self.flags &= !1;
        match ax >> 8 {
            0x2a | 0x2c => {
                let [year, date, day, time, seconds] = host.clock();
                if ax >> 8 == 0x2a {
                    self.reg[1] = year;
                    self.reg[2] = date;
                    self.reg[0] = ax & 0xff00 | day;
                } else {
                    self.reg[1] = time;
                    self.reg[2] = seconds;
                }
            }
            0x3f if self.reg[3] == 6 && self.user.resource.is_some() => {
                self.reg[0] =
                    self.resource_read((self.image.ds, self.reg[2]), self.reg[1] as usize)?;
            }
            0x3e if self.reg[3] == 6 && self.user.resource.is_some() => {
                self.user.resource = None;
                self.reg[0] = 0;
            }
            0x3e => {
                if self.drive.select(self.reg[3]) && self.drive.close(host) {
                    self.reg[0] = 0
                } else {
                    self.flags |= 1;
                    self.reg[0] = 6
                }
            }
            0x3f => {
                let p = (self.image.ds, self.reg[2]);
                let n = self.reg[1] as usize;
                if !self.drive.select(self.reg[3]) {
                    self.flags |= 1;
                    self.reg[0] = 6
                } else if let Some(bytes) = self.drive.read(n, host) {
                    self.buffer(p, bytes.len())?.copy_from_slice(&bytes);
                    self.reg[0] = bytes.len() as u16;
                } else {
                    self.flags |= 1;
                    self.reg[0] = 5
                }
            }
            0x40 => {
                let n = self.reg[1] as usize;
                let off = self.reg[2] as usize;
                if !self.drive.select(self.reg[3]) {
                    self.flags |= 1;
                    self.reg[0] = 6;
                } else {
                    let bytes = self
                        .seg(self.image.ds)?
                        .bytes
                        .get(off..off + n)
                        .ok_or(Error::Address)?
                        .to_vec();
                    if let Some(count) = self.drive.write(&bytes, host) {
                        self.reg[0] = count as u16
                    } else {
                        self.flags |= 1;
                        self.reg[0] = 5
                    }
                }
            }
            0x59 => {
                self.reg[0] = self.drive.last_error;
                self.reg[3] = 0;
                self.reg[1] = 0;
            }
            0x4e | 0x4f => self.find_dos(ax >> 8 == 0x4e)?,
            0x1a => self.drive.dta = Some((self.image.ds, self.reg[2])),
            0x11 | 0x12 => self.reg[0] = (ax & 0xff00) | 255, // FCB searches: no matching directory entries.
            0x45 => match self.drive.duplicate(self.reg[3]) {
                Some(h) => self.reg[0] = h,
                None => {
                    self.flags |= 1;
                    self.reg[0] = if self.drive.select(self.reg[3]) { 4 } else { 6 }
                }
            },
            0x44 if ax == 0x4400 => {
                if self.drive.select(self.reg[3]) {
                    self.reg[2] = 2;
                    self.reg[0] = 2;
                } else {
                    self.flags |= 1;
                    self.reg[0] = 6;
                }
            }
            0x44 if ax == 0x440d => {
                self.flags |= 1;
                self.reg[0] = 1;
            } // No real block device.
            0x1b | 0x1c => {
                if ax >> 8 == 0x1c && !matches!(self.reg[2] as u8, 0 | 3) {
                    self.reg[0] = 0xff;
                } else {
                    // DS:BX addresses a stable fixed-disk media descriptor.
                    let sel = *self.drive.media_descriptor.get_or_insert_with(|| {
                        let s = selector(self.image.segments.len());
                        self.image.segments.push(Segment {
                            data: true,
                            bytes: vec![0xf8],
                        });
                        s
                    });
                    self.image.ds = sel;
                    self.reg[3] = 0;
                    self.reg[0] = 1;
                    self.reg[1] = 512;
                    self.reg[2] = if self.drive.registered || self.drive.install_dir.is_some() {
                        16384
                    } else {
                        2048
                    };
                }
            }
            0x36 => {
                if matches!(self.reg[2] as u8, 0 | 3) {
                    let used: usize = self
                        .drive
                        .files
                        .values()
                        .map(|v| v.len().div_ceil(512))
                        .sum();
                    self.reg[0] = 1;
                    self.reg[1] = 512;
                    self.reg[2] = if self.drive.registered || self.drive.install_dir.is_some() {
                        16384
                    } else {
                        2048
                    };
                    self.reg[3] = self.reg[2].saturating_sub(used.min(65535) as u16);
                } else {
                    self.reg[0] = 65535
                }
            }
            0x4c => return Err(Error::Exit(ax & 255)),
            0x35 => {
                (self.es, self.reg[3]) = self
                    .drive
                    .vectors
                    .get(&(ax as u8))
                    .copied()
                    .unwrap_or_default();
            }
            0x25 => {
                self.drive
                    .vectors
                    .insert(ax as u8, (self.image.ds, self.reg[2]));
            }
            0x30 => {
                self.reg[0] = 6;
                self.reg[3] = 0;
                self.reg[1] = 0;
            }
            0x3c | 0x3d | 0x5b => {
                let path = String::from(self.string((self.image.ds, self.reg[2]))?);
                let create = ax >> 8 != 0x3d;
                if ax >> 8 == 0x5b
                    && self.drive.path(&path).is_some_and(|p| {
                        self.drive.files.contains_key(&p) || self.drive.package.contains_key(&p)
                    })
                {
                    self.flags |= 1;
                    self.reg[0] = 80;
                    self.drive.last_error = 80;
                    return Ok(());
                }
                if self.drive.open(&path, create, host) {
                    self.reg[0] = self.drive.handle
                } else {
                    self.flags |= 1;
                    self.reg[0] = if create { 5 } else { 2 }
                }
            }
            0x42 => {
                let delta = ((self.reg[1] as u32) << 16 | self.reg[2] as u32) as i32;
                if self.drive.select(self.reg[3])
                    && let Some(pos) = self.drive.seek(delta, ax & 255, host)
                {
                    self.reg[0] = pos as u16;
                    self.reg[2] = (pos >> 16) as u16;
                } else {
                    self.reg[0] = 6;
                    self.flags |= 1
                }
            }
            0x39 | 0x3a => {
                let path = String::from(self.string((self.image.ds, self.reg[2]))?);
                if !self.drive.change(
                    &path,
                    if ax >> 8 == 0x39 {
                        Api::CreateDirectory
                    } else {
                        Api::RemoveDirectory
                    },
                ) {
                    self.flags |= 1;
                    self.reg[0] = 5
                }
            }
            0x3b => {
                let s = String::from(self.string((self.image.ds, self.reg[2]))?);
                if !self.drive.change(&s, Api::SetCurrentDirectory) {
                    self.reg[0] = 3;
                    self.flags |= 1;
                }
            }
            0x56 => {
                let src = self.drive.path(self.string((self.image.ds, self.reg[2]))?);
                let dst = self.drive.path(self.string((self.es, self.reg[7]))?);
                if !src.zip(dst).is_some_and(|(a, b)| self.drive.rename(&a, b)) {
                    self.flags |= 1;
                    self.reg[0] = 5
                }
            }
            0x57 if self.drive.select(self.reg[3]) && ax as u8 <= 1 => {
                if ax as u8 == 0 {
                    self.reg[1] = 0;
                    self.reg[2] = 33
                }
            }
            0x43 if ax as u8 == 1 => {
                let path = self.string((self.image.ds, self.reg[2]))?;
                if !self.drive.path(path).is_some_and(|p| {
                    self.drive.files.contains_key(&p) || self.drive.package.contains_key(&p)
                }) {
                    self.flags |= 1;
                    self.reg[0] = 2
                }
            }
            0x41 => {
                let path = self.string((self.image.ds, self.reg[2]))?;
                match self.drive.path(path) {
                    Some(key) if self.drive.directory(&key) || self.drive.is_open(&key) => {
                        self.flags |= 1;
                        self.reg[0] = 5;
                    }
                    Some(key) if self.drive.delete(&key) => self.reg[0] = 0,
                    _ => {
                        self.flags |= 1;
                        self.reg[0] = 2;
                    }
                }
            }
            0x43 if ax as u8 == 0 => {
                let path = self.string((self.image.ds, self.reg[2]))?;
                match self.drive.path(path) {
                    Some(p) if self.drive.directory(&p) => self.reg[1] = 16,
                    Some(p) if self.drive.package.contains_key(&p) => self.reg[1] = 32,
                    Some(p) if self.drive.files.contains_key(&p) => self.reg[1] = 0,
                    _ => {
                        self.reg[0] = 2;
                        self.flags |= 1
                    }
                }
            }
            0x0e => self.reg[0] = ax & 0xff00 | 3,
            0x47 => {
                let cwd = self.drive.cwd.clone();
                if !matches!(self.reg[2] as u8, 0 | 3) || cwd.len() >= 64 {
                    self.flags |= 1;
                    self.reg[0] = 15;
                } else {
                    let buf = self.buffer((self.image.ds, self.reg[6]), cwd.len() + 1)?;
                    buf[..cwd.len()].copy_from_slice(cwd.as_bytes());
                    buf[cwd.len()] = 0;
                    self.reg[0] = 0x100;
                }
            }
            0x19 => self.reg[0] = ax & 0xff00 | 2,
            0x2f => {
                (self.es, self.reg[3]) = self.drive.dta.unwrap_or((self.image.instance, 0x80));
            }
            // The private drive already enforces exclusive opens. No other
            // handle can contend for a byte range of this file.
            0x5c if ax as u8 <= 1 => {
                if !self.drive.select(self.reg[3]) {
                    self.flags |= 1;
                    self.reg[0] = 6;
                }
            }
            // No network redirector extensions on the private DOS drive.
            0xdc if ax == 0xdc00 => {
                self.flags |= 1;
                self.reg[0] = 1;
            }
            _ => return Err(Error::Dos(ax)),
        }
        if self.flags & 1 != 0 {
            self.drive.last_error = self.reg[0]
        }
        Ok(())
    }
    pub(super) fn api(&mut self, id: u16, host: &mut impl Host) -> Result<()> {
        if id == EDIT_PROC {
            let lp = self.ptr()?;
            let wp = self.pop()?;
            let msg = self.pop()?;
            let hwnd = self.pop()?;
            self.reg[0] = self.invoke((GATE, id), hwnd, msg, wp, lp, host)?;
            return Ok(());
        }
        // Terminal hook for the task's message filter chain. Its three
        // arguments are a code, a word and a far pointer.
        if id == DEFAULT_HOOK {
            self.ptr()?;
            self.pop()?;
            self.pop()?;
            self.reg[0] = 0;
            self.reg[2] = 0;
            return Ok(());
        }
        let Some(&(module, ordinal, name, api)) = API.get(id as usize) else {
            let m = self
                .image
                .missing
                .get(id as usize - API.len())
                .ok_or(Error::Address)?;
            let module = &self.image.modules[m.module];
            host.trace(self.last, module, &m.name, m.ordinal);
            return Err(Error::MissingCall {
                module: module.clone(),
                ordinal: m.ordinal,
                name: m.name.clone(),
            });
        };
        host.trace(self.last, module, name, ordinal);
        self.reg[0] = match api {
            Api::WinExec => {
                self.pop()?;
                let p = self.ptr()?;
                let line = self.string(p)?.trim();
                let parts = if let Some(s) = line.strip_prefix('"') {
                    s.split_once('"')
                } else {
                    Some(line.split_once(char::is_whitespace).unwrap_or((line, "")))
                };
                match parts {
                    Some((file, args)) if !file.is_empty() => host.launch(file, args.trim_start()),
                    _ => 2,
                }
            }
            op @ (Api::GetModuleHandle | Api::LoadLibrary) => self.lookup_module(op, host)?,
            Api::GetProcAddress => self.lookup_proc(host)?,
            Api::OpenLegacy => self.legacy_open(host)?,
            Api::GetProfileString
            | Api::GetPrivateProfileString
            | Api::GetProfileInt
            | Api::GetPrivateProfileInt
            | Api::WriteProfileString
            | Api::WritePrivateProfileString => self.profile(api, host)?,
            Api::GetWindowsDirectory
            | Api::GetSystemDirectory
            | Api::GetCurrentDirectory
            | Api::SetCurrentDirectory
            | Api::GetDriveType
            | Api::CreateDirectory
            | Api::RemoveDirectory => self.directory_call(api)?,
            Api::DOS3Call => {
                self.dos(host)?;
                self.reg[0]
            }
            Api::LockSegment | Api::UnlockSegment => {
                let sel = self.pop()?;
                if sel == 65535 {
                    self.image.ds
                } else {
                    self.seg(sel)?;
                    sel
                }
            }
            Api::IsDBCSLeadByte => {
                self.pop()?;
                0
            }
            Api::OutputDebugString => {
                let p = self.ptr()?;
                self.string(p)?;
                self.debug_notice(p, host)?;
                0
            }
            Api::CompareString16 => self.kernel_call(Api::Lstrcmp)?,
            op @ (Api::OpenFile | Api::CreateFile) => {
                let flags = self.pop()?;
                let p = self.ptr()?;
                let path = String::from(self.string(p)?);
                if flags & 3 != 3 && self.drive.open(&path, matches!(op, Api::CreateFile), host) {
                    self.drive.handle
                } else {
                    0xffff
                }
            }
            Api::SeekFile => {
                let origin = self.pop()?;
                let (hi, lo) = self.ptr()?;
                let id = self.pop()?;
                let value = if id == 6 {
                    self.user.resource.as_mut().and_then(|(i, pos)| {
                        let len = self.image.strings[*i].2.len();
                        let base = match origin {
                            0 => 0,
                            1 => *pos,
                            2 => len,
                            _ => return None,
                        };
                        let next =
                            base.checked_add_signed((((hi as i32) << 16) | lo as i32) as isize)?;
                        if next > len {
                            return None;
                        }
                        *pos = next;
                        Some(next as u32)
                    })
                } else if self.drive.select(id) {
                    self.drive
                        .seek(((hi as i32) << 16) | lo as i32, origin, host)
                } else {
                    None
                }
                .unwrap_or(u32::MAX);
                self.reg[2] = (value >> 16) as u16;
                value as u16
            }
            Api::CloseFile => {
                let id = self.pop()?;
                if id == 6 && self.user.resource.take().is_some()
                    || self.drive.select(id) && self.drive.close(host)
                {
                    0
                } else {
                    0xffff
                }
            }
            op @ (Api::ReadFile | Api::WriteFile) => {
                let n = self.pop()? as usize;
                let p = self.ptr()?;
                let id = self.pop()?;
                if id == 6 && matches!(op, Api::ReadFile) {
                    self.resource_read(p, n)?
                } else if !self.drive.select(id) {
                    0xffff
                } else if matches!(op, Api::ReadFile) {
                    self.buffer(p, n)?;
                    if let Some(out) = self.drive.read(n, host) {
                        self.buffer(p, out.len())?.copy_from_slice(&out);
                        out.len() as u16
                    } else {
                        65535
                    }
                } else {
                    let start = p.1 as usize;
                    let bytes = self
                        .seg(p.0)?
                        .bytes
                        .get(start..start + n)
                        .ok_or(Error::Address)?
                        .to_vec();
                    self.drive.write(&bytes, host).unwrap_or(65535) as u16
                }
            }
            Api::Version => {
                self.reg[2] = 0x0500;
                GUEST_VERSION
            }
            Api::Length => {
                let p = self.ptr()?;
                self.string_bytes(p)?.len() as u16
            }
            Api::Message => {
                let style = self.pop()? & 15;
                let caption = self.ptr()?;
                let text = self.ptr()?;
                let owner = self.pop()?;
                if (owner > 1
                    && self.user.modeless_mut(owner).is_none()
                    && self
                        .user
                        .children
                        .get(owner.wrapping_sub(0x400) as usize)
                        .is_none()
                    && !(owner == 3 && self.user.dialog.is_some())
                    && !(owner == 0x300 && self.user.mdi))
                    || !matches!(style, 0 | 1 | 3 | 4)
                {
                    return Err(Error::UnsupportedDialog);
                }
                let title = if caption == (0, 0) {
                    "W16Run"
                } else {
                    self.string(caption)?
                };
                if style == 1 {
                    let msg = self.string(text)?;
                    let msg = if msg == "This will end your Windows session." {
                        "Close this program? YarixOS will keep running."
                    } else {
                        msg
                    };
                    if host.question(title, msg)? == 6 {
                        1
                    } else {
                        2
                    }
                } else if style == 4 {
                    if host.question(title, self.string(text)?)? == 6 {
                        6
                    } else {
                        7
                    }
                } else if style == 3 {
                    host.question(title, self.string(text)?)?
                } else {
                    host.message(title, self.string(text)?)?
                }
            }
            api @ (Api::GetInstanceData
            | Api::LocalHandle
            | Api::Throw
            | Api::SetSwapAreaSize
            | Api::LocalShrink
            | Api::DirectResAlloc
            | Api::AllocSelector
            | Api::FreeSelector
            | Api::LongPtrAdd
            | Api::GlobalDOSAlloc
            | Api::GlobalDOSFree
            | Api::LocalCompact
            | Api::LocalReAlloc
            | Api::GlobalReAlloc
            | Api::LocalFlags
            | Api::GlobalHandle
            | Api::GlobalFlags
            | Api::GetModuleUsage
            | Api::Lstrcmp
            | Api::Lstrcmpi
            | Api::GetCurrentTask
            | Api::IsTask
            | Api::MakeProcInstance
            | Api::FreeProcInstance
            | Api::Lstrcpy
            | Api::Lstrcat
            | Api::Lstrcpyn
            | Api::LocalInit
            | Api::LocalAlloc
            | Api::LocalFree
            | Api::LocalLock
            | Api::LocalUnlock
            | Api::LocalSize
            | Api::GlobalAlloc
            | Api::GlobalFree
            | Api::GlobalLock
            | Api::GlobalUnlock
            | Api::GlobalSize
            | Api::FreeLibrary
            | Api::InitTask
            | Api::GetWinFlags
            | Api::WaitEvent) => self.kernel_call(api)?,
            api => self.user_call(api, host)?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests;

const EDIT_PROC: u16 = u16::MAX - 1;
const DEFAULT_HOOK: u16 = u16::MAX;
