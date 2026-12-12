//! `yarix-fs` — create, inspect and modify yarix-fs disk images on the host.
//! Run `cargo run -p yarix-fs --features std --example yarix-fs -- help`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(yarix_fs::host::cli(&args));
}
