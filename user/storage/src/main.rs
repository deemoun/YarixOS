//! YarixFS volume-local file operations.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, vec::Vec};
use core::fmt::Write;
use yarixos_rt::{cli::Io, fs::raw::snapshot};
yarixos_rt::entry!(main);
fn main() -> i32 {
    let mut io = Io::take();
    let args: Vec<_> = yarixos_rt::process::args().skip(1).collect();
    let cmd = match args.as_slice() {
        ["trim"] => format!("storage trim"),
        [op @ ("compress" | "readlink"), path] => format!("storage {op} {path}"),
        [op @ ("link" | "symlink" | "clone"), a, b] if !a.contains('\t') => format!("storage {op} {a}\t{b}"),
        _ => {
            let _ = writeln!(
                io.err(),
                "storage clone|link|symlink SOURCE /data/dest\nstorage compress|readlink /data/file\nstorage trim"
            );
            return 2;
        }
    };
    match snapshot(&cmd) {
        Ok(v) => {
            io.out.write_bytes(&v);
            0
        }
        Err(e) => {
            let _ = writeln!(io.err(), "storage: {e}");
            1
        }
    }
}
