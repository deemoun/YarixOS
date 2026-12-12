//! Original looping synth score and shot effects mixed into one guest PCM stream.
use alloc::{sync::Arc, vec};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use yarixos_rt::{
    thread,
    time::{Duration, sleep},
};

#[derive(Default)]
struct State {
    stop: AtomicBool,
    active: AtomicBool,
    music: AtomicBool,
    shot: AtomicU8,
}
pub struct Effects {
    state: Arc<State>,
    worker: Option<thread::JoinHandle<()>>,
}

fn triangle(frame: u32, hz: u32) -> i32 {
    ((frame.wrapping_mul(hz) % 48000) as i32 - 24000).abs() - 12000
}

impl Effects {
    pub fn new() -> Self {
        let state = Arc::new(State::default());
        state.active.store(true, Relaxed);
        state.music.store(true, Relaxed);
        let s = state.clone();
        let worker = yarixos_rt::sys::audio_volume().ok().and_then(|_| {
            thread::spawn(move || {
                let mut pcm = vec![0i16; 3840];
                let bass = [110, 110, 87, 98, 110, 130, 98, 82];
                let lead = [
                    330, 0, 262, 294, 330, 392, 294, 0, 330, 262, 220, 0, 294, 247, 196, 0,
                ];
                let mut beat = 0u32;
                let mut age = 3840;
                let mut hit = false;
                let mut noise = 17847u32;
                while !s.stop.load(Relaxed) {
                    let effect = s.shot.swap(0, Relaxed);
                    if effect != 0 {
                        age = 0;
                        hit = effect == 2;
                    }
                    if !s.active.load(Relaxed) || (!s.music.load(Relaxed) && age >= 3840) {
                        sleep(Duration::from_millis(20));
                        continue;
                    }
                    let music = s.music.load(Relaxed);
                    for pair in pcm.chunks_exact_mut(2) {
                        let step = (beat / 12000) as usize;
                        let pos = beat % 12000;
                        let envelope = (pos.min(160).min((12000 - pos) / 15)) as i32;
                        let mut sample = 0;
                        if music {
                            let hz = lead[step % 16];
                            sample = triangle(beat, bass[(step / 4) % 8]) / 15;
                            if hz != 0 {
                                sample += triangle(pos, hz) * envelope / 2400;
                            }
                            beat = (beat + 1) % (32 * 12000);
                        }
                        if age < 1920 {
                            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                            sample += ((noise >> 16) as i32 - 32768) * (1920 - age) / 3840;
                        } else if hit && age < 3840 {
                            sample += triangle((age - 1920) as u32, 990) * (3840 - age) / 1920;
                        }
                        age = (age + 1).min(3840);
                        pair.fill(sample as i16);
                    }
                    if yarixos_rt::sys::audio_play(&pcm).is_err() {
                        break;
                    }
                }
            })
            .ok()
        });
        Self { state, worker }
    }
    pub fn fire(&self, hit: bool) {
        self.state.shot.store(if hit { 2 } else { 1 }, Relaxed);
    }
    pub fn toggle_music(&self) {
        self.state.music.fetch_xor(true, Relaxed);
    }
    pub fn focus(&self, active: bool) {
        self.state.active.store(active, Relaxed);
    }
}
impl Drop for Effects {
    fn drop(&mut self) {
        self.state.stop.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
