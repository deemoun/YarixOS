#![no_std]
#![no_main]

yarixos_rt::entry!(main);

fn main() -> i32 {
    yarixos_rt::println!("Rust SDK pid={}", yarixos_rt::process::pid());
    0
}
