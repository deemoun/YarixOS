#![no_std]
#![no_main]
extern crate alloc;
#[path = "../../passwd/src/auth.rs"]
mod auth;
use auth::*;
use yarixos_rt::{abi::identity::*, fs::raw::identity, process, tty};
yarixos_rt::entry!(main);
fn run() -> Result<i32> {
    let (mut input, mut out) = streams()?;
    let args: alloc::vec::Vec<_> = process::args().skip(1).collect();
    let (name, command) = match args.as_slice() {
        [] => ("root", None),
        [s] => (*s, None),
        ["-c", c] => ("root", Some(*c)),
        [s, "-c", c] => (*s, Some(*c)),
        _ => return Err("usage: su [USER] [-c COMMAND]"),
    };
    let catalog = yarixos_rt::accounts::Catalog::load();
    let target = catalog.id(name, false).ok_or("unknown account")?;
    let user = catalog.name(target, false).ok_or("unknown account")?;
    let me = uid()?;
    if me != 0 && target != me && target != 65534 {
        verify(&mut input, &mut out, &get(target)?)?
    }
    if yarixos_rt::accounts::Catalog::load().name(target, false) != Some(user) {
        return Err("account removed");
    }
    identity(SWITCH, target as _, 0).map_err(|_| "switch denied")?;
    let mut cmd = process::Command::new("/bin/sh")
        .env_clear()
        .current_dir(&catalog.home(target))
        .env("HOME", &catalog.home(target))
        .env("USER", user)
        .env("PATH", "/bin")
        .env("HISTFILE", "")
        .handle(input.into_handle())
        .handle(out.into_handle());
    if let Some(c) = command {
        cmd = cmd.arg("-c").arg(c)
    }
    if let Some(t) = tty::Control::from_startup() {
        cmd = cmd.handle(t.into_handle())
    }
    if let Some(e) = process::take_stderr() {
        cmd = cmd.stderr(e)
    }
    cmd.spawn()
        .and_then(|p| p.wait())
        .map(|v| v as i32)
        .map_err(|_| "shell failed")
}
fn main() -> i32 {
    match run() {
        Ok(v) => v,
        Err(e) => {
            yarixos_rt::println!("su: {e}");
            1
        }
    }
}
