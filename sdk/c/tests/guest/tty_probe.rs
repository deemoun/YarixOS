//! A terminal for the SDK integration test. Change size while the C program
//! is waiting, then deliver a single key without a newline.
#![no_std]
#![no_main]
use yarixos_rt::{
    abi::signals,
    handle::AsHandle,
    process::Command,
    session::Session,
    time::{Duration, Instant},
    tty::WinSize,
};

yarixos_rt::entry!(main);

fn main() -> i32 {
    let size = WinSize {
        cols: 80,
        rows: 24,
        ..Default::default()
    };
    let mut s = Session::spawn(
        Command::new("/data/processes").args(["tty", "key"]),
        Some(size),
    )
    .unwrap();
    let deadline = Instant::after(Duration::from_secs(8));
    for expected in [b"tty-ready\n".as_slice(), b"resized\n"] {
        let mut text = [0; 16];
        let mut n = 0;
        while n < expected.len() {
            s.output()
                .as_handle()
                .wait(signals::READABLE | signals::PEER_CLOSED, Some(deadline))
                .unwrap();
            s.read_output(16, |bytes| {
                let len = bytes.len().min(text.len() - n);
                text[n..n + len].copy_from_slice(&bytes[..len]);
                n += len;
            });
            if s.output_closed() {
                return 1;
            }
        }
        if &text[..n] != expected {
            return 2;
        }
        if expected == b"tty-ready\n" {
            s.set_size(WinSize {
                cols: 117,
                rows: 43,
                ..size
            });
        }
    }
    if s.send(b"K") != 1 {
        return 3;
    }
    s.process().wait_deadline(Some(deadline)).unwrap() as i32
}
