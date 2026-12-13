#![no_std]
#![no_main]
extern crate alloc;
mod window;
use yarixos_rt::{
    env,
    process::{self, Command},
};

yarixos_rt::entry!(main);

fn main() -> i32 {
    let mut args = process::args().skip(1).peekable();
    let python = process::args().next().is_some_and(|s| s.rsplit('/').next() == Some("python3"));
    let Some(path) = (if python { Some("/linux/bin/python3") } else { args.next() }) else {
        yarixos_rt::println!("usage: linuxrun [--window] ELF [arguments...]");
        return 2;
    };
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
        let mut search=alloc::string::String::from("PATH=/linux/bin");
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
