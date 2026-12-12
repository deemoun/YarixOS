#![no_std]
#![no_main]

use core::fmt::Write;
use yarixos_rt::{cli::Io, opener, process};
yarixos_rt::entry!(main);

fn main() -> i32 {
    let mut io = Io::take();
    let mut args = process::args().skip(1);
    let first = args.next();
    let explain = first == Some("--explain");
    let path = if explain || first == Some("--") {
        args.next()
    } else {
        first
    };
    let Some(path) = path.filter(|_| args.next().is_none()) else {
        let _ = writeln!(io.err(), "usage: open [--explain | --] PATH");
        return 2;
    };
    let result = opener::recognize(path).and_then(|d| {
        if explain {
            writeln!(io.out, "{}", d.explain()).map_err(|_| yarixos_rt::Error::IO)
        } else {
            d.open().map(drop)
        }
    });
    if let Err(e) = result {
        let _ = writeln!(io.err(), "open: {path}: {e:?}");
        return 1;
    }
    0
}
