#![no_std]
#![no_main]
extern crate alloc;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use eawk::{Engine, Error, Value};
use yarixos_rt::{fs, io::Stream, process};
yarixos_rt::entry!(main);

fn assignment(s: &str) -> Option<(&str, &str)> {
    let (k, v) = s.split_once('=')?;
    if k.is_empty()
        || k.as_bytes()[0].is_ascii_digit()
        || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    Some((k, v))
}

fn value(s: &str) -> Value {
    let mut decoded = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            decoded.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => decoded.push('\t'),
            Some('n') => decoded.push('\n'),
            Some('r') => decoded.push('\r'),
            Some('\\') | None => decoded.push('\\'),
            Some(other) => {
                decoded.push('\\');
                decoded.push(other);
            }
        }
    }
    Value::str(decoded).into_strnum()
}

fn run(out: Stream, err: &Stream) -> Result<(), Error> {
    let mut args = process::args().skip(1).peekable();
    let mut src = String::new();
    let mut from_file = false;
    let mut vars = Vec::new();
    while let Some(&arg) = args.peek() {
        if arg == "--" {
            args.next();
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            break;
        }
        args.next();
        let (opt, rest) = ["-F", "-v", "-f"]
            .iter()
            .find_map(|o| arg.strip_prefix(o).map(|r| (*o, r)))
            .ok_or_else(|| Error::runtime(format!("unknown option {arg}")))?;
        let v = if rest.is_empty() {
            args.next()
                .ok_or_else(|| Error::runtime(format!("{opt} requires an argument")))?
        } else {
            rest
        };
        match opt {
            "-F" => vars.push(("FS", v)),
            "-v" => {
                vars.push(assignment(v).ok_or_else(|| Error::runtime("-v requires name=value"))?)
            }
            _ => {
                src.push_str(
                    &fs::read_to_string(v).map_err(|e| Error::runtime(format!("{v}: {e}")))?,
                );
                src.push('\n');
                from_file = true;
            }
        }
    }
    if !from_file {
        src = args
            .next()
            .ok_or_else(|| {
                Error::runtime(
                    "usage: awk [-F sep] [-v name=value] [-f script | program] [file ...]",
                )
            })?
            .to_string();
    }
    let mut awk = Engine::new(&src)?;
    let input = process::take_startup_handle(0).ok_or(yarixos_rt::Error::BAD_HANDLE)?;
    let duplicate = |h: &yarixos_rt::Handle| h.duplicate(yarixos_rt::abi::rights::SAME);
    awk.set_command_streams([
        duplicate(&input)?,
        duplicate(out.handle())?,
        duplicate(err.handle())?,
    ]);
    awk.set_output(alloc::boxed::Box::new(out));
    for (k, v) in vars {
        awk.set_var(k, value(v));
    }
    for (k, v) in yarixos_rt::env::vars() {
        awk.set_elem("ENVIRON", k.as_str(), v.as_str());
    }
    let files: Vec<_> = args.collect();
    awk.set_var("ARGC", (files.len() + 1) as f64);
    awk.set_elem("ARGV", 0.0, "awk");
    let mut any_file = false;
    for (i, &f) in files.iter().enumerate() {
        awk.set_elem("ARGV", (i + 1) as f64, f);
        if let Some((k, v)) = assignment(f) {
            awk.add_assignment(k, value(v))?;
            continue;
        }
        any_file = true;
        if f == "-" {
            awk.add_stdin_stream(Stream::new(duplicate(&input)?)?);
        } else {
            awk.add_file(f)?;
        }
    }
    if !any_file {
        awk.add_stdin_stream(Stream::new(duplicate(&input)?)?);
    }
    awk.run()
}
fn main() -> i32 {
    let Some(h) = process::take_startup_handle(1) else {
        return 2;
    };
    let err = process::take_stderr()
        .or_else(|| h.duplicate(yarixos_rt::abi::rights::SAME).ok())
        .and_then(|h| Stream::new(h).ok());
    let Ok(out) = Stream::new(h) else { return 2 };
    let Some(mut err) = err else { return 2 };
    match run(out, &err) {
        Ok(()) => 0,
        Err(e) => {
            if let Some(n) = e.exit_status() {
                return n & 255;
            }
            let _ = err.write(format!("awk: {e}\n").as_bytes());
            2
        }
    }
}
