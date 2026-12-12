//! A headless handler gets the classified file and a separate readiness channel.
use alloc::{vec, vec::Vec};
use core::fmt::Write;
use yarixos_rt::{
    Error, Result,
    channel::Channel,
    cli::Io,
    fs::File,
    process::{self, Command},
    session::{Session, capture_session},
    time::{Duration, Instant},
};

const LIMIT: usize = 64 * 1024;

fn receive(channel: &Channel, expected: &[u8], deadline: Option<Instant>) -> Result<()> {
    let mut bytes = Vec::new();
    let mut handles = Vec::new();
    channel.recv(&mut bytes, &mut handles, deadline)?;
    if bytes != expected || !handles.is_empty() {
        return Err(Error::INVALID);
    }
    Ok(())
}

fn execute(path: &str) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let (_, mime) = super::identify(&file)?;
    let handler = match mime {
        "inode/directory" => "list",
        "text/plain" | "inode/x-empty" => "text",
        _ => "hex",
    };
    let deadline = Some(Instant::after(Duration::from_secs(10)));
    let (control, child) = Channel::create()?;
    let cmd = Command::new("/bin/file").arg("--handle").arg(handler);
    let session = Session::spawn_with(cmd, None, vec![child.into_handle(), file.into_handle()])?;
    if let Err(e) = receive(&control, b"ready", deadline)
        .and_then(|()| control.write(b"start", &mut Vec::new()))
    {
        session.kill();
        let _ = session.wait();
        return Err(e);
    }
    let cap = capture_session(session, &[], LIMIT, deadline)?;
    if cap.timed_out {
        return Err(Error::TIMED_OUT);
    }
    if cap.truncated || cap.code == 2 {
        return Err(Error::TOO_BIG);
    }
    if cap.code != 0 {
        return Err(Error::IO);
    }
    Ok(cap.output)
}

pub(super) fn run(path: &str, io: &mut Io) -> i32 {
    match execute(path) {
        Ok(bytes) => {
            io.out.write_bytes(&bytes);
            0
        }
        Err(e) => {
            let _ = writeln!(io.err(), "file --run: {path}: {e}");
            1
        }
    }
}

fn handle(mode: &str) -> Result<()> {
    let take = |i| process::take_startup_handle(i).ok_or(Error::BAD_HANDLE);
    let channel = Channel::from_handle(take(2)?);
    let file = File::from_handle(take(3)?);
    if file.metadata()?.is_dir() != (mode == "list") || !matches!(mode, "list" | "text" | "hex") {
        return Err(Error::INVALID);
    }
    let mut io = Io::take();
    channel.write(b"ready", &mut Vec::new())?;
    receive(&channel, b"start", None)?;
    match mode {
        "list" => {
            let mut total = 0;
            for entry in file.into_entries() {
                let name = entry?.name;
                total += name.len() + 1;
                if total > LIMIT {
                    return Err(Error::TOO_BIG);
                }
                let _ = writeln!(io.out, "{name}");
            }
        }
        "text" => {
            let mut buf = [0; 4096];
            let mut total = 0;
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total += n;
                if total > LIMIT {
                    return Err(Error::TOO_BIG);
                }
                io.out.write_bytes(&buf[..n]);
            }
        }
        _ => {
            let mut buf = [0; 32];
            let mut len = 0;
            while len < buf.len() {
                let n = file.read(&mut buf[len..])?;
                if n == 0 {
                    break;
                }
                len += n;
            }
            for byte in &buf[..len] {
                let _ = write!(io.out, "{byte:02x}");
            }
            let _ = writeln!(io.out);
        }
    }
    Ok(())
}

pub(super) fn worker(mode: &str) -> i32 {
    match handle(mode) {
        Ok(()) => 0,
        Err(Error::TOO_BIG) => 2,
        Err(_) => 1,
    }
}
