//! Inspect ELF metadata without executing the inspected file.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, string::String};
use core::fmt::Write;
use yarixos_rt::{abi::dso, cli, fs, process};
yarixos_rt::entry!(main);
fn value(b: &[u8], pos: usize) -> Option<usize> {
    Some(usize::from_le_bytes(
        b.get(pos..)?.get(..8)?.try_into().ok()?,
    ))
}
fn inspect(path: &str) -> Option<String> {
    let f = fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len() as usize;
    if size > 64 << 20 {
        return None;
    }
    let mut header = [0; 64];
    f.read_exact(&mut header).ok()?;
    let machine = if cfg!(target_arch = "aarch64") {
        183
    } else {
        62
    };
    if &header[..7] != b"\x7fELF\x02\x01\x01" || header[18..20] != [machine, 0] {
        return None;
    }
    let mut out = String::new();
    if header[16..18] == [3, 0] {
        if size > yarixos_rt::abi::vm::LIBRARY_MAX {
            return None;
        }
        let data = fs::read(path).ok()?;
        let view = dso::Image::parse(&data, machine)?;
        if let Some(soname) = view.soname {
            writeln!(out, "SONAME {soname}").ok()?
        }
        for dep in view.needed() {
            let file = format!("/lib/{dep}");
            writeln!(
                out,
                "{dep} => {}",
                if fs::metadata(&file).is_ok() {
                    &file
                } else {
                    "not in /lib (check ypkg libs)"
                }
            )
            .ok()?;
        }
    } else {
        if header[16..18] != [2, 0] || header[54..56] != [56, 0] {
            return None;
        }
        let mut scratch = [0; 4096];
        let imports = yarix_update::imports::startup(
            &header,
            |pos, buf| f.read_at(buf, pos as u64).ok() == Some(buf.len()),
            &mut scratch,
        )
        .ok()?;
        for row in imports.lines() {
            let (name, symbols) = row.split_once(' ')?;
            writeln!(out, "{name} (startup) {symbols}").ok()?;
        }
        let count = u16::from_le_bytes([header[56], header[57]]);
        if count > 128 {
            return None;
        }
        f.seek(fs::SeekFrom::Start(value(&header, 32)? as u64))
            .ok()?;
        for _ in 0..count {
            let mut ph = [0; 56];
            f.read_exact(&mut ph).ok()?;
            if ph[..4] == 0x6f595202u32.to_le_bytes() {
                let mut id = [0; 64];
                f.seek(fs::SeekFrom::Start(value(&ph, 8)?.checked_add(16)? as u64))
                    .ok()?;
                f.read_exact(&mut id).ok()?;
                let name =
                    core::str::from_utf8(&id[..id[..32].iter().position(|&b| b == 0)?]).ok()?;
                if !dso::valid(name) {
                    return None;
                }
                write!(out, "{name} => /lib/{name} (fixed build ").ok()?;
                for b in &id[32..40] {
                    write!(out, "{b:02x}").ok()?
                }
                out.push_str(")\n");
                break;
            }
        }
        if out.is_empty() {
            out.push_str("No startup library recorded. Check ypkg libs for runtime dependencies.\n")
        }
    }
    Some(out)
}
fn main() -> i32 {
    let mut io = cli::Io::take();
    match process::args().nth(1).and_then(inspect) {
        Some(s) => {
            let _ = write!(io.out, "{s}");
            0
        }
        None => {
            let _ = writeln!(io.out, "ldd: expected a readable native ELF path");
            1
        }
    }
}
