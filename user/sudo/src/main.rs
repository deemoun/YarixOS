#![no_std]
#![no_main]
extern crate alloc;
#[path = "../../passwd/src/auth.rs"]
mod auth;
use auth::*;
use yarixos_rt::{abi::identity::*, accounts::Catalog, fs::raw::identity, process, tty};
yarixos_rt::entry!(main);
fn run() -> Result<i32> {
    let (mut input, mut out) = streams()?;
    let args: alloc::vec::Vec<_> = process::args().skip(1).collect();
    if args.is_empty() {
        return Err("usage: sudo COMMAND [ARG ...]");
    }
    let me = uid()?;
    if me != 0 {
        if !Catalog::load().sudo(me) {
            return Err("not in sudoers");
        }
        verify(&mut input, &mut out, &get(me)?)?;
        if !Catalog::load().sudo(me) {
            return Err("authorization removed");
        }
    }
    identity(SWITCH, 0, 0).map_err(|_| "switch denied")?;
    let mut cmd = process::Command::new("/bin/sh")
        .env_clear()
        .env("HOME", "/")
        .env("USER", "root")
        .env("PATH", "/bin")
        .env("HISTFILE", "")
        .arg("-c")
        .arg("\"$@\"")
        .arg("sudo")
        .args(args)
        .handle(input.into_handle())
        .handle(out.into_handle());
    if let Some(t) = tty::Control::from_startup() {
        cmd = cmd.handle(t.into_handle())
    }
    if let Some(e) = process::take_stderr() {
        cmd = cmd.stderr(e)
    }
    cmd.spawn()
        .and_then(|p| p.wait())
        .map(|n| n as i32)
        .map_err(|_| "command failed")
}
fn main() -> i32 {
    match run() {
        Ok(code) => code,
        Err(e) => {
            yarixos_rt::println!("sudo: {e}");
            1
        }
    }
}
