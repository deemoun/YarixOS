//! Shared desktop and shell playback diagnostic.
use alloc::vec::Vec;

pub fn test_chime() -> crate::error::Result<()> {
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
    crate::sys::audio_play(&samples)
}
