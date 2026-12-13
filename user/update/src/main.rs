//! Inspect a signed module against the immutable image's release public key.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec::Vec;
use core::fmt::Write;
use yarixos_crypto::ed25519::VerifyingKey;
use yarixos_rt::{cli::Io, fs::File};
use yarix_update::{Arch, MAX_PAYLOAD, OVERHEAD};
yarixos_rt::entry!(main);

fn bounded(path: &str, max: usize) -> Result<Vec<u8>, &'static str> {
    let file = File::open(path).map_err(|_| "cannot open file")?;
    let len = file.metadata().map_err(|_| "cannot stat file")?.len();
    if len > max as u64 {
        return Err("file exceeds size limit");
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len as usize)
        .map_err(|_| "out of memory")?;
    bytes.resize(len as usize, 0);
    file.read_exact(&mut bytes).map_err(|_| "short read")?;
    Ok(bytes)
}
mod fetch;
mod ota;
mod store;
fn release_key() -> Result<VerifyingKey, &'static str> {
    let raw = bounded("/etc/update.pub", 32).map_err(|_| "release public key unavailable")?;
    let key = VerifyingKey::from_bytes(
        raw.as_slice()
            .try_into()
            .map_err(|_| "invalid release key")?,
    )
    .map_err(|_| "invalid release key")?;
    Ok(key)
}
fn target_arch() -> Arch {
    if cfg!(target_arch = "x86_64") {
        Arch::X86_64
    } else {
        Arch::Aarch64
    }
}
fn verified(bytes: &[u8]) -> Result<yarix_update::Package<'_>, &'static str> {
    yarix_update::verify(bytes, target_arch(), &release_key()?)
        .map_err(|_| "package verification failed")
}
fn run(io: &mut Io, args: &[&str]) -> Result<(), &'static str> {
    match args {
        ["list"] => store::list(io),
        ["status", name] => store::status(io, name),
        ["rollback", name] => store::rollback(name),
        [cmd @ ("install" | "verify"), path] => {
            let bytes = bounded(&yarixos_rt::env::absolute(path), MAX_PAYLOAD + OVERHEAD)?;
            let p = verified(&bytes)?;
            if *cmd == "install" {
                store::install(&p, &bytes)?;
            }
            let _ = writeln!(io.out, "{} {}", p.name, p.version);
            Ok(())
        }
        [cmd @ ("check" | "apply"), url] => ota::download(io, url, *cmd == "apply"),
        _ => Err(
            "usage: update list | status NAME | verify PACKAGE | install PACKAGE | rollback NAME | check HTTPS_URL | apply HTTPS_URL",
        ),
    }
}
fn main() -> i32 {
    let mut io = Io::take();
    let args: Vec<_> = yarixos_rt::process::args().skip(1).collect();
    if let Err(e) = run(&mut io, &args) {
        let _ = writeln!(io.err(), "update: {e}");
        1
    } else {
        0
    }
}
