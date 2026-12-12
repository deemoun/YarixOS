#![no_std]
#![no_main]
use core::fmt::Write;
use yarixos_rt::{cli::Io, env, process};

yarixos_rt::entry!(main);

fn main() -> i32 {
    let mut io = Io::take();
    let mut args = process::args().skip(1).peekable();
    let nul = args.next_if_eq(&"-0").is_some();
    args.next_if_eq(&"--");
    let end = if nul { '\0' } else { '\n' };
    if args.peek().is_none() {
        for (name, value) in env::vars() {
            let _ = write!(io.out, "{name}={value}{end}");
        }
    }
    let mut status = 0;
    for name in args {
        if let Some(value) = env::var(name) {
            let _ = write!(io.out, "{value}{end}");
        } else {
            status = 1;
        }
    }
    status
}
