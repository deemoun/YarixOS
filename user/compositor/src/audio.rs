//! Generate a short C–E–G chime on a worker so playback never blocks pointer input.
use core::sync::atomic::{AtomicBool, Ordering};

static PLAYING: AtomicBool = AtomicBool::new(false);

pub fn preview() {
    if PLAYING.swap(true, Ordering::AcqRel) {
        return;
    }
    let worker = yarixos_rt::thread::spawn(|| {
        if let Err(e) = yarixos_rt::audio::test_chime() {
            yarixos_rt::println!("compositor: test sound: {:?}", e);
        }
        PLAYING.store(false, Ordering::Release);
    });
    if worker.is_err() {
        PLAYING.store(false, Ordering::Release);
    }
}
