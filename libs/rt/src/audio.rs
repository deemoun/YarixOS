//! Shared desktop and shell playback diagnostic.
use alloc::vec::Vec;

mod mixer;
pub use mixer::{Output, start_mixer};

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

/// Buffered, best-effort playback for real-time producers such as emulators.
/// The worker submits stereo PCM to the same volume-controlled device as audio_play.
pub struct Playback {
    shared: alloc::sync::Arc<Shared>,
    worker: Option<crate::thread::JoinHandle<()>>,
}

const BLOCK: usize = 1920 * 2; // 40 ms of interleaved 48 kHz stereo
struct Shared {
    state: crate::sync::Mutex<Queue>,
    ready: crate::sync::Condvar,
}
struct Queue {
    samples: alloc::collections::VecDeque<i16>,
    closed: bool,
}

impl Playback {
    pub fn open() -> crate::Result<Self> {
        crate::sys::audio_volume()?;
        let shared = alloc::sync::Arc::new(Shared {
            state: crate::sync::Mutex::new(Queue {
                samples: alloc::collections::VecDeque::with_capacity(2 * BLOCK),
                closed: false,
            }),
            ready: crate::sync::Condvar::new(),
        });
        let output = shared.clone();
        let worker = crate::thread::spawn(move || {
            let mut block = Vec::with_capacity(BLOCK);
            loop {
                let mut queue = output.state.lock();
                while queue.samples.len() < BLOCK && !queue.closed {
                    queue = output.ready.wait(queue);
                }
                if queue.samples.is_empty() {
                    break;
                }
                let n = BLOCK.min(queue.samples.len());
                block.clear();
                block.extend(queue.samples.drain(..n));
                drop(queue);
                if block.iter().any(|&s| s != 0) {
                    let _ = crate::sys::audio_play(&block);
                }
            }
        })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Returns the number of stereo frames queued. A full queue drops the tail.
    pub fn write(&self, samples: &[i16]) -> usize {
        let mut queue = self.shared.state.lock();
        let count = samples.len().min(2 * BLOCK - queue.samples.len()) & !1;
        queue.samples.extend(&samples[..count]);
        if queue.samples.len() >= BLOCK {
            self.shared.ready.notify_one();
        }
        count / 2
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.shared.state.lock().closed = true;
        self.shared.ready.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
