//! Native bootstrap syscall subset. Each process owns its handles and all user
//! copies walk that process's page tables. The boot CPU serializes syscalls.
use super::channel::Endpoint;
use super::*;
use alloc::{rc::Rc, vec};
use core::cell::Cell;
use vibe_abi::{self as abi, err, info, obj, rights, signals, sys};
const HEAP: usize = 0x20_0000_0000;
const MAX_HEAP: usize = 8 << 20;

pub(super) fn program(path: &[u8]) -> Option<&'static [u8]> {
    crate::image::lookup(path)?
        .data
        .filter(|d| d.starts_with(b"\x7fELF"))
}

#[derive(Clone)]
pub(super) enum Object {
    Disk(u64, u32, Rc<Cell<usize>>),
    Input,
    Console,
    File(crate::image::Node, Rc<core::cell::Cell<usize>>),
    Channel(Endpoint),
    Memory(Rc<Vec<memory::FramePage>>),
    Child(usize, Rc<Cell<Option<i64>>>, alloc::sync::Weak<Thread>),
}
pub(super) struct ProcessState {
    handles: Vec<Option<Object>>,
    mappings: Vec<(usize, Rc<Vec<memory::FramePage>>, usize, usize)>,
    waiting: Vec<abi::WaitItem>,
    deadline: u64,
    exit: Rc<Cell<Option<i64>>>,
}
impl ProcessState {
    pub(super) fn new(handles: Vec<Object>) -> Self {
        Self {
            waiting: Vec::new(),
            deadline: abi::DEADLINE_INFINITE,
            handles: handles.into_iter().map(Some).collect(),
            mappings: Vec::new(),
            exit: Rc::new(Cell::new(None)),
        }
    }
    fn get(&self, h: usize) -> Result<&Object, i64> {
        self.handles
            .get(h.wrapping_sub(1))
            .and_then(Option::as_ref)
            .ok_or(err::BAD_HANDLE)
    }
    fn add(&mut self, o: Object) -> Result<i64, i64> {
        if let Some(i) = self.handles.iter().position(Option::is_none) {
            self.handles[i] = Some(o);
            return Ok((i + 1) as i64);
        }
        if self.handles.len() >= 64 {
            return Err(err::NO_MEMORY);
        }
        self.handles.push(Some(o));
        Ok(self.handles.len() as i64)
    }
}
// SAFETY: the following kernel-to-user ABI records consist entirely of integer
// fields without padding (as defined by vibe_abi).
fn put<T: Copy>(root: &Root, p: usize, v: &T) -> Result<(), i64> {
    // SAFETY: used only with initialized, padding-free ABI records and integers.
    let bytes = unsafe { core::slice::from_raw_parts((v as *const T).cast(), size_of::<T>()) };
    root.copy_out(p, bytes)
}
fn get<T: Copy>(root: &Root, p: usize) -> Result<T, i64> {
    let mut v = core::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: callers use integer-only ABI records accepting every bit pattern.
    unsafe {
        let bytes = core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), size_of::<T>());
        root.copy_in(p, bytes)?;
        Ok(v.assume_init())
    }
}
pub(super) fn startup(
    root: &Root,
    id: usize,
    base: usize,
    size: usize,
    args: &[u8],
    handles: usize,
) {
    let numbers = base + 128;
    let argv = base + 512;
    for i in 0..handles {
        put(root, numbers + i * 4, &(i as u32 + 1)).unwrap();
    }
    root.copy_out(argv, args).unwrap();
    put(
        root,
        base,
        &abi::StartupInfo {
            magic: abi::STARTUP_MAGIC,
            version: abi::STARTUP_VERSION,
            pid: (id - 5) as _,
            args: argv as _,
            args_len: args.len() as _,
            argc: args.split(|&c| c == 0).count() as _,
            handle_count: handles as _,
            handles: numbers as _,
            stack_base: base as _,
            stack_size: size as _,
        },
    )
    .unwrap();
}
pub(super) fn finish(s: &mut Scheduler, code: i64) {
    // SAFETY: current process state is exclusive while IRQs are masked.
    unsafe {
        (&*s.current.process.get()).exit.set(Some(code));
    }
}

fn readiness(p: &ProcessState, it: &abi::WaitItem) -> Result<u32, i64> {
    let ready = match p.get(it.handle as usize)? {
        Object::Channel(ch) => {
            if ch.rights & rights::WAIT == 0 {
                return Err(err::ACCESS);
            }
            ch.signals()
        }
        Object::File(..) | Object::Disk(..) => signals::READABLE,
        Object::Input => {
            if crate::ps2::event_ready() {
                signals::READABLE
            } else {
                0
            }
        }
        Object::Console => {
            signals::WRITABLE
                | if crate::console::ready() {
                    signals::READABLE
                } else {
                    0
                }
        }
        Object::Child(_, code, _) => {
            if code.get().is_none() {
                0
            } else {
                signals::TERMINATED
            }
        }
        _ => 0,
    };
    Ok(ready & it.signals)
}
pub(super) fn has_deadline(t: &Thread) -> bool {
    // SAFETY: only called for parked tasks by the boot CPU with interrupts masked.
    unsafe { (&*t.process.get()).deadline != abi::DEADLINE_INFINITE }
}
pub(super) fn wake(s: &mut Scheduler) {
    for i in (0..s.parked.len()).rev() {
        // SAFETY: parked process state is stable under the boot CPU's interrupt gate.
        let p = unsafe { &*s.parked[i].process.get() };
        if p.waiting
            .iter()
            .any(|it| readiness(p, it).is_ok_and(|r| r != 0))
            || p.deadline <= s.ticks * 10_000_000
        {
            s.queue.insert(s.parked.swap_remove(i));
        }
    }
}
pub(super) fn call(s: &mut Scheduler, f: &Frame) -> Result<Option<i64>, i64> {
    let current = s.current.clone();
    let root = &current.root;
    // SAFETY: this is the sole boot CPU, executing an interrupt gate with IF clear.
    let p = unsafe { &mut *current.process.get() };
    let (a, b, c, d) = (
        f.rdi as usize,
        f.rsi as usize,
        f.rdx as usize,
        f.r10 as usize,
    );
    let bytes = |addr, size, max| {
        if size > max {
            return Err(err::TOO_BIG);
        }
        let mut out = vec![0; size];
        root.copy_in(addr, &mut out)?;
        Ok(out)
    };
    let n = match f.rax {
        sys::DEBUG_WRITE => {
            let data = bytes(a, b, 4096)?;
            crate::console::output(&data);
            b as i64
        }
        sys::HANDLE_CLOSE => {
            p.get(a)?;
            p.handles[a - 1] = None;
            0
        }
        sys::HANDLE_DUPLICATE => {
            let mut obj = p.get(a)?.clone();
            if let Object::Channel(ch) = &mut obj {
                if ch.rights & rights::DUPLICATE == 0 {
                    return Err(err::ACCESS);
                }
                if b != rights::SAME as usize {
                    if b as u32 & !ch.rights != 0 {
                        return Err(err::ACCESS);
                    }
                    ch.rights = b as u32;
                }
            } else if b != rights::SAME as usize {
                return Err(err::UNSUPPORTED);
            }
            p.add(obj)?
        }
        sys::OBJECT_INFO => match b as u32 {
            info::HANDLE => {
                let (kind, access) = match p.get(a)? {
                    Object::Disk(_, flags, _) => (
                        obj::FILE,
                        rights::BASIC
                            | if flags & abi::fs::READ != 0 {
                                rights::READ
                            } else {
                                0
                            }
                            | if flags & abi::fs::WRITE != 0 {
                                rights::WRITE
                            } else {
                                0
                            },
                    ),
                    Object::File(..) => (obj::FILE, rights::BASIC | rights::READ),
                    Object::Channel(ch) => (obj::CHANNEL, ch.rights),
                    Object::Input => (obj::INPUT_QUEUE, rights::BASIC | rights::READ),
                    Object::Console => (obj::CONSOLE, rights::BASIC | rights::READ | rights::WRITE),
                    Object::Child(..) => (obj::PROCESS, rights::BASIC | rights::MANAGE),
                    Object::Memory(_) => (obj::VMO, rights::BASIC | rights::READ | rights::WRITE),
                };
                if d < size_of::<abi::HandleInfo>() {
                    return Err(err::BUFFER_TOO_SMALL);
                }
                put(
                    root,
                    c,
                    &abi::HandleInfo {
                        koid: a as _,
                        obj_type: kind,
                        rights: access,
                    },
                )?;
                0
            }
            info::PROCESS => {
                let Object::Child(id, status, _) = p.get(a)? else {
                    return Err(err::WRONG_TYPE);
                };
                if d < size_of::<abi::ProcInfo>() {
                    return Err(err::BUFFER_TOO_SMALL);
                }
                // SAFETY: ProcInfo contains only integer fields and integer arrays.
                let mut value: abi::ProcInfo = unsafe { core::mem::zeroed() };
                let code = status.get();
                value.pid = (id - 5) as _;
                value.parent = (current.id - 5) as _;
                value.state = if code.is_none() {
                    abi::state::READY
                } else {
                    abi::state::EXITED
                };
                value.exit_code = code.unwrap_or(0);
                put(root, c, &value)?;
                0
            }
            _ => return Err(err::UNSUPPORTED),
        },
        sys::VMO_CREATE => {
            if a == 0 || a > MAX_HEAP {
                return Err(err::NO_MEMORY);
            }
            let count = a.div_ceil(4096);
            if memory::available() < count + 1024 {
                return Err(err::NO_MEMORY);
            }
            p.add(Object::Memory(Rc::new(
                (0..count)
                    .map(|_| memory::FramePage(memory::pages(0)))
                    .collect(),
            )))?
        }
        sys::VM_MAP => {
            let Object::Memory(frames) = p.get(a)?.clone() else {
                return Err(err::WRONG_TYPE);
            };
            if !b.is_multiple_of(4096)
                || c == 0
                || c > MAX_HEAP
                || b.checked_add(c).is_none_or(|end| end > frames.len() * 4096)
                || d != (abi::vm::READ | abi::vm::WRITE) as usize
                || f.r8 != 0
            {
                return Err(err::UNSUPPORTED);
            }
            let len = c.next_multiple_of(4096);
            let mut start = HEAP;
            p.mappings.sort_by_key(|v| v.0);
            for (addr, _, _, size) in &p.mappings {
                if start + len <= *addr {
                    break;
                }
                start = addr + size;
            }
            if start + len > HEAP + MAX_HEAP * 4 {
                return Err(err::NO_MEMORY);
            }
            for off in (0..len).step_by(4096) {
                root.map_borrowed(start + off, frames[(b + off) / 4096].0, USER | WRITE | NX);
            }
            p.mappings.push((start, frames, b, len));
            start as i64
        }
        sys::VM_UNMAP => {
            if !a.is_multiple_of(4096) || !b.is_multiple_of(4096) || b == 0 {
                return Err(err::INVALID);
            }
            let end = a.checked_add(b).ok_or(err::INVALID)?;
            let i = p
                .mappings
                .iter()
                .position(|(base, _, _, len)| *base <= a && end <= base + len)
                .ok_or(err::INVALID)?;
            let (base, frames, offset, len) = p.mappings.swap_remove(i);
            for va in (a..end).step_by(4096) {
                root.unmap_user(va);
            }
            if base < a {
                p.mappings.push((base, frames.clone(), offset, a - base));
            }
            if end < base + len {
                p.mappings
                    .push((end, frames, offset + end - base, base + len - end));
            }
            0
        }
        sys::INPUT_READ => {
            if !matches!(p.get(a)?, Object::Input) {
                return Err(err::WRONG_TYPE);
            }
            let mut count = 0;
            while count < c.min(abi::input::READ_MAX) {
                let Some(event) = crate::ps2::event() else {
                    break;
                };
                put(
                    root,
                    b.checked_add(count * size_of::<abi::InputEvent>())
                        .ok_or(err::FAULT)?,
                    &event,
                )?;
                count += 1;
            }
            if count == 0 && c != 0 {
                return Err(err::SHOULD_WAIT);
            }
            count as i64
        }
        sys::FS_OPEN | sys::FS_STAT | sys::FS_MKDIR
            if crate::disk::path(&bytes(a, b, 4096)?)?.is_some() =>
        {
            let path = crate::disk::path(&bytes(a, b, 4096)?)?.unwrap();
            match f.rax {
                sys::FS_OPEN => {
                    let ino = crate::disk::open(&path, c as u32)?;
                    p.add(Object::Disk(ino, c as u32, Rc::default()))?
                }
                sys::FS_STAT => {
                    if d < size_of::<abi::Stat>() {
                        return Err(err::BUFFER_TOO_SMALL);
                    }
                    put(root, c, &crate::disk::stat(crate::disk::lookup(&path)?)?)?;
                    0
                }
                _ => {
                    crate::disk::mkdir(&path)?;
                    0
                }
            }
        }
        sys::FS_SYNC => {
            crate::disk::sync()?;
            0
        }
        sys::FILE_READ
        | sys::FILE_READ_AT
        | sys::FILE_WRITE
        | sys::FILE_WRITE_AT
        | sys::FILE_SYNC
        | sys::FILE_STAT
        | sys::FILE_SEEK
        | sys::FILE_READDIR
            if matches!(p.get(a)?, Object::Disk(..)) =>
        {
            let Object::Disk(ino, flags, cursor) = p.get(a)? else {
                unreachable!()
            };
            match f.rax {
                sys::FILE_SYNC => {
                    crate::disk::sync()?;
                    0
                }
                sys::FILE_STAT => {
                    if c < size_of::<abi::Stat>() {
                        return Err(err::BUFFER_TOO_SMALL);
                    }
                    put(root, b, &crate::disk::stat(*ino)?)?;
                    0
                }
                sys::FILE_SEEK => {
                    let base = match c as u32 {
                        abi::fs::SEEK_SET => 0,
                        abi::fs::SEEK_CUR => cursor.get(),
                        abi::fs::SEEK_END => crate::disk::stat(*ino)?.size as usize,
                        _ => return Err(err::INVALID),
                    };
                    let pos = base
                        .checked_add_signed(b as isize)
                        .filter(|&v| v <= i64::MAX as usize)
                        .ok_or(err::OUT_OF_RANGE)?;
                    cursor.set(pos);
                    pos as i64
                }
                sys::FILE_READDIR => {
                    if flags & abi::fs::READ == 0 {
                        return Err(err::ACCESS);
                    }
                    let mut n = 0;
                    for entry in crate::disk::entries(*ino)?
                        .into_iter()
                        .skip(cursor.get())
                        .take(c.min(64))
                    {
                        put(
                            root,
                            b.checked_add(n * size_of::<abi::DirEntry>())
                                .ok_or(err::FAULT)?,
                            &entry,
                        )?;
                        n += 1;
                    }
                    cursor.set(cursor.get() + n);
                    n as i64
                }
                sys::FILE_READ | sys::FILE_READ_AT => {
                    if flags & abi::fs::READ == 0 {
                        return Err(err::ACCESS);
                    }
                    let off = if f.rax == sys::FILE_READ_AT {
                        d
                    } else {
                        cursor.get()
                    };
                    let mut data = vec![0; c.min(4096)];
                    let n = crate::disk::read(*ino, off as _, &mut data)?;
                    root.copy_out(b, &data[..n])?;
                    if f.rax == sys::FILE_READ {
                        cursor.set(off + n);
                    }
                    n as i64
                }
                _ => {
                    if flags & abi::fs::WRITE == 0 {
                        return Err(err::ACCESS);
                    }
                    let off = if f.rax == sys::FILE_WRITE_AT {
                        d
                    } else if flags & abi::fs::APPEND != 0 {
                        crate::disk::stat(*ino)?.size as usize
                    } else {
                        cursor.get()
                    };
                    let data = bytes(b, c.min(4096), 4096)?;
                    let n = crate::disk::write(*ino, off as _, &data)?;
                    if f.rax == sys::FILE_WRITE {
                        cursor.set(off + n);
                    }
                    n as i64
                }
            }
        }
        sys::FS_STAT => {
            let node = crate::image::lookup(&bytes(a, b, 4096)?).ok_or(err::NOT_FOUND)?;
            if d < size_of::<abi::Stat>() {
                return Err(err::BUFFER_TOO_SMALL);
            }
            put(root, c, &node.stat())?;
            0
        }
        sys::FS_OPEN => {
            let node = crate::image::lookup(&bytes(a, b, 4096)?).ok_or(err::NOT_FOUND)?;
            if c as u32 & !(abi::fs::READ | abi::fs::DIRECTORY) != 0 {
                return Err(err::READ_ONLY);
            }
            if c as u32 & abi::fs::DIRECTORY != 0 && node.data.is_some() {
                return Err(err::NOT_DIR);
            }
            p.add(Object::File(node, Rc::default()))?
        }
        sys::FILE_STAT => {
            let Object::File(node, _) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            if c < size_of::<abi::Stat>() {
                return Err(err::BUFFER_TOO_SMALL);
            }
            put(root, b, &node.stat())?;
            0
        }
        sys::FILE_SEEK => {
            let Object::File(node, cursor) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            let len = node.data.ok_or(err::IS_DIR)?.len();
            let base = match c as u32 {
                abi::fs::SEEK_SET => 0,
                abi::fs::SEEK_CUR => cursor.get(),
                abi::fs::SEEK_END => len,
                _ => return Err(err::INVALID),
            };
            let pos = base
                .checked_add_signed(b as isize)
                .filter(|v| *v <= i64::MAX as usize)
                .ok_or(err::OUT_OF_RANGE)?;
            cursor.set(pos);
            pos as i64
        }
        sys::FILE_READDIR => {
            let Object::File(node, cursor) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            if node.data.is_some() {
                return Err(err::NOT_DIR);
            }
            let mut n = 0;
            for entry in node.entries(cursor.get()).take(c.min(64)) {
                put(
                    root,
                    b.checked_add(n * size_of::<abi::DirEntry>())
                        .ok_or(err::FAULT)?,
                    &entry,
                )?;
                n += 1;
            }
            cursor.set(cursor.get() + n);
            n as i64
        }
        sys::FILE_READ | sys::FILE_READ_AT if matches!(p.get(a)?, Object::File(..)) => {
            let Object::File(node, cursor) = p.get(a)? else {
                unreachable!()
            };
            let data = node.data.ok_or(err::IS_DIR)?;
            let start = if f.rax == sys::FILE_READ_AT {
                d
            } else {
                cursor.get()
            }
            .min(data.len());
            let n = c.min(data.len() - start);
            root.copy_out(b, &data[start..start + n])?;
            if f.rax == sys::FILE_READ && n > 0 {
                cursor.set(start + n);
            }
            n as i64
        }
        sys::FILE_WRITE => {
            if !matches!(p.get(a)?, Object::Console) {
                return Err(err::WRONG_TYPE);
            }
            let data = bytes(b, c.min(4096), 4096)?;
            crate::console::output(&data);
            data.len() as i64
        }
        sys::FILE_READ => {
            if !matches!(p.get(a)?, Object::Console) {
                return Err(err::WRONG_TYPE);
            }
            if c == 0 {
                0
            } else if let Some(byte) = crate::console::try_input() {
                root.copy_out(b, &[byte])?;
                1
            } else {
                return Err(err::SHOULD_WAIT);
            }
        }
        sys::OBJECT_WAIT_MANY => {
            if b > abi::limits::WAIT_MANY_MAX {
                return Err(err::INVALID);
            }
            let mut items = Vec::new();
            let mut count = 0;
            for i in 0..b {
                let address = a
                    .checked_add(i * size_of::<abi::WaitItem>())
                    .ok_or(err::FAULT)?;
                let mut it: abi::WaitItem = get(root, address)?;
                it.observed = readiness(p, &it)?;
                count += i64::from(it.observed != 0);
                put(root, address, &it)?;
                items.push(it);
            }
            if count != 0 {
                count
            } else if c as u64 <= s.ticks * 10_000_000 {
                return Err(err::TIMED_OUT);
            } else {
                p.waiting = items;
                p.deadline = c as u64;
                s.parked.push(current.clone());
                return Ok(None);
            }
        }
        sys::CHANNEL_CREATE => {
            if b != 0 {
                return Err(err::UNSUPPORTED);
            }
            let (l, r) = Endpoint::pair();
            if p.handles.iter().flatten().count() > 62 {
                return Err(err::LIMIT);
            }
            let l = p.add(Object::Channel(l))? as u32;
            let r = p.add(Object::Channel(r))? as u32;
            if let Err(e) = put(root, a, &[l, r]) {
                p.handles[l as usize - 1] = None;
                p.handles[r as usize - 1] = None;
                return Err(e);
            }
            0
        }
        sys::CHANNEL_WRITE => {
            let Object::Channel(ch) = p.get(a)?.clone() else {
                return Err(err::WRONG_TYPE);
            };
            if ch.rights & rights::WRITE == 0 {
                return Err(err::ACCESS);
            }
            if f.r8 as usize > abi::limits::MSG_HANDLES_MAX {
                return Err(err::TOO_BIG);
            }
            let data = bytes(b, c, abi::limits::MSG_BYTES_MAX)?;
            let mut ids = Vec::new();
            let mut objects = Vec::new();
            for i in 0..f.r8 as usize {
                let id = get::<u32>(root, d.checked_add(i * 4).ok_or(err::FAULT)?)? as usize;
                let obj = p.get(id)?;
                if ids.contains(&id) {
                    return Err(err::INVALID);
                }
                if let Object::Channel(endpoint) = obj {
                    if endpoint.rights & rights::TRANSFER == 0 {
                        return Err(err::ACCESS);
                    }
                    if ch.related(endpoint) {
                        return Err(err::INVALID);
                    }
                }
                ids.push(id);
                objects.push(obj.clone());
            }
            ch.send(data, objects)?;
            for id in ids {
                p.handles[id - 1] = None;
            }
            0
        }
        sys::CHANNEL_READ => {
            let Object::Channel(ch) = p.get(a)?.clone() else {
                return Err(err::WRONG_TYPE);
            };
            if ch.rights & rights::READ == 0 {
                return Err(err::ACCESS);
            }
            ch.front(|data, objects| {
                put(
                    root,
                    f.r9 as usize,
                    &abi::ReadResult {
                        bytes: data.len() as _,
                        handles: objects.len() as _,
                    },
                )?;
                if data.len() > c || objects.len() > f.r8 as usize {
                    return Err(err::BUFFER_TOO_SMALL);
                }
                if objects.len() + p.handles.iter().flatten().count() > 64 {
                    return Err(err::LIMIT);
                }
                root.copy_out(b, data)?;
                let mut ids = Vec::new();
                for obj in objects {
                    ids.push(p.add(obj.clone())? as u32);
                }
                for (i, id) in ids.iter().enumerate() {
                    if let Err(e) = d
                        .checked_add(i * 4)
                        .ok_or(err::FAULT)
                        .and_then(|addr| put(root, addr, id))
                    {
                        for id in &ids {
                            p.handles[*id as usize - 1] = None;
                        }
                        return Err(e);
                    }
                }
                Ok(0)
            })?
        }
        sys::PROCESS_KILL => {
            let Object::Child(_, status, target) = p.get(a)? else {
                return Err(err::WRONG_TYPE);
            };
            if let Some(t) = target.upgrade() {
                if t.id == current.id {
                    return Err(err::UNSUPPORTED);
                }
                s.queue.take(Arc::as_ptr(&t));
                s.parked.retain(|v| v.id != t.id);
                status.set(Some(-1));
            }
            0
        }
        sys::PROCESS_SPAWN => {
            let req: abi::SpawnArgs = get(root, a)?;
            if req.args_len as usize > abi::limits::ARGS_MAX
                || req.handle_count > 16
                || req.flags != 0
                || req.cpu != abi::CPU_ANY
            {
                return Err(err::INVALID);
            }
            let path = bytes(req.path as _, req.path_len as _, 4096)?;
            let data = program(&path).ok_or(err::NOT_FOUND)?;
            let args = bytes(req.args as _, req.args_len as _, abi::limits::ARGS_MAX)?;
            let mut moved = Vec::new();
            let mut ids = Vec::new();
            for i in 0..req.handle_count as usize {
                let h = get::<u32>(
                    root,
                    (req.handles as usize)
                        .checked_add(i * 4)
                        .ok_or(err::FAULT)?,
                )? as usize;
                if ids.contains(&h) {
                    return Err(err::INVALID);
                }
                let object = p.get(h)?;
                if matches!(object,Object::Channel(ch) if ch.rights & rights::TRANSFER==0) {
                    return Err(err::ACCESS);
                }
                moved.push(object.clone());
                ids.push(h);
            }
            if memory::available() < 1536 || s.queue.len() + s.parked.len() >= 8 {
                return Err(err::NO_MEMORY);
            }
            let id = s.next_pid;
            let child = thread(s.image, id, Some(data), &args, moved);
            // SAFETY: child is newly initialized and has never run.
            let status = unsafe { (&*child.process.get()).exit.clone() };
            let h = p.add(Object::Child(id, status, Arc::downgrade(&child)))?;
            for id in ids {
                p.handles[id - 1] = None;
            }
            s.next_pid += 1;
            s.queue.insert(child);
            h
        }
        _ => return Err(err::UNSUPPORTED),
    };
    Ok(Some(n))
}
