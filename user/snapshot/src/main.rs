//! Named YarixFS snapshots for /data.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, vec::Vec};
use core::fmt::Write;
use yarixos_rt::{
    Error,
    cli::Io,
    fs::{self, File, raw::snapshot},
};
yarixos_rt::entry!(main);

fn copy(io: &mut Io, name: &str, source: &str, dest: Option<&str>) -> Result<(), Error> {
    let mut id = 0u64;
    let mut offset = 0u64;
    let mut tmp = None;
    let result = (|| {
        loop {
            let data = snapshot(&format!("read {name} {id} {offset} {source}"))?;
            if data.len() < 10 {
                return Err(Error::IO);
            }
            if id == 0 {
                id = u64::from_le_bytes(data[..8].try_into().unwrap());
                if let Some(path) = dest {
                    let (dir, base) = path.rsplit_once('/').ok_or(Error::INVALID)?;
                    if !path.starts_with("/data/") || matches!(base, "" | "." | "..") {
                        return Err(Error::INVALID);
                    }
                    let temp = format!("{dir}/.restore-{}-{id}", yarixos_rt::start::pid());
                    if temp == path {
                        return Err(Error::INVALID);
                    }
                    let file = File::create_new(&temp)?;
                    let mode = u16::from_le_bytes([data[8], data[9]]) as u32 & 0o777;
                    tmp = Some((temp, file, mode));
                }
            }
            let chunk = &data[10..];
            if let Some((_, file, _)) = &tmp {
                file.write_all(chunk)?;
            } else {
                io.out.write_bytes(chunk);
            }
            offset += chunk.len() as u64;
            if chunk.len() < 32768 {
                break;
            }
        }
        if let Some((temp, file, mode)) = &tmp {
            fs::chmod(temp, *mode)?;
            file.sync_all()?;
            fs::rename(temp, dest.unwrap())?;
            fs::sync()?;
        }
        Ok(())
    })();
    if result.is_err()
        && let Some((temp, _, _)) = tmp
    {
        let _ = fs::remove_file(&temp);
    }
    result
}
fn run(io: &mut Io, args: &[&str]) -> Result<(), Error> {
    match args {
        ["list"] => io.out.write_bytes(&snapshot("list")?),
        [op @ ("create" | "delete" | "retain"), arg] if !arg.contains(' ') => {
            snapshot(&format!("{op} {arg}"))?;
        }
        ["cat", name, path] => copy(io, name, path, None)?,
        ["restore", name, path] => copy(io, name, path, Some(path))?,
        ["restore", name, path, to] => copy(io, name, path, Some(to))?,
        ["rollback", name, "--confirm"] => {
            snapshot(&format!("rollback {name}"))?;
            let _ = writeln!(
                io.out,
                "Rollback scheduled. Reboot normally to replace /data with {name}."
            );
        }
        _ => {
            let _ = writeln!(
                io.out,
                "snapshot list | create NAME | delete NAME | retain 1..16\nsnapshot cat NAME /data/file | restore NAME /data/file [/data/destination]\nsnapshot rollback NAME --confirm (recovery boot only, replaces /data at next normal boot)"
            );
            return Err(Error::INVALID);
        }
    }
    Ok(())
}
fn main() -> i32 {
    let mut io = Io::take();
    let args: Vec<_> = yarixos_rt::process::args().skip(1).collect();
    if let Err(e) = run(&mut io, &args) {
        let _ = writeln!(io.err(), "snapshot: {e}");
        1
    } else {
        0
    }
}
