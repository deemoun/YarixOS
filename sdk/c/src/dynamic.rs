//! Optional native ELF library ABI. One immutable, position-independent RX load
//! segment. No imports, writable segments, constructors, TLS or relocations.
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::ffi::{c_char, c_void};
use yarixos_rt::{
    fs,
    sync::Mutex,
    vmo::{EXEC, Mapping, READ},
};

struct Library {
    path: String,
    map: Mapping,
    refs: usize,
    symbols: usize,
    count: usize,
    strings: usize,
    size: usize,
    end: usize,
}
static LIBS: Mutex<Vec<Library>> = Mutex::new(Vec::new());
static ERRORS: Mutex<BTreeMap<usize, &'static core::ffi::CStr>> = Mutex::new(BTreeMap::new());

fn failed(msg: &'static core::ffi::CStr) -> *mut c_void {
    ERRORS.lock().insert(super::__yarix_errno() as usize, msg);
    core::ptr::null_mut()
}

fn word<const N: usize>(buf: &[u8], at: usize) -> Option<[u8; N]> {
    buf.get(at..)?.get(..N)?.try_into().ok()
}
fn number(buf: &[u8], at: usize) -> Option<usize> {
    Some(usize::from_le_bytes(word(buf, at)?))
}

impl Library {
    fn open(path: &str) -> Option<Self> {
        let leaf = path.strip_prefix("/lib/")?;
        if leaf.contains('/') || !leaf.ends_with(".so") {
            return None;
        }
        let file = fs::File::open(path).ok()?;
        let len = file.metadata().ok()?.len() as usize;
        if !(176..=16 * 1024 * 1024).contains(&len) {
            return None;
        }
        let map = file.vmo().ok()?.map(0, len, READ | EXEC).ok()?;
        // SAFETY: the system image mapping is immutable, readable and owned by map.
        let data = unsafe { map.as_slice() }.get(..len)?;
        let machine = if cfg!(target_arch = "aarch64") {
            183
        } else {
            62
        };
        if &data[..7] != b"\x7fELF\x02\x01\x01"
            || data[16..20] != [3, 0, machine, 0]
            || number(data, 32)? != 64
            || data[54..58] != [56, 0, 2, 0]
            || number(data, 64)? != (5usize << 32) | 1
            || number(data, 72)? != 0
            || number(data, 80)? != 0
            || number(data, 120)? != (4usize << 32) | 2
        {
            return None;
        }
        let end = number(data, 96)?;
        if end != number(data, 104)? {
            return None;
        }
        let image = data.get(..end)?;
        let dynamic = image.get(number(data, 128)?..)?.get(..number(data, 152)?)?;
        let mut tags = [0; 12];
        let mut terminated = false;
        for tag in dynamic.chunks_exact(16) {
            match number(tag, 0)? {
                0 => {
                    terminated = true;
                    break;
                }
                key @ (4 | 5 | 6 | 10 | 11) => tags[key] = number(tag, 8)?,
                30 if number(tag, 8)? == 2 => (),
                _ => return None,
            }
        }
        if !terminated || tags[11] != 24 {
            return None;
        }
        let count = u32::from_le_bytes(word(image.get(tags[4]..)?, 4)?) as usize;
        image.get(tags[6]..)?.get(..count.checked_mul(24)?)?;
        image.get(tags[5]..)?.get(..tags[10])?;
        Some(Self {
            path: path.into(),
            map,
            refs: 1,
            symbols: tags[6],
            count,
            strings: tags[5],
            size: tags[10],
            end,
        })
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        // SAFETY: open validated both tables within this live, immutable mapping.
        let image = unsafe { self.map.as_slice() };
        let names = &image[self.strings..self.strings + self.size];
        for sym in image[self.symbols..][..self.count * 24].chunks_exact(24) {
            if !matches!(sym[4], 0x12 | 0x22) || sym[6..8] == [0, 0] {
                continue;
            }
            let offset = u32::from_le_bytes(word(sym, 0)?) as usize;
            let text = names.get(offset..)?;
            if text
                .strip_prefix(name.as_bytes())
                .is_some_and(|s| s.first() == Some(&0))
            {
                let start = number(sym, 8)?;
                if start >= 176
                    && start < self.end
                    && start.checked_add(number(sym, 16)?)? <= self.end
                {
                    return Some(self.map.addr() + start);
                }
            }
        }
        None
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dlopen(path: *const c_char, flags: i32) -> *mut c_void {
    // SAFETY: dlopen requires a NUL-terminated name valid throughout this call.
    let Ok(path) = (unsafe { super::paths::path(path) }) else {
        return failed(c"invalid library name");
    };
    if flags != 2 {
        return failed(c"expected RTLD_NOW");
    }
    let mut libs = LIBS.lock();
    if let Some(lib) = libs.iter_mut().find(|lib| lib.path == path) {
        lib.refs += 1;
        return lib.map.addr() as _;
    }
    let Some(lib) = Library::open(path) else {
        return failed(c"missing or incompatible native library");
    };
    let addr = lib.map.addr();
    libs.push(lib);
    addr as _
}
#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dlsym(handle: usize, name: *const c_char) -> *mut c_void {
    // SAFETY: dlsym requires a NUL-terminated symbol valid throughout this call.
    let Ok(name) = (unsafe { super::paths::path(name) }) else {
        return failed(c"invalid symbol");
    };
    LIBS.lock()
        .iter()
        .find(|lib| lib.map.addr() == handle)
        .and_then(|lib| lib.lookup(name))
        .map_or_else(|| failed(c"symbol not found"), |addr| addr as _)
}
#[unsafe(no_mangle)]
extern "C" fn yarix_dlclose(handle: usize) -> i32 {
    let mut libs = LIBS.lock();
    let Some(i) = libs.iter().position(|lib| lib.map.addr() == handle) else {
        failed(c"unknown library");
        return -1;
    };
    libs[i].refs -= 1;
    if libs[i].refs == 0 {
        libs.swap_remove(i);
    }
    0
}
#[unsafe(no_mangle)]
extern "C" fn yarix_dlerror() -> *const c_char {
    ERRORS
        .lock()
        .remove(&(super::__yarix_errno() as usize))
        .map_or(core::ptr::null(), |s| s.as_ptr())
}
