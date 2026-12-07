//! Generate a short C–E–G chime on a worker so playback never blocks pointer input.
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

static PLAYING: AtomicBool = AtomicBool::new(false);

pub fn preview() {
    if PLAYING.swap(true, Ordering::AcqRel) {
        return;
    }
    let worker = vibe_rt::thread::spawn(|| {
        let mut samples = Vec::with_capacity(3 * 7680 * 2);
        for hz in [523, 659, 784] {
            for frame in 0..7680 {
                let phase = frame * hz % 48000;
                let triangle = (phase - 24000i32).abs() - 12000;
                let envelope = frame.min(7679 - frame).min(480);
                let sample = (triangle * envelope / 480) as i16;
                samples.extend_from_slice(&[sample, sample]);
            }
        }
        if let Err(e) = vibe_rt::sys::audio_play(&samples) {
            vibe_rt::println!("compositor: test sound: {:?}", e);
        }
        PLAYING.store(false, Ordering::Release);
    });
    if worker.is_err() {
        PLAYING.store(false, Ordering::Release);
    }
}
