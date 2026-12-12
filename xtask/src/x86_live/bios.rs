//! Flatten the linked PE at its preferred address for the BIOS loader.
use std::{fs, path::Path, process::Command};
pub(super) fn install(
    disk: &mut [u8],
    app: &[u8],
    dest: &Path,
    native: bool,
    offset: usize,
    capacity: usize,
) -> Result<(), String> {
    let word = |i: usize| u16::from_le_bytes(app[i..i + 2].try_into().unwrap()) as usize;
    let dword = |i: usize| u32::from_le_bytes(app[i..i + 4].try_into().unwrap()) as usize;
    let pe = dword(60);
    let size = dword(pe + 80);
    let entry = dword(pe + 40);
    if size > capacity || entry >= size || dword(pe + 48) != 0x1000000 || dword(pe + 52) != 0 {
        return Err("unexpected BIOS PE layout".into());
    }
    let flat = &mut disk[offset..offset + capacity];
    let headers = dword(pe + 84);
    flat[..headers].copy_from_slice(&app[..headers]);
    for n in 0..word(pe + 6) {
        let h = pe + 24 + word(pe + 20) + 40 * n;
        let (va, len, off) = (dword(h + 12), dword(h + 16), dword(h + 20));
        flat[va..va + len].copy_from_slice(&app[off..off + len]);
    }
    let obj = dest.join("bios.o");
    let bin = dest.join("bios.bin");
    let run = |cmd: &mut Command| {
        cmd.status()
            .map_err(|e| format!("{cmd:?}: {e}"))
            .and_then(|s| {
                if s.success() {
                    Ok(())
                } else {
                    Err(format!("{cmd:?} failed"))
                }
            })
    };
    run(Command::new("clang")
        .args([
            "-target",
            "x86_64-none-elf",
            "-c",
            "boot/x86-live/bios.S",
        ])
        .arg(format!("-DNATIVE={}", u8::from(native)))
        .arg(format!("-DPAYLOAD={}", offset / 512))
        .arg(format!("-DENTRY={}", 0x1000000 + entry))
        .arg(format!("-DCHUNKS={}", size.div_ceil(32768)))
        .arg("-o")
        .arg(&obj))?;
    let lib = Command::new("rustc")
        .args(["--print", "target-libdir"])
        .output()
        .map_err(|e| e.to_string())?;
    let linker = Path::new(String::from_utf8_lossy(&lib.stdout).trim())
        .parent()
        .unwrap()
        .join("bin/rust-lld");
    run(Command::new(linker)
        .args([
            "-flavor",
            "gnu",
            "--image-base=0",
            "--oformat",
            "binary",
            "-Ttext=0x7c00",
        ])
        .arg(obj)
        .arg("-o")
        .arg(&bin))?;
    let data = fs::read(bin).map_err(|e| e.to_string())?;
    assert!(data.len() <= 3072);
    disk[..440].copy_from_slice(&data[..440]);
    disk[65536..65536 + data.len() - 1024].copy_from_slice(&data[1024..]);
    Ok(())
}
