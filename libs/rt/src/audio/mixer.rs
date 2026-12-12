//! Desktop audio. Each client has a private channel and at most a few
//! unacknowledged packets. The output device clocks the only consumer.
use crate::{
    Error, Result,
    abi::signals,
    channel::Channel,
    display::Display,
    handle::{AsHandle, wait_item, wait_many},
    service::{self, Listener},
    sys,
};
use alloc::{vec, vec::Vec};

const SAMPLES: usize = 960 * 2; // 20 ms, stereo
const CLIENTS: usize = 8;
// Allow at least two complete batches of lead while the producer wakes.
const WINDOW: usize = if cfg!(target_arch = "x86_64") { 8 } else { 5 };

/// Bounded stereo PCM output for workers. A full window sleeps until
/// playback advances. Drop cancels queued data; call drain for a natural end.
pub struct Output {
    channel: Option<Channel>,
    pending: usize,
    bytes: Vec<u8>,
    ack: Vec<u8>,
}
impl Output {
    pub fn open() -> Result<Self> {
        sys::audio_volume()?;
        let channel = match service::connect("audio") {
            Ok(c) => Some(c),
            Err(Error::NOT_FOUND) => None, // headless or early boot
            Err(e) => return Err(e),
        };
        Ok(Self {
            channel,
            pending: 0,
            bytes: Vec::with_capacity(SAMPLES * 2),
            ack: Vec::new(),
        })
    }
    fn complete(&mut self) -> Result<()> {
        let channel = self.channel.as_ref().ok_or(Error::BAD_STATE)?;
        channel.recv(&mut self.ack, &mut Vec::new(), None)?;
        self.pending -= 1;
        if !self.ack.is_empty() {
            return Err(Error::IO);
        }
        Ok(())
    }
    /// Writes interleaved 48 kHz stereo i16. Prefer 960-frame chunks.
    pub fn write(&mut self, samples: &[i16]) -> Result<()> {
        if samples.len() % 2 != 0 {
            return Err(Error::INVALID);
        }
        for block in samples.chunks(SAMPLES) {
            if self.channel.is_none() {
                sys::audio_play(block)?;
                continue;
            }
            if self.pending == WINDOW {
                self.complete()?;
            }
            self.bytes.clear();
            self.bytes
                .extend(block.iter().flat_map(|s| s.to_le_bytes()));
            self.channel
                .as_ref()
                .ok_or(Error::BAD_STATE)?
                .write_blocking(&self.bytes, &mut Vec::new())?;
            self.pending += 1;
        }
        Ok(())
    }
    pub fn drain(&mut self) -> Result<()> {
        while self.pending > 0 {
            self.complete()?;
        }
        Ok(())
    }
}

pub fn start_mixer(display: &Display) -> Result<()> {
    let listener = service::register_audio(display)?;
    let raw = display.raw();
    crate::thread::spawn(move || {
        if let Err(e) = serve(listener, raw) {
            crate::println!("audio mixer stopped: {e:?}");
        }
    })?;
    Ok(())
}

struct Client {
    stream: Channel,
    due: usize,
    in_flight: usize,
}
fn mix(dst: &mut [i32], data: &[u8]) {
    for (sum, s) in dst.iter_mut().zip(data.chunks_exact(2)) {
        *sum += i16::from_le_bytes([s[0], s[1]]) as i32;
    }
}

// Leave normal samples untouched; round off peaks when loud tracks overlap.
fn limit(sample: i32) -> i16 {
    let extra = sample.abs() - 24576;
    if extra <= 0 {
        return sample as i16;
    }
    (sample.signum() * (24576 + 8191 * extra / (8191 + extra))) as i16
}

// ARM retains one period. Acknowledge it on the next submission or drain,
// so EOF never discards the final samples. Do not block on a dead client.
fn acknowledge(clients: &mut Vec<Client>, result: Result<()>, queued: bool) {
    clients.retain_mut(|c| {
        let pending = core::mem::take(&mut c.due);
        let retained = if queued && result.is_ok() { pending } else { 0 };
        let count = c.in_flight + pending - retained;
        c.in_flight = retained;
        for _ in 0..count {
            if c.stream
                .write(if result.is_ok() { &[] } else { &[1] }, &mut Vec::new())
                .is_err()
            {
                return false;
            }
        }
        true
    });
}

fn serve(listener: Listener, display: u32) -> Result<()> {
    let mut clients = Vec::<Client>::with_capacity(CLIENTS);
    let mut waits = Vec::with_capacity(CLIENTS + 1);
    let mut bytes = Vec::with_capacity(2 * SAMPLES);
    let mut handles = Vec::new();
    let mut sums = vec![0i32; SAMPLES];
    let mut pcm = Vec::with_capacity(3 * SAMPLES);
    let mut running = false;
    loop {
        // Bound acceptance work so a busy listener cannot starve existing tracks.
        for _ in 0..CLIENTS {
            match listener.try_accept() {
                Ok((stream, _)) if clients.len() < CLIENTS => clients.push(Client {
                    stream,
                    due: 0,
                    in_flight: 0,
                }),
                Ok(_) => {}
                Err(Error::SHOULD_WAIT) => break,
                Err(e) => return Err(e),
            }
        }
        pcm.clear();
        // AC97 submits a short chain per interrupt. VirtIO keeps a period in
        // flight across submissions, so it needs only one period per call.
        let periods = if cfg!(target_arch = "x86_64") { 3 } else { 1 };
        for _ in 0..periods {
            sums.fill(0);
            let mut size = 0;
            let mut contributors = 0;
            clients.retain_mut(|c| {
                match c.stream.read(&mut bytes, &mut handles) {
                    Err(Error::SHOULD_WAIT) => return true,
                    Err(_) => return false,
                    Ok(()) => {}
                }
                if !handles.is_empty()
                    || bytes.is_empty()
                    || bytes.len() > 2 * SAMPLES
                    || bytes.len() % 4 != 0
                {
                    handles.clear();
                    return false;
                }
                contributors += 1;
                mix(&mut sums, &bytes);
                size = size.max(bytes.len() / 2);
                c.due += 1;
                true
            });
            if size == 0 {
                break;
            }
            if contributors == 1 {
                pcm.extend(sums[..size].iter().map(|&x| x as i16));
            } else {
                pcm.extend(sums[..size].iter().copied().map(limit));
            }
        }
        if pcm.is_empty() {
            if running {
                acknowledge(&mut clients, sys::audio_stream(display, &[]), false);
                running = false;
            }
            waits.clear();
            waits.push(wait_item(&listener, signals::READABLE));
            waits.extend(
                clients
                    .iter()
                    .map(|c| wait_item(&c.stream, signals::READABLE | signals::PEER_CLOSED)),
            );
            wait_many(&mut waits, None)?;
            continue;
        }
        let result = sys::audio_stream(display, &pcm);
        running = result.is_ok();
        acknowledge(&mut clients, result, cfg!(target_arch = "aarch64"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_mix_sums_before_limiting() {
        let mut sums = [0; 4];
        mix(&mut sums, &[1, 0, 255, 255, 0, 128, 255, 127]);
        mix(&mut sums, &[2, 0, 3, 0, 0, 128, 255, 127]);
        assert_eq!(sums, [3, 2, -65536, 65534]);
        assert_eq!(limit(sums[0]), 3);
        assert!(limit(sums[2]) < -30000 && limit(sums[3]) > 30000);
        let max = CLIENTS as i32 * 32768;
        assert_eq!(limit(max), -limit(-max));
        assert!(limit(max) > limit(32768));
    }
}
