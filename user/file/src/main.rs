#![no_std]
#![no_main]

extern crate alloc;
mod workflow;

use core::fmt::Write;
use yarixos_rt::{Result, cli::Io, fs, process};

yarixos_rt::entry!(main);

type Kind = (&'static str, &'static str);
const USAGE: &str = "usage: file [-b] [--mime-type] [--] FILE...\n       file --run [--] PATH\n";

fn identify(file: &fs::File) -> Result<Kind> {
    if file.metadata()?.is_dir() {
        return Ok(("directory", "inode/directory"));
    }
    // One extra byte distinguishes a complete file from a truncated text sample.
    let mut buf = [0; 4097];
    let mut len = 0;
    while len < buf.len() {
        let n = file.read_at(&mut buf[len..], len as u64)?;
        if n == 0 {
            break;
        }
        len += n;
    }
    let bytes = &buf[..len.min(4096)];
    if bytes.is_empty() {
        return Ok(("empty", "inode/x-empty"));
    }
    for (magic, kind) in [
        (&b"\x7fELF"[..], ("ELF binary", "application/x-elf")),
        (b"\x89PNG\r\n\x1a\n", ("PNG image", "image/png")),
        (b"\xff\xd8\xff", ("JPEG image", "image/jpeg")),
        (b"%PDF-", ("PDF document", "application/pdf")),
        (
            b"\x1f\x8b\x08",
            ("gzip compressed data", "application/gzip"),
        ),
        (b"PK\x03\x04", ("Zip archive", "application/zip")),
        (b"PK\x05\x06", ("Zip archive", "application/zip")),
    ] {
        if bytes.starts_with(magic) {
            return Ok(kind);
        }
    }
    let valid_text = match core::str::from_utf8(bytes) {
        Ok(_) => true,
        Err(err) => len == buf.len() && err.error_len().is_none(),
    };
    if valid_text
        && bytes
            .iter()
            .all(|&c| !c.is_ascii_control() || c.is_ascii_whitespace())
    {
        if bytes.starts_with(b"#!") {
            return Ok(("script text", "text/plain"));
        }
        return Ok((
            if bytes.is_ascii() {
                "ASCII text"
            } else {
                "UTF-8 text"
            },
            "text/plain",
        ));
    }
    Ok(("data", "application/octet-stream"))
}

fn main() -> i32 {
    let mut args = process::args().skip(1).peekable();
    if args.next_if_eq(&"--handle").is_some() {
        return workflow::worker(args.next().unwrap_or(""));
    }
    let mut io = Io::take();
    if args.next_if_eq(&"--run").is_some() {
        args.next_if_eq(&"--");
        if let Some(path) = args.next()
            && args.next().is_none()
        {
            return workflow::run(path, &mut io);
        }
        let _ = io.err().write_str(USAGE);
        return 2;
    }
    let mut brief = false;
    let mut mime = false;
    while let Some(&arg) = args.peek() {
        match arg {
            "-b" => brief = true,
            "--mime-type" => mime = true,
            "--" => {
                args.next();
                break;
            }
            "--help" => {
                let _ = io.out.write_str(USAGE);
                return 0;
            }
            s if s.starts_with('-') => {
                let _ = io.err().write_str(USAGE);
                return 2;
            }
            _ => break,
        }
        args.next();
    }
    if args.peek().is_none() {
        let _ = io.err().write_str(USAGE);
        return 2;
    }
    let mut status = 0;
    for path in args {
        match fs::File::open(path).and_then(|f| identify(&f)) {
            Ok((description, media_type)) => {
                if !brief {
                    let _ = write!(io.out, "{path}: ");
                }
                let _ = writeln!(io.out, "{}", if mime { media_type } else { description });
            }
            Err(e) => {
                let _ = writeln!(io.err(), "file: {path}: {e}");
                status = 1;
            }
        }
    }
    status
}
