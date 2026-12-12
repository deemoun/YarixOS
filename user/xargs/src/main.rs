//! Run a command for batches of input arguments. The fixed shell program
//! dispatches builtins and PATH scripts with positional parameters.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{string::String, vec::Vec};
use yarixos_rt::{
    Error, Handle,
    abi::rights,
    channel::Channel,
    io::Stream,
    process::{self, Command},
};

yarixos_rt::entry!(main);

struct Runner {
    command: Vec<&'static str>,
    out: Handle,
    err: Option<Handle>,
    status: i32,
}

impl Runner {
    fn invoke(&mut self, items: &[String]) -> Result<(), i32> {
        let spawn = || {
            let (input, peer) = Channel::create()?;
            drop(peer);
            let mut cmd = Command::new("/bin/sh")
                .args(["-c", "command \"$@\"", "xargs"])
                .args(self.command.iter().copied())
                .args(items.iter().map(String::as_str))
                .handle(input.into_handle())
                .handle(self.out.duplicate(rights::SAME)?);
            if let Some(err) = &self.err {
                cmd = cmd.stderr(err.duplicate(rights::SAME)?);
            }
            cmd.spawn()
        };
        match spawn() {
            Err(Error::TOO_BIG) if items.len() > 1 => {
                let (a, b) = items.split_at(items.len() / 2);
                self.invoke(a)?;
                self.invoke(b)
            }
            Err(_) => Err(1),
            Ok(child) => match child.wait() {
                Ok(0) => Ok(()),
                Ok(255) => Err(124),
                Ok(126) => Err(126),
                Ok(127) => Err(127),
                Ok(n) if n < 0 => Err(125),
                Ok(_) => {
                    self.status = 123;
                    Ok(())
                }
                Err(_) => Err(1),
            },
        }
    }
}

fn run(out: Handle, err: Option<Handle>) -> Result<i32, (i32, &'static str)> {
    let mut args = process::args().skip(1).peekable();
    let (mut nul, mut skip_empty, mut max) = (false, false, usize::MAX);
    while let Some(&flag) = args.peek() {
        if flag == "--" {
            args.next();
            break;
        }
        if !flag.starts_with('-') || flag == "-" {
            break;
        }
        args.next();
        let mut flags = flag[1..].chars();
        while let Some(c) = flags.next() {
            match c {
                '0' => nul = true,
                'r' => skip_empty = true,
                'n' => {
                    let v = if flags.as_str().is_empty() {
                        args.next()
                    } else {
                        Some(flags.as_str())
                    };
                    max = v
                        .and_then(|v| v.parse().ok())
                        .filter(|&n| n > 0)
                        .ok_or((1, "invalid -n count"))?;
                    break;
                }
                _ => return Err((1, "usage: xargs [-0r] [-n N] [--] [COMMAND [ARG...]]")),
            }
        }
    }
    let mut command: Vec<_> = args.collect();
    if command.is_empty() {
        command.push("echo");
    }
    let input = process::take_startup_handle(0).ok_or((1, "missing stdin"))?;
    let mut input = Stream::new(input).map_err(|_| (1, "invalid stdin"))?;
    let mut runner = Runner {
        command,
        out,
        err,
        status: 0,
    };
    let mut buf = [0; 2048];
    let mut word = Vec::new();
    let mut batch = Vec::new();
    let (mut quote, mut escape, mut started, mut ran, mut bytes) = (0, false, false, false, 0);
    loop {
        let n = input.read(&mut buf).map_err(|_| (1, "input read failed"))?;
        for byte in buf[..n]
            .iter()
            .copied()
            .map(Some)
            .chain((n == 0).then_some(None))
        {
            let delimiter = match byte {
                None if quote != 0 || escape => return Err((1, "unfinished quote or escape")),
                None => true,
                Some(0) if nul => {
                    started = true;
                    true
                }
                Some(0) => return Err((1, "NUL in input (use -0)")),
                Some(b) if nul => {
                    word.push(b);
                    started = true;
                    false
                }
                Some(b) if escape => {
                    escape = false;
                    word.push(b);
                    false
                }
                Some(b) if quote != 0 => {
                    if b == quote {
                        quote = 0;
                    } else {
                        word.push(b);
                    }
                    false
                }
                Some(b @ (b'\'' | b'"')) => {
                    quote = b;
                    started = true;
                    false
                }
                Some(b'\\') => {
                    escape = true;
                    started = true;
                    false
                }
                Some(b' ' | b'\t' | b'\n') => true,
                Some(b) => {
                    word.push(b);
                    started = true;
                    false
                }
            };
            if word.len() > process::ARGS_ROOM {
                return Err((1, "argument too long"));
            }
            if delimiter && started {
                bytes += word.len() + 1;
                batch.push(
                    String::from_utf8(core::mem::take(&mut word))
                        .map_err(|_| (1, "argument is not UTF-8"))?,
                );
                started = false;
            }
            if batch.len() >= max || bytes >= process::ARGS_ROOM / 2 {
                runner.invoke(&batch).map_err(|c| (c, "command failed"))?;
                ran = true;
                batch.clear();
                bytes = 0;
            }
        }
        if n == 0 {
            break;
        }
    }
    if !batch.is_empty() || (!ran && !skip_empty) {
        runner.invoke(&batch).map_err(|c| (c, "command failed"))?;
    }
    Ok(runner.status)
}

fn main() -> i32 {
    let Some(out) = process::take_startup_handle(1) else {
        return 1;
    };
    let err = process::take_stderr();
    let diag = err
        .as_ref()
        .unwrap_or(&out)
        .duplicate(rights::SAME)
        .and_then(Stream::new);
    match run(out, err) {
        Ok(code) => code,
        Err((code, message)) => {
            if let Ok(mut stream) = diag {
                let _ = stream.write(alloc::format!("xargs: {message}\n").as_bytes());
            }
            code
        }
    }
}
