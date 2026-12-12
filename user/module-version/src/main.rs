#![no_std]
#![no_main]
use core::fmt::Write;
yarixos_rt::entry!(main);
fn main() -> i32 {
    let mut io = yarixos_rt::cli::Io::take();
    let _ = writeln!(
        io.out,
        "module-version {}",
        option_env!("YARIX_MODULE_VERSION").unwrap_or("base")
    );
    0
}
