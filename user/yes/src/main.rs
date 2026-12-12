#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec::Vec;
use yarixos_rt::{
    posix::{STDOUT, Stdio},
    process,
};

yarixos_rt::entry!(main);

fn main() -> i32 {
    let Ok(mut io) = Stdio::from_startup() else {
        return 1;
    };
    let mut args = process::args().skip(1).peekable();
    args.next_if_eq(&"--");
    let words: Vec<_> = args.collect();
    let mut line = if words.is_empty() {
        "y".into()
    } else {
        words.join(" ")
    };
    line.push('\n');
    let block = line.repeat((4096 / line.len()).max(1));
    while io.write(STDOUT, block.as_bytes()).is_ok() {}
    1
}
