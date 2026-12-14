//! Native small DSO loader. Only the immutable image and explicit startup
//! capabilities are searched. No path environment or global symbol injection.
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use core::ffi::{c_char, c_void};
use yarixos_abi::{
    dso::{self, Image},
    obj, rights,
};
use yarixos_rt::{
    env, fs, process,
    sync::Mutex,
    vmo::{EXEC, Mapping, READ, Vmo, WRITE},
};
const MACHINE: u8 = if cfg!(target_arch = "aarch64") {
    183
} else {
    62
};
struct Library {
    name: String,
    map: Mapping,
    _private: Option<Mapping>,
    refs: usize,
    symbols: BTreeMap<String, usize>,
    deps: Vec<usize>,
}
static LIBS: Mutex<Vec<Library>> = Mutex::new(Vec::new());
static PACKAGES: Mutex<Vec<(String, Vmo, usize)>> = Mutex::new(Vec::new());
static ERRORS: Mutex<BTreeMap<usize, &'static core::ffi::CStr>> = Mutex::new(BTreeMap::new());

fn failed(msg: &'static core::ffi::CStr) -> *mut c_void {
    ERRORS.lock().insert(super::__yarix_errno() as usize, msg);
    core::ptr::null_mut()
}

fn lookup(libs: &[Library], addr: usize, name: &str) -> Option<usize> {
    let mut queue = alloc::vec![addr];
    let mut i = 0;
    while i < queue.len() {
        let lib = libs.iter().find(|l| l.map.addr() == queue[i])?;
        if let Some(v) = lib.symbols.get(name) {
            return Some(*v);
        }
        for &d in &lib.deps {
            if !queue.contains(&d) {
                queue.push(d)
            }
        }
        i += 1;
    }
    None
}
fn close(libs: &mut Vec<Library>, addr: usize, explicit: bool) -> Option<()> {
    let i = libs.iter().position(|l| l.map.addr() == addr)?;
    if explicit
        && libs[i].refs
            <= libs
                .iter()
                .map(|l| l.deps.iter().filter(|&&d| d == addr).count())
                .sum()
    {
        return None;
    }
    libs[i].refs -= 1;
    if libs[i].refs == 0 {
        for d in libs.swap_remove(i).deps {
            close(libs, d, false)?;
        }
    }
    Some(())
}

fn load(libs: &mut Vec<Library>, name: &str, stack: &mut Vec<String>) -> Option<usize> {
    if let Some(l) = libs.iter_mut().find(|l| l.name == name) {
        l.refs = l.refs.checked_add(1)?;
        return Some(l.map.addr());
    }
    if stack.len() + libs.len() >= 12 || stack.iter().any(|n| n == name) || !dso::valid(name) {
        return None;
    }
    stack.push(name.into());
    let mut deps = Vec::new();
    let result = (|| {
        let disk;
        let packages_guard;
        let (code, len) = {
            let mut packages = PACKAGES.lock();
            for i in 0..process::startup_handle_count() {
                if process::startup_handle_type(i) != Some(obj::VMO)
                    || process::startup_handle_rights(i)? & rights::EXECUTE == 0
                {
                    continue;
                }
                let Some(len) = env::declared(&format!("lib{i}")) else {
                    continue;
                };
                let file = Vmo::from_handle(process::take_startup_handle(i)?);
                if len > yarixos_abi::vm::LIBRARY_MAX {
                    return None;
                }
                let m = file.map(0, len, READ).ok()?;
                // SAFETY: executable VMOs are immutable snapshots, held by file.
                let view = Image::parse(unsafe { m.as_slice() }.get(..len)?, MACHINE)?;
                packages.push((view.soname?.into(), file, len));
            }
            packages_guard = packages;
            if let Some((_, v, len)) = packages_guard.iter().find(|(n, _, _)| n == name) {
                (v, *len)
            } else {
                let f = fs::File::open(&format!("/lib/{name}")).ok()?;
                let len = f.metadata().ok()?.len() as usize;
                if len > yarixos_abi::vm::LIBRARY_MAX {
                    return None;
                }
                disk = f.vmo().ok()?;
                (&disk, len)
            }
        };
        let source = code.map(0, len, READ).ok()?;
        // SAFETY: loader sources have no writable aliases and outlive this view.
        let image = Image::parse(unsafe { source.as_slice() }.get(..len)?, MACHINE)?;
        if image.soname.is_some_and(|n| n != name) {
            return None;
        }
        // Map a private tail directly after the code. Use a separate mapping
        // for the initialized bytes so they are never simultaneously W and X.
        let v = if image.mem > 0 {
            Some(Vmo::create(image.mem).ok()?)
        } else {
            None
        };
        let (map, private) = (0..12).find_map(|i| {
            let base = yarixos_abi::vm::DSO_START + i * yarixos_abi::vm::DSO_STEP;
            let rx = code.map_fixed(base, 0, image.rx, READ | EXEC).ok()?;
            let rw = match &v {
                Some(v) => Some(
                    v.map_fixed(base + image.rw, 0, image.mem, READ | WRITE)
                        .ok()?,
                ),
                None => None,
            };
            Some((rx, rw))
        })?;
        drop(packages_guard);
        let base = map.addr();
        let symbols: BTreeMap<String, usize> =
            image.exports().map(|(n, v)| (n.into(), base + v)).collect();
        for dep in image.needed() {
            deps.push(load(libs, dep, stack)?)
        }
        if let Some(rw) = private.as_ref() {
            // SAFETY: private writable mapping, not published until relocation finishes.
            let buf = unsafe { rw.as_mut_slice() };
            buf[..image.init.len()].copy_from_slice(image.init);
            for item in image.relocations() {
                let r = item?;
                let target = match r.name {
                    Some(sym) => symbols
                        .get(sym)
                        .copied()
                        .or_else(|| deps.iter().find_map(|&d| lookup(libs, d, sym)))?,
                    None => base,
                };
                buf.get_mut(r.offset..)?
                    .get_mut(..8)?
                    .copy_from_slice(&target.wrapping_add(r.add).to_le_bytes());
            }
        }
        libs.push(Library {
            name: name.into(),
            map,
            _private: private,
            refs: 1,
            symbols,
            deps: core::mem::take(&mut deps),
        });
        Some(base)
    })();
    stack.pop();
    for d in deps {
        close(libs, d, false)?;
    }
    result
}
#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dlopen(path: *const c_char, flags: i32) -> *mut c_void {
    // SAFETY: C callers supply a terminated path valid for this call.
    let Ok(path) = (unsafe { super::paths::path(path) }) else {
        return failed(c"invalid library name");
    };
    // RTLD_LAZY permits eager resolution. Never defer a capability check.
    if !matches!(flags & !4, 1 | 2) {
        return failed(c"invalid dlopen flags");
    }
    let name = path.strip_prefix("/lib/").unwrap_or(path);
    let mut libs = LIBS.lock();
    if flags & 4 != 0 && !libs.iter().any(|lib| lib.name == name) {
        return failed(c"library is not loaded");
    }
    load(&mut libs, name, &mut Vec::new()).map_or_else(
        || failed(c"missing or incompatible native library or import"),
        |v| v as _,
    )
}
#[unsafe(no_mangle)]
unsafe extern "C" fn yarix_dlsym(handle: usize, name: *const c_char) -> *mut c_void {
    // SAFETY: C callers supply a terminated symbol name valid for this call.
    let Ok(name) = (unsafe { super::paths::path(name) }) else {
        return failed(c"invalid symbol");
    };
    lookup(&LIBS.lock(), handle, name).map_or_else(|| failed(c"symbol not found"), |v| v as _)
}
#[unsafe(no_mangle)]
extern "C" fn yarix_dlclose(handle: usize) -> i32 {
    if close(&mut LIBS.lock(), handle, true).is_none() {
        failed(c"unknown library");
        return -1;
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
