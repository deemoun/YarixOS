#![no_std]
#![no_main]
extern crate alloc;
mod window;
use yarixos_rt::{
    env,
    process::{self, Command},
};

yarixos_rt::entry!(main);

fn report(option: &str) -> i32 {
    use core::fmt::Write;
    use yarixos_rt::{abi::info, cli, fs, sys};
    let mut io = cli::Io::take();
    if option == "--compat" {
        for row in include_str!("../../../assets/etc/linux-compat.tsv").lines() {
            let mut fields = row.splitn(3, '\t');
            if let (Some(name), Some(path), Some(notes)) = (fields.next(), fields.next(), fields.next()) {
                let state = if fs::metadata(path).is_ok() { "present" } else { "missing" };
                let _ = writeln!(io.out, "{name} [{state}] {path}  {notes}");
            }
        }
        return 0;
    }
    let mut buf = alloc::vec![0; info::LOG_CAPACITY];
    let Ok(n) = sys::sys_info(info::BOOT_LOG, buf.as_mut_ptr(), buf.len()) else {
        let _ = writeln!(io.err(), "linuxrun: cannot read system log");
        return 1;
    };
    let mut count = 0;
    let snapshot = alloc::string::String::from_utf8_lossy(&buf[..(n as usize).min(buf.len())]);
    for line in snapshot.lines().filter(|l| l.contains("linuxrun pid=")
        && (l.contains(" error errno=38 ") || l.contains(" error errno=13 "))) {
        let _ = writeln!(io.out, "{line}");
        count += 1;
    }
    let _ = writeln!(io.out, "{count} recent unsupported or denied calls");
    0
}

fn main() -> i32 {
    let mut args = process::args().skip(1).peekable();
    let python = process::args().next().is_some_and(|s| s.rsplit('/').next() == Some("python3"));
    let Some(path) = (if python { Some("/linux/bin/python3") } else { args.next() }) else {
        yarixos_rt::println!("usage: linuxrun [--window] ELF [arguments...] | --compat | --missing");
        return 2;
    };
    if matches!(path, "--compat" | "--missing") {
        return report(path);
    }
    if path == "--window" {
        let Some(path) = args.next() else { return 2 };
        return match window::run(&env::absolute(path), args) {
            Ok(code) => code,
            Err(e) => { yarixos_rt::println!("linuxrun: {path}: {e}"); 1 }
        };
    }
    let path = env::absolute(path);
    let mut command = if python {
        Command::new("/linux/bin/python3").linux().argv0("/linux/bin/python3").arg("-B").args(args)
    } else if (path.as_ref() == "/linux/bin/busybox" && args.peek() == Some(&"sh")) || path.as_ref() == "/linux/bin/sh" {
        // Keep Linux executable search separate from the native shell's PATH.
        let mut search = alloc::format!("PATH={}", env::var("LINUX_PATH")
            .unwrap_or_else(|| alloc::string::String::from("/linux/bin")));
        if let Ok(entries)=yarixos_rt::fs::read_dir(yarixos_rt::bundle::INSTALLED) {
            let mut dirs=alloc::vec::Vec::new();
            for entry in entries.flatten().filter(|e| e.is_dir() && e.name.ends_with(".app")) {
                let dir=alloc::format!("{}/{}/commands",yarixos_rt::bundle::INSTALLED,entry.name);
                if !dir.contains(':') && yarixos_rt::fs::metadata(&dir).is_ok_and(|m|m.is_dir()) {dirs.push(dir);}
            }
            dirs.sort();
            for dir in dirs {search.push(':'); search.push_str(&dir);}
        }
        Command::new("/linux/bin/env").linux().arg(&search).arg(&path).args(args)
    } else {
        Command::new(&path).linux().args(args)
    };
    let mut stderr = process::take_stderr();
    let control = yarixos_rt::tty::Control::from_startup();
    for index in 0..2 {
        let Some(stream) = process::take_startup_handle(index) else {
            break;
        };
        if index == 1 && stderr.is_none() {
            stderr = stream.duplicate(yarixos_rt::abi::rights::SAME).ok();
        }
        command = command.handle(stream);
    }
    if let Some(stderr) = stderr {
        command = command.handle(stderr);
        if let Some(control) = control {
            command = command.handle(control.into_handle());
        }
    }
    match command.spawn().and_then(|child| child.wait()) {
        Ok(code) => code as i32,
        Err(e) => {
            yarixos_rt::println!("linuxrun: {path}: {e:?}");
            1
        }
    }
}
