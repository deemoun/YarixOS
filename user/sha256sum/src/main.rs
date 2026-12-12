#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec::Vec;
use core::fmt::Write;
use yarixos_crypto::hash::{Hash, Sha256};
use yarixos_rt::{Error, Result, cli::Io, fs::File, io::Read, process};

yarixos_rt::entry!(main);

fn digest(reader: &mut dyn Read) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buf = [0; 4096];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(hash.finalize());
        }
        hash.update(&buf[..n]);
    }
}

fn main() -> i32 {
    let mut io = Io::take();
    let mut args = process::args().skip(1).peekable();
    let literal = args.next_if_eq(&"--").is_some();
    let mut files: Vec<_> = args.collect();
    if files.is_empty() {
        files.push("-");
    }
    let mut status = 0;
    for name in files {
        if !literal && name.starts_with('-') && name != "-" {
            let _ = writeln!(io.err(), "usage: sha256sum [--] [FILE...]");
            return 2;
        }
        let result = if name == "-" {
            io.input
                .as_mut()
                .ok_or(Error::BAD_HANDLE)
                .and_then(|r| digest(r))
        } else {
            File::open(name).and_then(|mut f| digest(&mut f))
        };
        match result {
            Ok(hash) => {
                let escaped = name.contains(['\\', '\n']);
                if escaped {
                    let _ = write!(io.out, "\\");
                }
                for b in hash {
                    let _ = write!(io.out, "{b:02x}");
                }
                let _ = writeln!(
                    io.out,
                    "  {}",
                    name.replace('\\', "\\\\").replace('\n', "\\n")
                );
            }
            Err(e) => {
                let _ = writeln!(io.err(), "sha256sum: {name}: {e}");
                status = 1;
            }
        }
    }
    status
}
