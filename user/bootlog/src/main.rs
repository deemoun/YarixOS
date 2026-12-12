#![no_std]
#![no_main]
extern crate alloc;
use core::fmt::Write;
use yarixos_rt::{abi::info, cli::Io, sys};
yarixos_rt::entry!(main);
fn main() -> i32 {
    let mut io = Io::take();
    let mut args = yarixos_rt::process::args().skip(1);
    let stages = match (args.next(), args.next()) {
        (None, None) => false,
        (Some("--stages"), None) => true,
        _ => {
            let _ = writeln!(io.err(), "usage: bootlog [--stages]");
            return 2;
        }
    };
    let mut bytes = alloc::vec![0u8;info::LOG_CAPACITY];
    match sys::sys_info(info::BOOT_LOG, bytes.as_mut_ptr(), bytes.len()) {
        Ok(n) => {
            let snapshot =
                alloc::string::String::from_utf8_lossy(&bytes[..(n as usize).min(bytes.len())]);
            if stages {
                let mut found = false;
                for line in snapshot.lines().filter(|line| {
                    line.split_once("] ")
                        .is_some_and(|(_, msg)| msg.starts_with("Boot stage: "))
                }) {
                    let _ = writeln!(io.out, "{line}");
                    found = true;
                }
                if !found {
                    let _ = writeln!(io.out, "No boot stages in the current log snapshot.");
                }
            } else {
                let _ = write!(io.out, "{snapshot}");
            }
            0
        }
        Err(e) => {
            let _ = writeln!(io.err(), "bootlog: {e:?}");
            1
        }
    }
}
