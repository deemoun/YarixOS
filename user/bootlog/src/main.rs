#![no_std]
#![no_main]
extern crate alloc;
use core::fmt::Write;
use vibe_rt::{abi::info, cli::Io, sys};
vibe_rt::entry!(main);
fn main() -> i32 {
    let mut io = Io::take();
    let mut bytes = alloc::vec![0u8;info::LOG_CAPACITY];
    match sys::sys_info(info::BOOT_LOG, bytes.as_mut_ptr(), bytes.len()) {
        Ok(n) => {
            let _ = write!(
                io.out,
                "{}",
                alloc::string::String::from_utf8_lossy(&bytes[..(n as usize).min(bytes.len())])
            );
            0
        }
        Err(e) => {
            let _ = writeln!(io.err(), "bootlog: {e:?}");
            1
        }
    }
}
