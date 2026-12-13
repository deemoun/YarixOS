#![no_std]
#![no_main]
mod auth;
use auth::*;
use core::fmt::Write;
use yarixos_rt::{abi::identity::*, fs::raw::identity, io::Stream, process, random};
yarixos_rt::entry!(main);
fn run(input: &mut Stream, out: &mut Stream) -> Result<()> {
    let me = uid()?;
    let mut args = process::args().skip(1);
    let target = match args.next() {
        Some(s) => yarixos_rt::accounts::Catalog::load()
            .id(s, false)
            .ok_or("unknown account")?,
        None => me,
    };
    if args.next().is_some() {
        return Err("usage: passwd [USER]");
    }
    if yarixos_rt::accounts::Catalog::load().name(target, false).is_none() {
        return Err("unknown account");
    }
    let old = get(target)?;
    if me != 0 && old != [0; 48] {
        verify(input, out, &old)?
    }
    let new = prompt(input, out, "New password: ")?;
    if new.len() < 8 {
        return Err("use at least eight bytes");
    }
    if new.as_slice() != prompt(input, out, "Repeat password: ")?.as_slice() {
        return Err("passwords differ");
    }
    let mut pair = [0; 96];
    pair[..48].copy_from_slice(&old);
    random::fill(&mut pair[48..64]).map_err(|_| "entropy unavailable")?;
    derive(&new, &mut pair[48..])?;
    identity(REPLACE, target as _, pair.as_ptr() as _).map_err(|_| "could not update password")?;
    let _ = out.write(b"password changed\n");
    Ok(())
}
fn main() -> i32 {
    let Ok((mut input, mut out)) = streams() else { return 1 };
    if let Err(e) = run(&mut input, &mut out) {
        let _ = writeln!(out, "passwd: {e}");
        return 1;
    }
    0
}
