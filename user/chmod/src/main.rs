//! Change the permission bits on guest files and directories.
#![no_std]
#![no_main]

use core::fmt::Write;
use yarixos_rt::{cli::Io, fs, process};

yarixos_rt::entry!(main);

const HELP: &str = "usage: chmod MODE FILE...\n  chmod +x program   chmod u+x program   chmod 755 program\n  MODE is octal or comma-separated [ugoa][+-=][rwx] changes, +t or g+s on directories\n";

fn apply(spec: &str, mut mode: u32) -> Option<u32> {
    if spec.as_bytes().first()?.is_ascii_digit() {
        if spec.len() > 4 || !spec.bytes().all(|c| matches!(c, b'0'..=b'7')) {
            return None;
        }
        return u32::from_str_radix(spec, 8).ok().filter(|m| *m <= 0o3777);
    }
    for clause in spec.split(',') {
        let mut who = 0;
        let mut chars = clause.bytes();
        let op = loop {
            match chars.next()? {
                b'u' => who |= 0o700,
                b'g' => who |= 0o070,
                b'o' => who |= 0o007,
                b'a' => who |= 0o777,
                op @ (b'+' | b'-' | b'=') => break op,
                _ => return None,
            }
        };
        if who == 0 {
            who = 0o777;
        }
        if chars.len() == 0 && op != b'=' {
            return None;
        }
        let mut bits = 0;
        for c in chars {
            bits |= match c {
                b't' if who & 7 != 0 => {
                    who |= 0o1000;
                    0o1000
                }
                b's' if who == 0o070 => {
                    who |= 0o2000;
                    0o2000
                }
                b'r' => 0o444,
                b'w' => 0o222,
                b'x' => 0o111,
                _ => return None,
            };
        }
        bits &= who;
        mode = match op {
            b'+' => mode | bits,
            b'-' => mode & !bits,
            _ => (mode & !who) | bits,
        };
    }
    Some(mode)
}

fn main() -> i32 {
    let mut io = Io::take();
    let mut args = process::args().skip(1).peekable();
    if args.peek() == Some(&"--help") {
        let _ = io.out.write_str(HELP);
        return 0;
    }
    if args.peek() == Some(&"--") {
        args.next();
    }
    let spec = args.next().unwrap_or("");
    if args.peek() == Some(&"--") {
        args.next();
    }
    if args.peek().is_none() || apply(spec, 0).is_none() {
        let _ = io.err().write_str(HELP);
        return 2;
    }
    let mut status = 0;
    for path in args {
        let result = fs::metadata(path).and_then(|m| {
            let mode = apply(spec, m.mode & 0o3777).ok_or(yarixos_rt::Error::INVALID)?;
            fs::chmod(path, mode)
        });
        if let Err(e) = result {
            let _ = writeln!(io.err(), "chmod: {path}: {e}");
            status = 1;
        }
    }
    status
}
