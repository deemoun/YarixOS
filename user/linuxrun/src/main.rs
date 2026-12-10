#![no_std]
#![no_main]
extern crate alloc;
mod window;
use vibe_rt::{
    env,
    process::{self, Command},
};

vibe_rt::entry!(main);

fn main() -> i32 {
    let mut args = process::args().skip(1);
    let Some(path) = args.next() else {
        vibe_rt::println!("usage: linuxrun [--window] ELF [arguments...]");
        return 2;
    };
    if path == "--window" {
        let Some(path) = args.next() else { return 2 };
        return match window::run(&env::absolute(path), args) {
            Ok(code) => code,
            Err(e) => { vibe_rt::println!("linuxrun: {path}: {e}"); 1 }
        };
    }
    let path = env::absolute(path);
    let mut command = Command::new(&path).linux().args(args);
    let mut stderr = process::take_stderr();
    let control = vibe_rt::tty::Control::from_startup();
    for index in 0..2 {
        let Some(stream) = process::take_startup_handle(index) else {
            break;
        };
        if index == 1 && stderr.is_none() {
            stderr = stream.duplicate(vibe_rt::abi::rights::SAME).ok();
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
            vibe_rt::println!("linuxrun: {path}: {e:?}");
            1
        }
    }
}
