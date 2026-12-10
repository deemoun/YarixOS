//! Play the desktop test chime and report driver errors.
#![no_std]
#![no_main]

vibe_rt::entry!(main);

fn main() -> i32 {
    match vibe_rt::audio::test_chime() {
        Ok(()) => {
            vibe_rt::println!("Sound test complete");
            0
        }
        Err(e) => {
            vibe_rt::println!("sound-test: {:?}", e);
            1
        }
    }
}
