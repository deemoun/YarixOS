//! PCM output only. Guest buffers never escape the interpreter.
use super::*;
type Ptr = (u16, u16);
const DEVICE: u16 = 0x7100;
#[derive(Default)]
pub(super) struct Mci {
    samples: Vec<i16>,
    position: u32,
    start: Option<u64>,
}
#[derive(Default)]
pub(super) struct Wave {
    format: Option<Pcm>,
    callback: u16,
    frames: u32,
}
#[derive(Clone, Copy)]
struct Pcm {
    rate: u32,
    channels: usize,
    bits: usize,
}
fn dword(b: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(p..p + 4)?.try_into().ok()?))
}
impl Pcm {
    fn parse(b: &[u8]) -> Option<Self> {
        let rate = dword(b, 4)?;
        let channels = word(b, 2).ok()? as usize;
        let bits = word(b, 14).ok()? as usize;
        if word(b, 0).ok()? != 1
            || !(4000..=48000).contains(&rate)
            || !matches!(bits, 8 | 16)
            || !matches!(channels, 1 | 2)
            || word(b, 12).ok()? as usize != channels * bits / 8
        {
            return None;
        }
        Some(Self {
            rate,
            channels,
            bits,
        })
    }
    fn stride(self) -> usize {
        self.channels * self.bits / 8
    }
    fn convert(self, b: &[u8]) -> Option<Vec<i16>> {
        let n = b.len() / self.stride();
        if n == 0 || b.len() > 65536 || n * self.stride() != b.len() {
            return None;
        }
        let frames = (n * 48000).div_ceil(self.rate as usize);
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let phase = i * self.rate as usize;
            let index = phase / 48000;
            let fraction = (phase % 48000) as i64;
            for c in 0..2 {
                let sample = |j: usize| {
                    let p = j * self.stride() + (c % self.channels) * self.bits / 8;
                    if self.bits == 8 {
                        (b[p] as i64 - 128) * 256
                    } else {
                        i16::from_le_bytes([b[p], b[p + 1]]) as i64
                    }
                };
                let a = sample(index);
                let b = sample((index + 1).min(n - 1));
                samples.push((a + (b - a) * fraction / 48000) as i16);
            }
        }
        Some(samples)
    }
}
fn wav(b: &[u8]) -> Option<Vec<i16>> {
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let end = dword(b, 4)? as usize + 8;
    let mut chunks = b.get(12..end)?;
    let mut format = None;
    while !chunks.is_empty() {
        let n = dword(chunks, 4)? as usize;
        let bytes = chunks.get(8..8 + n)?;
        match &chunks[..4] {
            b"fmt " => format = Pcm::parse(bytes),
            b"data" => return format?.convert(bytes),
            _ => {}
        }
        chunks = chunks.get(8 + n + (n & 1)..)?;
    }
    None
}
impl Cpu {
    fn audio_bytes(&self, p: Ptr, n: usize) -> Result<&[u8]> {
        let start = p.1 as usize;
        self.seg(p.0)?
            .bytes
            .get(start..start + n)
            .ok_or(Error::Address)
    }
    pub(super) fn audio_call(&mut self, api: Api, host: &mut impl Host) -> Result<u16> {
        use Api::*;
        self.reg[2] = 0;
        match api {
            MciSendCommand => {
                let p = self.ptr()?;
                let (high, flags) = self.ptr()?;
                let cmd = self.pop()?;
                let id = self.pop()?;
                if high != 0 {
                    return Ok(274);
                }
                if cmd == 0x803 {
                    if !host.audio_available() {
                        return Ok(262);
                    }
                    if self.user.mci.is_some() {
                        return Ok(263);
                    }
                    if flags & 0x2000 != 0 {
                        let name = (self.read_at(p, 10)?, self.read_at(p, 8)?);
                        if flags & 0x1000 != 0 {
                            if name.1 != 522 {
                                return Ok(262);
                            }
                        } else if !self.string(name)?.eq_ignore_ascii_case("waveaudio") {
                            return Ok(262);
                        }
                    } else if flags & 0x200 == 0 {
                        return Ok(262);
                    }
                    let mut device = Mci::default();
                    if flags & 0x200 != 0 {
                        let element = (self.read_at(p, 14)?, self.read_at(p, 12)?);
                        let Some(path) = self.drive.path(self.string(element)?) else {
                            return Ok(275);
                        };
                        let Some(samples) = self.drive.files.get(&path).and_then(|b| wav(b)) else {
                            return Ok(275);
                        };
                        device.samples = samples;
                    }
                    self.buffer(p, 6)?[4..].copy_from_slice(&1u16.to_le_bytes());
                    self.user.mci = Some(device);
                    return Ok(0);
                }
                if id != 1 && !(id == 65535 && cmd == 0x804) {
                    return Ok(257);
                }
                let seek = if cmd == 0x807 && flags & 0x300 == 0 {
                    dword(self.buffer(p, 8)?, 4).ok_or(Error::Address)?
                } else {
                    0
                };
                let Some(device) = self.user.mci.as_mut() else {
                    return Ok(257);
                };
                let length = device.samples.len() as u32 / 96;
                let position = device.start.map_or(device.position, |start| {
                    device
                        .position
                        .saturating_add(
                            host.millis().saturating_sub(start).min(u32::MAX as u64) as u32
                        )
                        .min(length)
                });
                let playing = device.start.is_some() && position < length;
                match cmd {
                    0x80b => {
                        let value: u32 = match self.read_at(p, 8)? {
                            1 | 4 | 6 | 8 => 1,
                            3 => 522,
                            2 | 5 | 7 | 9 => 0,
                            _ => return Ok(274),
                        };
                        self.buffer(p, 8)?[4..].copy_from_slice(&value.to_le_bytes());
                        Ok(0)
                    }
                    0x80a if flags & 0x100 != 0 => {
                        let ptr = (self.read_at(p, 6)?, self.read_at(p, 4)?);
                        let cap = self.read_at(p, 8)? as usize;
                        self.put_string(ptr, cap, "Wave Audio")?;
                        Ok(0)
                    }
                    0x814 => {
                        let value = match self.read_at(p, 8)? {
                            1 => length,
                            2 => position,
                            3 | 5 | 7 | 8 => 1,
                            4 => {
                                if playing {
                                    526
                                } else {
                                    525
                                }
                            }
                            6 => 0,
                            _ => return Ok(274),
                        };
                        self.buffer(p, 8)?[4..].copy_from_slice(&value.to_le_bytes());
                        Ok(0)
                    }
                    0x806 if flags & !2 == 0 => {
                        if position >= length {
                            return Ok(276);
                        }
                        if playing {
                            host.audio_stop()
                        }
                        if !host.audio_submit(
                            device.samples[position as usize * 96..].to_vec(),
                            flags & 2 == 0,
                        ) {
                            return Ok(262);
                        }
                        device.position = if flags & 2 == 0 { position } else { length };
                        device.start = (flags & 2 == 0).then(|| host.millis());
                        Ok(0)
                    }
                    0x807 | 0x804 | 0x808 => {
                        let target = match cmd {
                            0x807 if flags & 0x100 != 0 => 0,
                            0x807 if flags & 0x200 != 0 => length,
                            0x807 if seek <= length => seek,
                            0x807 => return Ok(282),
                            _ => position,
                        };
                        if playing {
                            host.audio_stop()
                        }
                        device.start = None;
                        device.position = target;
                        if cmd == 0x804 {
                            self.user.mci = None
                        }
                        Ok(0)
                    }
                    _ => Ok(274),
                }
            }
            MciSendString => {
                self.pop()?;
                self.pop()?;
                self.ptr()?;
                let p = self.ptr()?;
                let line = self.string(p)?;
                if let Some(file) = line.get(5..)
                    && line[..5].eq_ignore_ascii_case("play ")
                {
                    let Some(samples) = self
                        .drive
                        .path(file.trim_matches('"'))
                        .and_then(|path| self.drive.files.get(&path))
                        .and_then(|b| wav(b))
                    else {
                        return Ok(275);
                    };
                    return Ok(if host.audio_submit(samples, true) {
                        0
                    } else {
                        262
                    });
                }
                Ok(274)
            }
            MciGetErrorString => {
                let n = self.pop()?;
                let p = self.ptr()?;
                let (_, code) = self.ptr()?;
                let text = match code {
                    257 => "Invalid device",
                    262 => "Device unavailable",
                    263 => "Device already open",
                    274 => "Unsupported command",
                    275 => "Cannot open waveform",
                    276 => "No audio data",
                    282 => "Position out of range",
                    _ => return Ok(0),
                };
                self.put_string(p, n as usize, text)?;
                Ok((n > 0) as u16)
            }
            TimeGetTime => {
                let t = host.millis();
                self.reg[2] = (t >> 16) as u16;
                Ok(t as u16)
            }
            WaveOutGetNumDevs => Ok(host.audio_available() as u16),
            WaveOutGetDevCaps => {
                let size = self.pop()? as usize;
                let ptr = self.ptr()?;
                let id = self.pop()?;
                if !matches!(id, 0 | 65535 | DEVICE) {
                    return Ok(2);
                }
                if !host.audio_available() {
                    return Ok(6);
                }
                let mut caps = [0u8; 48];
                caps[4..6].copy_from_slice(&0x100u16.to_le_bytes());
                caps[6..19].copy_from_slice(b"YarixOS Audio");
                caps[38..42].copy_from_slice(&0xfffu32.to_le_bytes());
                caps[42] = 2;
                let n = size.min(caps.len());
                self.buffer(ptr, n)?.copy_from_slice(&caps[..n]);
                Ok(0)
            }
            WaveOutOpen => {
                let (kind, flags) = self.ptr()?;
                self.ptr()?;
                let callback = self.ptr()?;
                let fmt = self.ptr()?;
                let id = self.pop()?;
                let out = self.ptr()?;
                if !matches!(id, 0 | 65535) {
                    return Ok(2);
                }
                if !host.audio_available() {
                    return Ok(if id == 65535 { 6 } else { 2 });
                }
                let Some(format) = Pcm::parse(self.audio_bytes(fmt, 16)?) else {
                    return Ok(32);
                };
                if flags & 1 != 0 {
                    return Ok(0);
                }
                if !matches!(kind, 0 | 1) || flags & !2 != 0 {
                    return Ok(10);
                }
                if self.user.wave.format.is_some() {
                    return Ok(4);
                }
                self.buffer(out, 2)?.copy_from_slice(&DEVICE.to_le_bytes());
                let callback = if kind == 1 { callback.1 } else { 0 };
                self.user.wave = Wave {
                    format: Some(format),
                    callback,
                    frames: 0,
                };
                self.wave_notify(callback, 0x3bb, (0, 0));
                Ok(0)
            }
            WaveOutGetPosition => {
                let size = self.pop()?;
                let p = self.ptr()?;
                let id = self.pop()?;
                let Some(fmt) = self.user.wave.format else {
                    return Ok(5);
                };
                if size < 6 || id != DEVICE {
                    return Ok(11);
                }
                let frames = self.user.wave.frames;
                let (unit, n) = match self.read_at(p, 0)? {
                    2 => (2u16, frames),
                    4 => (4, frames.wrapping_mul(fmt.stride() as u32)),
                    _ => (1, (frames as u64 * 1000 / fmt.rate as u64) as u32),
                };
                let dst = self.buffer(p, 6)?;
                dst[..2].copy_from_slice(&unit.to_le_bytes());
                dst[2..].copy_from_slice(&n.to_le_bytes());
                Ok(0)
            }
            WaveOutClose | WaveOutReset => {
                if self.pop()? != DEVICE || self.user.wave.format.is_none() {
                    return Ok(5);
                }
                if matches!(api, WaveOutClose) {
                    let state = core::mem::take(&mut self.user.wave);
                    self.wave_notify(state.callback, 0x3bc, (0, 0));
                } else {
                    self.user.wave.frames = 0;
                    host.audio_stop();
                }
                Ok(0)
            }
            WaveOutPrepareHeader | WaveOutUnprepareHeader | WaveOutWrite => {
                let size = self.pop()?;
                let p = self.ptr()?;
                let id = self.pop()?;
                let Some(fmt) = self.user.wave.format else {
                    return Ok(5);
                };
                if id != DEVICE {
                    return Ok(5);
                }
                if size < 32 {
                    return Ok(11);
                }
                let header = self.buffer(p, 32)?;
                let flags = word(header, 16)?;
                let new = match api {
                    WaveOutPrepareHeader => flags | 2,
                    WaveOutUnprepareHeader => flags & !2,
                    _ => {
                        if flags & 2 == 0 {
                            return Ok(34);
                        }
                        if flags & 12 != 0 {
                            return Ok(8);
                        }
                        let data = (word(header, 2)?, word(header, 0)?);
                        let n = dword(header, 4).ok_or(Error::Address)? as usize;
                        let Some(samples) = fmt.convert(self.audio_bytes(data, n)?) else {
                            return Ok(11);
                        };
                        if !host.audio_submit(samples, true) {
                            return Ok(7);
                        }
                        self.user.wave.frames = self
                            .user
                            .wave
                            .frames
                            .wrapping_add((n / fmt.stride()) as u32);
                        // The mixer owns a copy. Guest storage is reusable immediately.
                        self.wave_notify(self.user.wave.callback, 0x3bd, p);
                        (flags | 1) & !16
                    }
                };
                self.buffer(p, 32)?[16..18].copy_from_slice(&new.to_le_bytes());
                Ok(0)
            }
            SndPlaySound => {
                let flags = self.pop()?;
                let p = self.ptr()?;
                if p == (0, 0) {
                    host.audio_stop();
                    return Ok(1);
                }
                if !host.audio_available() || flags & !7 != 0 {
                    return Ok(0);
                }
                let samples = if flags & 4 != 0 {
                    let b = self
                        .seg(p.0)?
                        .bytes
                        .get(p.1 as usize..)
                        .ok_or(Error::Address)?;
                    wav(b)
                } else {
                    self.drive
                        .path(self.string(p)?)
                        .and_then(|path| self.drive.files.get(&path))
                        .and_then(|b| wav(b))
                };
                Ok(samples.is_some_and(|s| host.audio_submit(s, flags & 1 != 0)) as u16)
            }
            _ => Err(Error::Format),
        }
    }
}

#[test]
fn wave_checks_chunk_bounds_and_interpolates() {
    let mut b=b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\xc0\x5d\0\0\xc0\x5d\0\0\x01\0\x08\0data\x02\0\0\0\x80\x82".to_vec();
    assert_eq!(wav(&b).unwrap(), [0, 0, 256, 256, 512, 512, 512, 512]);
    b[40] = 3;
    assert!(wav(&b).is_none());
    b[40] = 2;
    b[20] = 3;
    assert!(wav(&b).is_none());
}
