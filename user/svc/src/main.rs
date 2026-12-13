#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, vec::Vec};
use core::fmt::Write;
use yarixos_rt::{
    channel::Channel,
    env, fs, process, services,
    time::{self, Duration},
};
yarixos_rt::entry!(main);

fn main() -> i32 {
    let a: Vec<_> = process::args().skip(1).collect();
    if matches!(a.as_slice(), ["worker" | "report" | "stall"]) && yarixos_rt::sandbox::info(0) != 0
    {
        let Some(h) = process::take_startup_handle(0) else {
            return 2;
        };
        let ch = Channel::from_handle(h);
        if a[0] == "stall" {
            time::sleep(Duration::from_secs(60));
            return 0;
        }
        let Some(dir) = env::var("YARIX_SERVICE_DIR") else {
            return 2;
        };
        let mut stats = Vec::new();
        if a[0] == "report" {
            let _ = ch.read(&mut stats, &mut Vec::new());
        }
        let extra = core::str::from_utf8(&stats).unwrap_or("");
        loop {
            let ns = time::Instant::now().as_nanos();
            if yarixos_rt::sandbox::info(0) as u32 & yarixos_rt::abi::sandbox::WRITE != 0
                && fs::write(&format!("{dir}/latest"), format!("uptime_ns={ns}\n{extra}")).is_err()
            {
                return 1;
            }
            if a[0] == "report" {
                return 0;
            }
            if ch.write(b"alive", &mut Vec::new()).is_err() {
                return 1;
            }
            match ch.recv(
                &mut Vec::new(),
                &mut Vec::new(),
                Some(time::Instant::now() + Duration::from_secs(4)),
            ) {
                Err(yarixos_rt::Error::TIMED_OUT) => continue,
                _ => return 0,
            }
        }
    }
    let mut io = yarixos_rt::cli::Io::take();
    let cmd = if a.is_empty() {
        "list".into()
    } else {
        a.join(" ")
    };
    match services::request(&cmd) {
        Ok(text) => {
            let _ = writeln!(io.out, "{text}");
            0
        }
        Err(e) => {
            let _ = writeln!(io.out, "svc: {e}");
            1
        }
    }
}
