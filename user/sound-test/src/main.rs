//! Play the desktop test chime and report driver errors.
#![no_std]
#![no_main]

yarixos_rt::entry!(main);

fn main() -> i32 {
    match yarixos_rt::audio::test_chime() {
        Ok(()) => {
            yarixos_rt::println!("Sound test complete");
            0
        }
        Err(e) => {
            yarixos_rt::println!("sound-test: {:?}", e);
            1
        }
    }
}
