#![no_std]
#![no_main]
extern crate alloc;
use yarixos_rt::{abi::identity::*, fs::raw::identity, process, tty};
yarixos_rt::entry!(main);
fn run() -> Option<i32> {
    let args: alloc::vec::Vec<_> = process::args().skip(1).collect();
    let old = identity(NICE, KEEP, 0).ok()?;
    let (increment, command) = match args.as_slice() {
        [] => {
            let mut io = yarixos_rt::cli::Io::take();
            use core::fmt::Write;
            let _ = writeln!(io.out, "{old}");
            return Some(0);
        }
        ["-n", n, rest @ ..] if !rest.is_empty() => (n.parse::<u64>().ok()?, rest),
        ["-n", ..] => return None,
        other => (10, other),
    };
    identity(NICE, old.checked_add(increment)?.min(19), 0).ok()?;
    let mut cmd = process::Command::new("/bin/sh")
        .arg("-c")
        .arg("\"$@\"")
        .arg("nice")
        .args(command.iter().copied())
        .handle(process::take_startup_handle(0)?)
        .handle(process::take_startup_handle(1)?);
    if let Some(t) = tty::Control::from_startup() {
        cmd = cmd.handle(t.into_handle())
    }
    if let Some(e) = process::take_stderr() {
        cmd = cmd.stderr(e)
    }
    Some(cmd.spawn().ok()?.wait().ok()? as i32)
}
fn main() -> i32 {
    run().unwrap_or_else(|| {
        yarixos_rt::println!("usage: nice [-n N] COMMAND");
        2
    })
}
