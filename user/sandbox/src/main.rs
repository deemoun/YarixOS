#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec::Vec;
use core::fmt::Write;
use yarixos_rt::{
    abi::{self, sandbox::*},
    cli, fs,
    process::{self, Command},
    sandbox::{self, info},
    sys,
};
yarixos_rt::entry!(main);

fn child(cmd: Command<'_>) -> Option<i32> {
    let mut cmd = cmd
        .handle(process::take_startup_handle(0)?)
        .handle(process::take_startup_handle(1)?);
    if let Some(err) = process::take_stderr() {
        cmd = cmd.stderr(err)
    }
    Some(cmd.spawn().ok()?.wait().ok()? as i32)
}
fn run() -> Option<i32> {
    let args: Vec<_> = process::args().skip(1).collect();
    match args.as_slice() {
        ["run", spec, path, rest @ ..] if path.starts_with('/') => {
            let bits = match *spec {
                "strict" => sandbox::parse("none off off 16 10")?,
                "desktop" => sandbox::parse("none off on 64 0")?,
                "read" => sandbox::parse("ro off off 32 30")?,
                "network" => sandbox::parse("none on off 32 30")?,
                "app" => sandbox::default_for(path)?,
                _ => sandbox::parse(spec)?,
            };
            child(Command::new(path).args(rest.iter().copied()).sandbox(bits))
        }
        ["test"] => child(
            Command::new("/bin/sandbox")
                .arg("probe")
                .sandbox(ENABLE | (8 << 8) | (5 << 16)),
        ),
        ["cpu-test"] => {
            let code = Command::new("/bin/sandbox")
                .arg("work")
                .sandbox(ENABLE | (8 << 8) | (1 << 16))
                .spawn()
                .ok()?
                .wait()
                .ok()?;
            let _ = writeln!(cli::Io::take().out, "CPU exit={code}");
            Some(i32::from(code != CPU_EXIT))
        }
        ["work"] if info(0) >> 16 == 1 => {
            let mut x = 1u64;
            for _ in 0..u64::MAX {
                x = core::hint::black_box(x.wrapping_mul(137));
            }
            Some(1)
        }
        ["bench"] => {
            let stdin = process::take_startup_handle(0)?;
            let stdout = process::take_startup_handle(1)?;
            for restricted in [false, true] {
                let mut cmd = Command::new("/bin/sandbox")
                    .arg("sample")
                    .handle(stdin.duplicate(abi::rights::SAME).ok()?)
                    .handle(stdout.duplicate(abi::rights::SAME).ok()?);
                if restricted {
                    cmd = cmd.sandbox(ENABLE | (16 << 8))
                }
                if cmd.spawn().ok()?.wait().ok()? != 0 {
                    return Some(1);
                }
            }
            Some(0)
        }
        other => {
            let mut io = cli::Io::take();
            match other {
                ["sample"] => {
                    let start = sys::clock_get();
                    for _ in 0..100_000 {
                        core::hint::black_box(fs::raw::identity(abi::identity::UID, 0, 0).ok()?);
                    }
                    let elapsed = sys::clock_get() - start;
                    let _ = writeln!(
                        io.out,
                        "{} 100000 uid calls: {elapsed} ns",
                        if info(0) == 0 { "baseline" } else { "sandbox" }
                    );
                }
                ["profiles"] => {
                    let _ = write!(io.out, "{}", sandbox::MANIFEST);
                }
                ["threads-test"] if info(0) & EXTENDED as i64 != 0 => {
                    let worker = yarixos_rt::thread::spawn(|| 42u32).and_then(|t| t.join());
                    let _ = writeln!(io.out, "worker={}", worker.unwrap_or(0));
                }
                ["storage-test"] if info(0) & EXTENDED as i64 != 0 => {
                    let dir = yarixos_rt::env::var("YARIX_APP_DIR")?;
                    let file = alloc::format!("{dir}/probe");
                    let write = fs::write(&file, b"private-ok").is_ok();
                    let read = fs::read(&file).is_ok();
                    let outside = fs::read("/data/outside-test").is_ok();
                    let _ = writeln!(io.out, "write={write} read={read} outside={outside}");
                }
                ["status"] => {
                    let _ = writeln!(
                        io.out,
                        "flags={:#x} charged={} denied={} policy={} bytes",
                        info(0),
                        info(1),
                        info(2),
                        info(3)
                    );
                }
                ["service-test"] if info(0) & GUI as i64 != 0 => {
                    let ok = sys::service_connect("audio") == Err(yarixos_rt::Error::ACCESS);
                    let _ = writeln!(io.out, "service restricted={ok}");
                    return Some(i32::from(!ok));
                }
                ["probe"] if info(0) > 0 => {
                    let denied = |n| sys::syscall(n, [0; 6]) == -abi::err::ACCESS;
                    let ok = denied(abi::sys::PROCESS_SPAWN)
                        && denied(abi::sys::SOCKET_CREATE)
                        && denied(abi::sys::LOCAL_CONNECT)
                        && denied(abi::sys::SERVICE_CONNECT)
                        && denied(abi::sys::THREAD_CREATE)
                        && denied(abi::sys::FS_SNAPSHOT)
                        && denied(abi::sys::DISK_READ)
                        && fs::File::open("/fonts/Lato-Regular.ttf").is_ok()
                        && fs::File::open("/data").err() == Some(yarixos_rt::Error::ACCESS)
                        && fs::File::open("/fonts/../data").err()
                            == Some(yarixos_rt::Error::ACCESS)
                        && sys::vmo_create(9 * 1024 * 1024) == Err(yarixos_rt::Error::NO_MEMORY);
                    let _ = writeln!(
                        io.out,
                        "sandbox {} denied={} charged={} policy={} bytes",
                        if ok { "PASS" } else { "FAIL" },
                        info(2),
                        info(1),
                        info(3)
                    );
                    return Some(i32::from(!ok));
                }
                _ => {
                    let _ = writeln!(
                        io.out,
                        "sandbox run PROFILE /bin/PROGRAM [args] | profiles | status | test | cpu-test | bench"
                    );
                    return Some(2);
                }
            }
            Some(0)
        }
    }
}
fn main() -> i32 {
    run().unwrap_or_else(|| {
        yarixos_rt::println!("sandbox: invalid profile or launch failure");
        2
    })
}
