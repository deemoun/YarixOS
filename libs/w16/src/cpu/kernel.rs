//! The local arena occupies the NE-declared heap, below the initial stack.
//! Global blocks have distinct selectors and are never host addresses.
use super::*;
#[derive(Default)]
pub(super) struct Heap {
    aliases: Vec<(u16, u16, usize)>,
    dos: Vec<(u16, u16, u16)>,
    swap_hint: u16,
    blocks: Vec<Block>,
    local_arenas: Vec<(u16, core::ops::Range<usize>, Vec<Block>)>,
    pub(super) globals: Vec<Block>,
    refs: [u16; MODULES.len()],
    pub(super) cmdline: u16,
    pub(super) delta: Option<u16>,
}
pub(super) struct Block {
    pub(super) addr: u16,
    handle: u16,
    size: usize,
    locks: u16,
    movable: bool,
}
impl Block {
    fn new(addr: u16, size: usize, flags: u16) -> Self {
        Self {
            addr,
            handle: addr,
            size,
            locks: 0,
            movable: flags & 2 != 0,
        }
    }
    fn lock(&mut self) -> u16 {
        if self.movable {
            self.locks = self.locks.saturating_add(1)
        }
        self.addr
    }
    fn unlock(&mut self) -> u16 {
        self.locks = self.locks.saturating_sub(1);
        (self.locks != 0) as u16
    }
}
const MODULES: &[&[u8]] = &[
    b"KERNEL",
    b"USER",
    b"GDI",
    b"COMMDLG",
    b"CARDS",
    b"SHELL",
    b"DDEML",
    b"OLECLI",
    b"OLESVR",
    b"MMSYSTEM",
    b"NDDEAPI",
    b"SOUND",
    b"KEYBOARD",
    b"COMMCTRL",
    b"TOOLHELP",
    b"VER",
];
impl Cpu {
    pub(super) fn address(&self, sel: u16) -> (u16, usize) {
        if (0xe007..0xe407).contains(&sel) {
            if let Some(&(_, target, base)) = self.heap.aliases.iter().find(|v| v.0 == sel) {
                return (target, base);
            }
        }
        (sel, 0)
    }

    pub(super) fn local_addr(&self, h: u16) -> Result<u16> {
        self.heap
            .blocks
            .iter()
            .find(|b| h != 0 && b.handle == h)
            .map(|b| b.addr)
            .ok_or(Error::Address)
    }
    fn alloc_local(&mut self, n: usize, flags: u16) -> Result<u16> {
        if self.heap.blocks.len() >= 1024 {
            return Ok(0);
        }
        let mut addr = self.image.local.start.max(2).next_multiple_of(2);
        let mut slot = 0;
        for b in &self.heap.blocks {
            if addr + n <= b.addr as usize {
                break;
            }
            addr = b.addr as usize + b.size;
            slot += 1;
        }
        if !self.grow_local(addr + n) {
            return Ok(0);
        }
        self.buffer((self.image.instance, addr as u16), n)?.fill(0);
        self.heap
            .blocks
            .insert(slot, Block::new(addr as u16, n, flags));
        Ok(addr as u16)
    }
    fn grow_local(&mut self, end: usize) -> bool {
        if end <= self.image.local.end {
            return true;
        }
        if self
            .heap
            .globals
            .iter()
            .any(|b| b.handle == self.image.instance)
        {
            return false;
        }
        let ds = (self.image.instance >> 3) as usize - 1;
        if end > 65536
            || self.image.local.end != self.image.segments[ds].bytes.len()
            || self
                .image
                .segments
                .iter()
                .map(|s| s.bytes.len())
                .sum::<usize>()
                + end
                - self.image.local.end
                > 8 * 1024 * 1024
        {
            return false;
        }
        self.image.segments[ds].bytes.resize(end, 0);
        self.image.local.end = end;
        true
    }
    pub(super) fn lookup_proc(&mut self, host: &mut impl Host) -> Result<u16> {
        let p = self.ptr()?;
        let h = self.pop()?;
        self.reg[2] = 0;
        let sym = if p.0 == 0 {
            None
        } else {
            Some(self.string(p)?.as_bytes())
        };
        let ordinal = if sym.is_none() { p.1 } else { 0 };
        if let Some(lib) = self.image.libraries.get(h.wrapping_sub(128) as usize) {
            let ordinal = sym.and_then(|s| lib.ordinal(s)).unwrap_or(ordinal);
            if let Some((seg, off)) = lib.find(p.1, sym) {
                host.trace(self.last, &lib.name, b"EXPORT", ordinal);
                self.reg[2] = seg;
                return Ok(off);
            }
            host.lookup_miss(self.last, &lib.name, h, sym, ordinal);
        } else if let Some(module) = MODULES.get(h.wrapping_sub(64) as usize) {
            if let Some(id) = resolve(module, p.1, sym) {
                host.trace(self.last, module, b"RESOLVED", API[id].1);
                self.reg[2] = GATE;
                return Ok(id as u16);
            }
            host.lookup_miss(self.last, module, h, sym, ordinal);
        } else {
            host.lookup_miss(self.last, b"", h, sym, ordinal)
        }
        Ok(0)
    }
    pub(super) fn lookup_module(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        let p = self.ptr()?;
        if p == (0, 0) {
            return Ok(self.image.instance);
        }
        let name = self.string(p)?.rsplit(['\\', '/']).next().unwrap_or("");
        let name = name.split_once('.').map_or(name, |(n, _)| n);
        if let Some(i) = self
            .image
            .libraries
            .iter()
            .position(|l| l.name.eq_ignore_ascii_case(name.as_bytes()))
        {
            return Ok(128 + i as u16);
        }
        let Some(i) = MODULES
            .iter()
            .position(|m| m.eq_ignore_ascii_case(name.as_bytes()))
        else {
            host.lookup_miss(self.last, name.as_bytes(), 0, None, 0);
            return Ok(0);
        };
        if matches!(op, Api::LoadLibrary) {
            self.heap.refs[i] = self.heap.refs[i].saturating_add(1)
        }
        Ok(64 + i as u16)
    }
    pub(super) fn kernel_call(&mut self, op: Api) -> Result<u16> {
        use Api::*;
        // Each auto-data selector owns a distinct local arena. Global blocks
        // and module handles stay shared across the task.
        if matches!(
            op,
            LocalAlloc
                | LocalHandle
                | LocalShrink
                | LocalInit
                | LocalSize
                | LocalFree
                | LocalFlags
                | LocalCompact
                | LocalLock
                | LocalUnlock
                | LocalReAlloc
        ) && self.image.ds != 0
            && self.image.ds != self.image.instance
            && (self.heap.local_arenas.iter().any(|a| a.0 == self.image.ds)
                || self.image.libraries.iter().any(|l| l.data == self.image.ds))
        {
            let ds = self.image.ds;
            let end = self.seg(ds)?.bytes.len();
            let mut arena = if let Some(i) = self.heap.local_arenas.iter().position(|v| v.0 == ds) {
                self.heap.local_arenas.swap_remove(i)
            } else {
                let lib = self
                    .image
                    .libraries
                    .iter()
                    .find(|l| l.data == ds)
                    .ok_or(Error::Selector)?;
                (ds, end - lib.heap as usize..end, Vec::new())
            };
            let instance = core::mem::replace(&mut self.image.instance, ds);
            core::mem::swap(&mut arena.1, &mut self.image.local);
            core::mem::swap(&mut arena.2, &mut self.heap.blocks);
            let result = self.kernel_call(op);
            core::mem::swap(&mut arena.1, &mut self.image.local);
            core::mem::swap(&mut arena.2, &mut self.heap.blocks);
            self.heap.local_arenas.push(arena);
            self.image.instance = instance;
            return result;
        }
        match op {
            LocalHandle => {
                let p = self.pop()?;
                Ok(self
                    .heap
                    .blocks
                    .iter()
                    .rev()
                    .find(|b| b.addr == p)
                    .map_or(0, |b| b.handle))
            }
            LocalShrink => {
                let minimum = self.pop()? as usize;
                let ds = self.pop()?;
                if ds != 0 && ds != self.image.instance {
                    return Ok(0);
                }
                let start = self.image.local.start;
                let end = self
                    .heap
                    .blocks
                    .iter()
                    .map(|b| b.addr as usize + b.size)
                    .max()
                    .unwrap_or(start)
                    .max(start + minimum)
                    .min(self.image.local.end);
                let bytes = &mut self.image.segments[(self.image.instance >> 3) as usize - 1].bytes;
                if self.image.local.end == bytes.len()
                    && self.image.instance == self.image.ds
                    && !self.heap.globals.iter().any(|g| g.handle == self.image.ds)
                    && !self.image.libraries.iter().any(|l| l.data == self.image.ds)
                {
                    bytes.truncate(end);
                    self.image.local.end = end;
                }
                Ok(self.image.local.end.saturating_sub(start).min(65535) as u16)
            }
            SetSwapAreaSize => {
                self.reg[2] = 0;
                let n = self.pop()?;
                Ok(core::mem::replace(&mut self.heap.swap_hint, n))
            }
            GetInstanceData => {
                let n = self.pop()? as usize;
                let off = self.pop()?;
                let src = self.pop()?;
                let Some(data) = self.seg(src).ok().and_then(|s| s.bytes.get(off as usize..))
                else {
                    return Ok(0);
                };
                let n = n.min(data.len()).min(
                    self.seg(self.image.ds)?
                        .bytes
                        .len()
                        .saturating_sub(off as usize),
                );
                let copy = data[..n].to_vec();
                if n > 0 {
                    self.buffer((self.image.ds, off), n)?.copy_from_slice(&copy);
                }
                Ok(n as u16)
            }
            Throw => {
                let value = self.pop()?;
                let p = self.ptr()?;
                let mut ctx = [0; 9];
                for (i, v) in ctx.iter_mut().enumerate() {
                    *v = self.read_at(p, 2 * i)?;
                }
                let [sp, bp, si, di, ds, ss, ip, cs, bx] = ctx;
                if ss != self.image.ss
                    || sp as usize > self.seg(ss)?.bytes.len()
                    || self.seg(cs)?.data
                    || ip as usize >= self.seg(cs)?.bytes.len()
                {
                    return Err(Error::Stack);
                }
                self.reg[3..].copy_from_slice(&[bx, sp, bp, si, di]);
                self.image.ds = ds;
                self.image.cs = cs;
                self.image.ip = ip;
                Ok(value)
            }
            DirectResAlloc => {
                let size = self.pop()?;
                let kind = self.pop()?;
                self.pop()?;
                // Direct resource memory is movable for nonzero resource types.
                self.push(if kind == 0 { 0 } else { 2 })?;
                self.push(0)?;
                self.push(size)?;
                self.kernel_call(GlobalAlloc)
            }
            AllocSelector => {
                let src = self.pop()?;
                if src != 0 && self.seg(src).is_err() {
                    return Ok(0);
                }
                let (target, base) = self.address(src);
                let Some(h) = (0xe007..0xe407u16)
                    .step_by(8)
                    .find(|h| !self.heap.aliases.iter().any(|a| a.0 == *h))
                else {
                    return Ok(0);
                };
                self.heap.aliases.push((h, target, base));
                Ok(h)
            }
            FreeSelector => {
                let h = self.pop()?;
                if let Some(i) = self.heap.aliases.iter().position(|a| a.0 == h) {
                    self.heap.aliases.swap_remove(i);
                    Ok(0)
                } else {
                    Ok(h)
                }
            }
            LongPtrAdd => {
                let (hi, lo) = self.ptr()?;
                let (s, _) = self.ptr()?;
                let delta = ((hi as u32) << 16 | lo as u32) as i32;
                let (target, base) = self.address(s);
                let Some(pos) = base.checked_add_signed(delta as isize) else {
                    return Ok(0);
                };
                if self.seg(target).is_err() || pos > self.seg(target)?.bytes.len() {
                    return Ok(0);
                }
                if let Some(a) = self.heap.aliases.iter_mut().find(|a| a.0 == s) {
                    a.2 = pos;
                    Ok(1)
                } else {
                    Ok(0)
                }
            }
            GlobalDOSAlloc => {
                let (hi, lo) = self.ptr()?;
                self.reg[2] = 0;
                let size = (hi as usize) << 16 | lo as usize;
                if size == 0 || size > 65536 {
                    return Ok(0);
                }
                let len = size.div_ceil(16) as u16;
                let mut para = 0x1000;
                for &(_, start, n) in &self.heap.dos {
                    if para + len <= start {
                        break;
                    }
                    para = start + n;
                }
                if para + len > 0xa000 {
                    return Ok(0);
                }
                self.push(0)?;
                self.push(hi)?;
                self.push(lo)?;
                let h = self.kernel_call(GlobalAlloc)?;
                if h != 0 {
                    self.heap.dos.push((h, para, len));
                    self.heap.dos.sort_unstable_by_key(|v| v.1);
                    self.reg[2] = para;
                }
                Ok(h)
            }
            GlobalDOSFree => {
                let h = self.pop()?;
                if !self.heap.dos.iter().any(|b| b.0 == h) {
                    return Ok(h);
                }
                self.push(h)?;
                self.kernel_call(GlobalFree)
            }
            Lstrcmp | Lstrcmpi => {
                let b = self.ptr()?;
                let a = self.ptr()?;
                let (a, b) = (self.string_bytes(a)?, self.string_bytes(b)?);
                let order = if matches!(op, Lstrcmpi) {
                    a.iter()
                        .map(|c| c.to_ascii_lowercase())
                        .cmp(b.iter().map(|c| c.to_ascii_lowercase()))
                } else {
                    a.cmp(b)
                };
                Ok(order as i16 as u16)
            }
            GetModuleUsage => {
                let h = self.pop()?;
                Ok(if h == self.image.instance {
                    1
                } else {
                    self.heap
                        .refs
                        .get(h.wrapping_sub(64) as usize)
                        .copied()
                        .unwrap_or(0)
                })
            }
            GlobalHandle => {
                let sel = self.pop()?;
                let h = if self.heap.globals.iter().any(|b| b.addr == sel)
                    || sel & 7 == 7
                        && self
                            .image
                            .segments
                            .get((sel >> 3).wrapping_sub(1) as usize)
                            .is_some_and(|s| !s.bytes.is_empty())
                {
                    sel
                } else {
                    0
                };
                self.reg[2] = h;
                Ok(h)
            }
            LocalFlags | GlobalFlags => {
                let h = self.pop()?;
                let pool = if matches!(op, LocalFlags) {
                    &self.heap.blocks
                } else {
                    &self.heap.globals
                };
                Ok(pool
                    .iter()
                    .find(|b| h != 0 && b.handle == h)
                    .map_or(0x8000, |b| b.locks.min(255)))
            }
            InitTask => {
                // The DGROUP stack bounds are also used directly by runtimes
                // allocating scratch space upwards from the low end.
                let sp = self.image.sp;
                if self.image.ss == self.image.instance && sp >= 16 && self.image.stack_size != 0 {
                    let top = sp.saturating_sub(self.image.stack_size).max(16);
                    let header = self.buffer((self.image.instance, 10), 6)?;
                    header[..2].copy_from_slice(&top.to_le_bytes());
                    header[2..4].copy_from_slice(&sp.to_le_bytes());
                    header[4..].copy_from_slice(&sp.to_le_bytes());
                }
                if self.heap.cmdline == 0 {
                    let env = selector(self.image.segments.len());
                    self.image.segments.push(Segment {
                        bytes: b"PATH=C:\\SYSTEM\0\0\x01\0C:\\APP.EXE\0".to_vec(),
                        data: true,
                    });
                    self.heap.cmdline = selector(self.image.segments.len());
                    self.image.segments.push(Segment {
                        bytes: {
                            let mut psp = vec![0; 256];
                            psp[44..46].copy_from_slice(&env.to_le_bytes());
                            psp
                        },
                        data: true,
                    });
                }
                self.es = self.heap.cmdline;
                self.reg[3] = 0x81;
                self.reg[1] = 0;
                self.reg[2] = 1;
                self.reg[6] = 0;
                self.reg[7] = self.image.instance;
                Ok(1)
            }
            GetCurrentTask => Ok(1),
            IsTask => Ok((self.pop()? == 1) as u16),
            MakeProcInstance => {
                self.pop()?;
                let (sel, off) = self.ptr()?;
                self.reg[2] = sel;
                Ok(off)
            }
            FreeProcInstance => {
                self.ptr()?;
                Ok(0)
            }
            Lstrcpy | Lstrcat | Lstrcpyn => {
                let cap = if matches!(op, Lstrcpyn) {
                    self.pop()? as usize
                } else {
                    65536
                };
                let src = self.ptr()?;
                let dst = self.ptr()?;
                let mut data = if matches!(op, Lstrcat) {
                    self.string_bytes(dst)?.to_vec()
                } else {
                    Vec::new()
                };
                data.extend_from_slice(self.string_bytes(src)?);
                if cap > 0 {
                    data.truncate(cap - 1);
                    data.push(0);
                    self.buffer(dst, data.len())?.copy_from_slice(&data)
                }
                self.reg[2] = dst.0;
                Ok(dst.1)
            }
            GetWinFlags => {
                self.reg[2] = 0;
                Ok(0x11)
            }
            WaitEvent | FreeLibrary => {
                let h = self.pop()?;
                if matches!(op, FreeLibrary)
                    && let Some(r) = self.heap.refs.get_mut(h.wrapping_sub(64) as usize)
                {
                    *r = r.saturating_sub(1)
                }
                Ok(0)
            }
            LocalInit => {
                let end = self.pop()? as usize;
                let start = self.pop()? as usize;
                let sel = self.pop()?;
                let sel = if sel == 0 { self.image.ds } else { sel };
                if sel != self.image.instance {
                    // LocalInit can dedicate a separate GlobalAlloc segment to
                    // a local heap. Local operations use the current DS.
                    let Some(g) = self.heap.globals.iter().find(|b| b.handle == sel) else {
                        return Ok(0);
                    };
                    let range = if start == 0 {
                        g.size.saturating_sub(end).max(16)..g.size
                    } else {
                        start..end
                    };
                    if range.start >= range.end
                        || range.end > g.size
                        || self.heap.local_arenas.iter().any(|a| a.0 == sel)
                    {
                        return Ok(0);
                    }
                    self.heap.local_arenas.push((sel, range, Vec::new()));
                    return Ok(1);
                }
                if start == 0 {
                    return Ok((end <= self.image.local.len()) as u16);
                }
                if start >= end
                    || !self.heap.blocks.is_empty()
                    || start < self.image.local.start
                    || end > self.image.local.end
                {
                    return Ok(0);
                }
                self.image.local = start..end;
                Ok(1)
            }
            LocalReAlloc | GlobalReAlloc => {
                let flags = self.pop()?;
                let global = matches!(op, GlobalReAlloc);
                let n = if global {
                    let (hi, lo) = self.ptr()?;
                    ((hi as usize) << 16) | lo as usize
                } else {
                    (self.pop()? as usize).next_multiple_of(2)
                };
                let h = self.pop()?;
                if global && h != 0 && h == self.user.clip.text {
                    return Ok(0);
                }
                // A loaded data segment also has a global handle. Preserve its
                // selector on growth and never make image code writable.
                if global
                    && h & 7 == 7
                    && !self.heap.globals.iter().any(|b| b.handle == h)
                    && let Some(seg) = self.image.segments.get((h >> 3).wrapping_sub(1) as usize)
                    && seg.data
                    && !seg.bytes.is_empty()
                    && n <= 65536
                    && n > 0
                {
                    let old = seg.bytes.len();
                    if n > old {
                        if self
                            .image
                            .segments
                            .iter()
                            .map(|s| s.bytes.len())
                            .sum::<usize>()
                            + n
                            - old
                            > 8 * 1024 * 1024
                        {
                            return Ok(0);
                        }
                        self.image.segments[(h >> 3) as usize - 1]
                            .bytes
                            .resize(n, 0);
                        if h == self.image.instance && self.image.local.end == old {
                            self.image.local.end = n
                        }
                    }
                    return Ok(h);
                }
                let pool = if global {
                    &mut self.heap.globals
                } else {
                    &mut self.heap.blocks
                };
                let Some(i) = pool.iter().position(|b| h != 0 && b.handle == h) else {
                    return Ok(0);
                };
                if flags & 0x80 != 0 {
                    pool[i].movable = flags & 2 != 0;
                    return Ok(h);
                }
                let addr = pool[i].addr;
                if n == 0 && !global && pool[i].movable {
                    pool[i].size = 2;
                    self.buffer((self.image.instance, addr), 2)?.fill(0);
                    return Ok(h);
                }
                if n == 0
                    || n > 65536
                    || (global
                        && n > pool[i].size
                        && pool.iter().map(|b| b.size).sum::<usize>() + n - pool[i].size
                            > 4 * 1024 * 1024)
                    || (global
                        && self
                            .heap
                            .local_arenas
                            .iter()
                            .any(|a| a.0 == h && n < a.1.end))
                {
                    return Ok(0);
                }
                if global {
                    self.image.segments[(h >> 3) as usize - 1]
                        .bytes
                        .resize(n, 0);
                    pool[i].size = n;
                    return Ok(h);
                }
                let end = addr as usize + n;
                let old = pool[i].size;
                let next = pool.get(i + 1).map(|b| b.addr as usize);
                let locked = pool[i].locks != 0;
                let movable = pool[i].movable;
                if next.is_none_or(|addr| end <= addr) && self.grow_local(end) {
                    self.heap.blocks[i].size = n;
                    if n > old {
                        self.buffer((self.image.instance, addr), n)?[old..].fill(0);
                    }
                    return Ok(h);
                }
                if n > 65535 || locked || (!movable && flags & 2 == 0) {
                    return Ok(0);
                }
                let new = self.alloc_local(n, flags)?;
                if new == 0 {
                    return Ok(0);
                }
                let ds = (self.image.instance >> 3) as usize - 1;
                self.image.segments[ds]
                    .bytes
                    .copy_within(addr as usize..addr as usize + old.min(n), new as usize);
                self.heap.blocks.retain(|b| b.addr != addr);
                if addr != h {
                    let block = self.heap.blocks.iter_mut().find(|b| b.addr == new).unwrap();
                    block.handle = h;
                    block.movable = true;
                    self.buffer((self.image.instance, h), 2)?
                        .copy_from_slice(&new.to_le_bytes());
                    return Ok(h);
                }
                Ok(new)
            }
            LocalCompact => {
                self.pop()?;
                // Report the largest existing gap without moving locked payloads.
                let mut cursor = self.image.local.start.max(2).next_multiple_of(2);
                let mut largest = 0;
                for block in &self.heap.blocks {
                    largest = largest.max((block.addr as usize).saturating_sub(cursor));
                    cursor = block.addr as usize + block.size;
                }
                Ok(largest
                    .max(self.image.local.end.saturating_sub(cursor))
                    .min(65534) as u16
                    & !1)
            }
            LocalAlloc => {
                let n = (self.pop()? as usize).max(1).next_multiple_of(2);
                let flags = self.pop()?;
                if flags & 2 == 0 {
                    return self.alloc_local(n, flags);
                }
                // Win16 compilers dereference movable handles directly. Reserve a
                // stable cell in DS, separate from the relocatable payload.
                let h = self.alloc_local(4, 0)?;
                if h == 0 {
                    return Ok(0);
                }
                let addr = self.alloc_local(n, flags)?;
                if addr == 0 {
                    self.heap.blocks.retain(|b| b.addr != h);
                    return Ok(0);
                }
                self.heap
                    .blocks
                    .iter_mut()
                    .find(|b| b.addr == h)
                    .unwrap()
                    .handle = 0;
                self.heap
                    .blocks
                    .iter_mut()
                    .find(|b| b.addr == addr)
                    .unwrap()
                    .handle = h;
                self.buffer((self.image.instance, h), 2)?
                    .copy_from_slice(&addr.to_le_bytes());
                Ok(h)
            }
            GlobalAlloc => {
                let (hi, lo) = self.ptr()?;
                let flags = self.pop()?;
                let n = ((hi as usize) << 16 | lo as usize).max(1);
                // Office keeps many small blocks open while writing templates.
                // Bound descriptors separately from the existing 4 MiB budget.
                if n > 65536
                    || self.heap.globals.len() >= 256
                    || self.heap.globals.iter().map(|b| b.size).sum::<usize>() + n > 4 * 1024 * 1024
                {
                    return Ok(0);
                }
                let segs = &mut self.image.segments;
                let i = segs
                    .iter()
                    .position(|s| s.bytes.is_empty())
                    .unwrap_or(segs.len());
                let seg = Segment {
                    data: true,
                    bytes: vec![0; n],
                };
                if i == segs.len() {
                    segs.push(seg)
                } else {
                    segs[i] = seg
                }
                let h = selector(i);
                self.heap.globals.push(Block::new(h, n, flags));
                Ok(h)
            }
            _ => {
                let h = self.pop()?;
                let global = matches!(op, GlobalFree | GlobalLock | GlobalUnlock | GlobalSize);
                if matches!(op, GlobalSize | GlobalLock)
                    && !self.heap.globals.iter().any(|b| b.handle == h)
                    && h & 7 == 7
                    && let Some(seg) = self.image.segments.get((h >> 3).wrapping_sub(1) as usize)
                    && !seg.bytes.is_empty()
                {
                    let n = seg.bytes.len();
                    self.reg[2] = if matches!(op, GlobalLock) {
                        h
                    } else {
                        (n >> 16) as u16
                    };
                    return Ok(if matches!(op, GlobalLock) {
                        0
                    } else {
                        n as u16
                    });
                }
                let blocks = if global {
                    &mut self.heap.globals
                } else {
                    &mut self.heap.blocks
                };
                if matches!(op, GlobalLock | GlobalSize) {
                    self.reg[2] = 0
                }
                let Some(i) = blocks.iter().position(|b| h != 0 && b.handle == h) else {
                    return Ok(if matches!(op, LocalFree | GlobalFree) {
                        h
                    } else {
                        0
                    });
                };
                let b = &mut blocks[i];
                Ok(match op {
                    LocalSize | GlobalSize => {
                        if global {
                            self.reg[2] = (b.size >> 16) as u16
                        }
                        b.size as u16
                    }
                    LocalLock => b.lock(),
                    GlobalLock => {
                        self.reg[2] = b.lock();
                        0
                    }
                    LocalUnlock | GlobalUnlock => b.unlock(),
                    LocalFree | GlobalFree => {
                        if b.locks != 0 || (global && h == self.user.clip.text) {
                            return Ok(h);
                        }
                        if global {
                            self.heap.local_arenas.retain(|a| a.0 != h);
                            self.heap.dos.retain(|b| b.0 != h);
                            self.heap.aliases.retain(|a| a.1 != h);
                            self.image.segments[(h >> 3) as usize - 1].bytes = Vec::new()
                        }
                        let old = blocks.remove(i);
                        if !global && old.addr != h {
                            blocks.retain(|b| b.addr != h)
                        }
                        0
                    }
                    _ => return Err(Error::UnsupportedSegment),
                })
            }
        }
    }
}
