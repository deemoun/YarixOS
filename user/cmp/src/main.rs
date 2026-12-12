#![no_std]
#![no_main]
extern crate alloc;
use alloc::{boxed::Box, vec::Vec};
use core::fmt::Write;
use yarixos_rt::{Error, Result, cli::Io, fs::File, io::Read, process};

yarixos_rt::entry!(main);

fn open(name: &str, io: &mut Io) -> Result<Box<dyn Read>> {
    if name == "-" {
        Ok(Box::new(io.input.take().ok_or(Error::BAD_HANDLE)?))
    } else {
        Ok(Box::new(File::open(name)?))
    }
}

fn main() -> i32 {
    let mut io = Io::take();
    let mut args = process::args().skip(1).peekable();
    let silent = args
        .next_if(|a| matches!(*a, "-s" | "--silent" | "--quiet"))
        .is_some();
    let literal = args.next_if_eq(&"--").is_some();
    let names: Vec<_> = args.collect();
    if names.is_empty()
        || names.len() > 2
        || (!literal && names.iter().any(|n| n.starts_with('-') && *n != "-"))
    {
        let _ = writeln!(io.err(), "usage: cmp [-s] [--] FILE [FILE]");
        return 2;
    }
    let a = names[0];
    let b = names.get(1).copied().unwrap_or("-");
    if a == "-" && b == "-" {
        return 0;
    }
    let mut compare = || -> Result<i32> {
        let mut left = open(a, &mut io)?;
        let mut right = open(b, &mut io)?;
        let (mut offset, mut line) = (0u64, 1u64);
        let (mut x, mut y) = ([0; 4096], [0; 4096]);
        let (mut xs, mut ys): (&[u8], &[u8]) = (&[], &[]);
        loop {
            if xs.is_empty() {
                let n = left.read(&mut x)?;
                xs = &x[..n];
            }
            if ys.is_empty() {
                let n = right.read(&mut y)?;
                ys = &y[..n];
            }
            let n = xs.len().min(ys.len());
            if n == 0 {
                if xs.is_empty() == ys.is_empty() {
                    return Ok(0);
                }
                if !silent {
                    let _ = writeln!(
                        io.err(),
                        "cmp: EOF on {}",
                        if xs.is_empty() { a } else { b }
                    );
                }
                return Ok(1);
            }
            for (&u, &v) in xs[..n].iter().zip(ys) {
                offset += 1;
                if u != v {
                    if !silent {
                        let _ = writeln!(io.out, "{a} {b} differ: byte {offset}, line {line}");
                    }
                    return Ok(1);
                }
                line += u64::from(u == b'\n');
            }
            xs = &xs[n..];
            ys = &ys[n..];
        }
    };
    compare().unwrap_or_else(|e| {
        if !silent {
            let _ = writeln!(io.err(), "cmp: {a}, {b}: {e}");
        }
        2
    })
}
