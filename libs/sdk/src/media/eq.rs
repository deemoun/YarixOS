//! Allocation-free 48 kHz stereo graphic equalizer. Gains are in dB.
pub const FREQUENCIES: [u32; 10] = [31, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub type Gains = [i32; 10];

#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub name: &'static str,
    pub gains: Gains,
}
pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Flat",
        gains: [0; 10],
    },
    Preset {
        name: "Rock",
        gains: [4, 5, 3, 0, -3, -2, 1, 4, 5, 4],
    },
    Preset {
        name: "Pop",
        gains: [-1, 2, 3, 2, 1, 3, 4, 2, 1, 2],
    },
    Preset {
        name: "Jazz",
        gains: [3, 2, 1, 2, -1, -1, 0, 2, 3, 4],
    },
    Preset {
        name: "Classical",
        gains: [3, 2, 1, 0, -1, -2, -1, 1, 3, 4],
    },
    Preset {
        name: "Electronic",
        gains: [5, 6, 3, 0, -2, 0, 2, 3, 5, 3],
    },
    Preset {
        name: "Acoustic",
        gains: [1, 2, 2, 1, 0, 2, 3, 2, 1, 2],
    },
    Preset {
        name: "Vocals",
        gains: [-6, -4, -3, -1, 2, 4, 5, 3, 0, -2],
    },
    Preset {
        name: "Bass boost",
        gains: [6, 6, 5, 2, 0, 0, 0, 0, 0, 0],
    },
    Preset {
        name: "Treble boost",
        gains: [0, 0, 0, 0, 0, 0, 2, 4, 5, 6],
    },
];

#[derive(Clone, Copy)]
pub struct Mix {
    pub volume: i32,
    pub bands: Gains,
    pub bypass: bool,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            volume: 100,
            bands: [0; 10],
            bypass: false,
        }
    }
}
impl Mix {
    pub fn preset_name(&self) -> &'static str {
        PRESETS
            .iter()
            .find(|p| p.gains == self.bands)
            .map_or("Custom", |p| p.name)
    }
}

#[derive(Default)]
pub struct Equalizer {
    filters: [Band; 10],
    previous: [Band; 10],
    fade: usize,
    initialized: bool,
}

fn filtered(filters: &mut [Band; 10], ch: usize, mut sample: f32) -> f32 {
    for f in filters {
        if f.db != 0 {
            sample = f.apply(ch, sample);
        }
    }
    sample
}

impl Equalizer {
    /// Process complete interleaved stereo frames in place. Retain this instance
    /// between blocks. Crossfade filter changes over 5 ms to avoid abrupt jumps.
    /// Returns absolute peaks per channel after volume and saturating conversion.
    pub fn process(&mut self, samples: &mut [i16], mix: Mix) -> [u32; 2] {
        let gains = if mix.bypass {
            [0; 10]
        } else {
            mix.bands.map(|v| v.clamp(-12, 12))
        };
        const FADE: usize = 240;
        if self.filters.iter().zip(gains).any(|(f, g)| f.db != g) {
            if self.initialized {
                self.previous = self.filters;
                self.fade = FADE;
            }
            for (i, f) in self.filters.iter_mut().enumerate() {
                f.set(i, gains[i]);
            }
        }
        self.initialized = true;
        let volume = mix.volume.clamp(0, 100) as f32 / 100.;
        let mut peaks = [0; 2];
        // The common flat path needs no per-sample filter traversal.
        if self.fade == 0 && gains == [0; 10] {
            for frame in samples.chunks_exact_mut(2) {
                for (ch, sample) in frame.iter_mut().enumerate() {
                    *sample = (*sample as f32 * volume) as i16;
                    peaks[ch] = peaks[ch].max(sample.unsigned_abs() as u32);
                }
            }
            return peaks;
        }
        for frame in samples.chunks_exact_mut(2) {
            for (ch, sample) in frame.iter_mut().enumerate() {
                let x = *sample as f32;
                let mut y = filtered(&mut self.filters, ch, x);
                if self.fade != 0 {
                    let old = filtered(&mut self.previous, ch, x);
                    y += (old - y) * self.fade as f32 / FADE as f32;
                }
                // Leave headroom for boosted bands without hard-clipping loud passages.
                let v = y * volume;
                let extra = v.abs() - 28672.;
                *sample = if extra > 0. && gains != [0; 10] {
                    (28672. + 4095. * extra / (4095. + extra)).copysign(v) as i16
                } else {
                    v as i16
                };
                peaks[ch] = peaks[ch].max(sample.unsigned_abs() as u32);
            }
            self.fade = self.fade.saturating_sub(1);
        }
        peaks
    }
}
// Peaking biquads, Q = 1.4. Precompute sin(w)/(2Q), -2cos(w) for 48 kHz
// and A = 10^(dB/40) to keep the no_std sample loop free of transcendental calls.
#[derive(Default, Clone, Copy)]
struct Band {
    db: i32,
    b0: f32,
    b1: f32,
    b2: f32,
    a2: f32,
    z: [[f32; 2]; 2],
}
impl Band {
    fn set(&mut self, index: usize, db: i32) {
        if self.db == db {
            return;
        }
        let (alpha, b) = COEFF[index];
        let a = GAIN[(db + 12) as usize];
        let norm = 1. / (1. + alpha / a);
        *self = Self {
            db,
            b0: (1. + alpha * a) * norm,
            b1: b * norm,
            b2: (1. - alpha * a) * norm,
            a2: (1. - alpha / a) * norm,
            z: [[0.; 2]; 2],
        };
    }
    fn apply(&mut self, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch];
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * (x - y) + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y
    }
}
const COEFF: [(f32, f32); 10] = [
    (0.001449243, -1.999983534),
    (0.002945210, -1.999931993),
    (0.005843476, -1.999732276),
    (0.011685387, -1.998929175),
    (0.023358260, -1.995717846),
    (0.046616497, -1.982889723),
    (0.092435373, -1.931851653),
    (0.178571429, -1.732050808),
    (0.309294787, -1.000000000),
    (0.309294787, 1.000000000),
];
const GAIN: [f32; 25] = [
    0.50118723, 0.53088444, 0.56234133, 0.59566214, 0.63095734, 0.66834392, 0.70794578, 0.74989421,
    0.79432823, 0.84139514, 0.89125094, 0.94406088, 1.00000000, 1.05925373, 1.12201845, 1.18850223,
    1.25892541, 1.33352143, 1.41253754, 1.49623566, 1.58489319, 1.67880402, 1.77827941, 1.88364909,
    1.99526231,
];

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    extern crate std;

    fn tone(hz: u32) -> Vec<i16> {
        (0..24000)
            .flat_map(|i| {
                let phase = core::f64::consts::TAU * hz as f64 * i as f64 / 48000.;
                [(phase.sin() * 4000.) as i16, 0]
            })
            .collect()
    }

    fn level(samples: &[i16]) -> i16 {
        samples[samples.len() / 2..].iter().copied().max().unwrap()
    }

    #[test]
    fn all_bands_boost_and_cut_their_center_frequency() {
        for (i, hz) in FREQUENCIES.into_iter().enumerate() {
            for db in [-6, 6] {
                let mut mix = Mix::default();
                mix.bands[i] = db;
                let mut samples = tone(hz);
                let before = level(&samples);
                let mut eq = Equalizer::default();
                for block in samples.chunks_mut(2304) {
                    assert_eq!(eq.process(block, mix)[1], 0);
                }
                let actual = 20. * (level(&samples) as f64 / before as f64).log10();
                assert!((actual - db as f64).abs() < 0.2, "{hz} Hz: {actual} dB");
            }
        }
    }

    #[test]
    fn preset_change_and_bypass_on_a_running_stream() {
        let mut eq = Equalizer::default();
        let input = tone(500);
        let mut output = input.clone();
        let mut mix = Mix::default();
        eq.process(&mut output, mix);
        assert_eq!(output, input);
        mix.bands = PRESETS.iter().find(|p| p.name == "Rock").unwrap().gains;
        eq.process(&mut output, mix);
        assert!(level(&output) < 3300);
        mix.bands = PRESETS.iter().find(|p| p.name == "Pop").unwrap().gains;
        output.copy_from_slice(&input);
        eq.process(&mut output, mix);
        assert!(level(&output) > 4300);
        mix.bypass = true;
        output.copy_from_slice(&input);
        eq.process(&mut output, mix);
        assert_eq!(output[480..], input[480..]);
        assert_eq!(mix.preset_name(), "Pop");
    }

    #[test]
    fn control_limits_are_safe() {
        let mut eq = Equalizer::default();
        let mut samples = [i16::MIN, i16::MAX];
        assert_eq!(eq.process(&mut samples, Mix::default()), [32768, 32767]);
        assert_eq!(
            eq.process(
                &mut samples,
                Mix {
                    bands: [99; 10],
                    volume: -1,
                    bypass: false
                }
            ),
            [0; 2]
        );
    }
}
