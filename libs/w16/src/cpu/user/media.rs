//! Bounded RIFF streams over private DOS files and guest memory.
use super::*;
use Api::*;
const RIFF: u32 = u32::from_le_bytes(*b"RIFF");
const LIST: u32 = u32::from_le_bytes(*b"LIST");
const MEM: u32 = u32::from_le_bytes(*b"MEM ");
const INVALID: u16 = 5;
const NOT_FOUND: u16 = 265;
#[derive(Default)]
pub(super) struct Media {
    streams: Vec<Option<Stream>>,
    sound: bool,
    accent: [u16; 4],
    notes: Vec<i16>,
}
struct Stream {
    file: Option<String>,
    memory: Ptr,
    flags: u32,
    pos: usize,
    bytes: Vec<u8>,
}
fn get(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn put(b: &mut [u8], i: usize, v: u32) {
    b[i..i + 4].copy_from_slice(&v.to_le_bytes())
}
impl Stream {
    fn write(&mut self, b: &[u8]) -> bool {
        let end = self.pos + b.len();
        if self.flags & 3 == 0 || end > 65535 || self.file.is_none() && end > self.bytes.len() {
            return false;
        }
        if end > self.bytes.len() {
            self.bytes.resize(end, 0)
        }
        self.bytes[self.pos..end].copy_from_slice(b);
        self.pos = end;
        true
    }
    fn descend(&mut self, ck: &mut [u8], parent: Option<(usize, usize)>, flags: u16) -> u16 {
        let mut pos = self.pos;
        let end = if let Some((start, size)) = parent {
            if pos < start || start + size > self.bytes.len() {
                return NOT_FOUND;
            }
            start + size
        } else {
            self.bytes.len()
        };
        while pos + 8 <= end {
            let id = get(&self.bytes, pos).unwrap();
            let size = get(&self.bytes, pos + 4).unwrap() as usize;
            let data = pos + 8;
            if data + size > end {
                return NOT_FOUND;
            }
            let container = matches!(id, RIFF | LIST);
            if container && size < 4 {
                return NOT_FOUND;
            }
            let kind = if container {
                get(&self.bytes, data).unwrap()
            } else {
                0
            };
            let found = match flags {
                0 => true,
                0x10 => get(ck, 0) == Some(id),
                0x20 | 0x40 => {
                    id == if flags == 0x20 { RIFF } else { LIST }
                        && matches!(get(ck,8),Some(v)if v==0||v==kind)
                }
                _ => return 11,
            };
            if found {
                put(ck, 0, id);
                put(ck, 4, size as u32);
                put(ck, 8, kind);
                put(ck, 12, data as u32);
                put(ck, 16, 0);
                self.pos = data + if container { 4 } else { 0 };
                return 0;
            }
            pos = data + size + (size & 1)
        }
        NOT_FOUND
    }
    fn chunk(&mut self, ck: &mut [u8], flags: u16, create: bool) -> u16 {
        if create {
            let id = match flags {
                0 => get(ck, 0).unwrap(),
                0x20 => RIFF,
                0x40 => LIST,
                _ => return 11,
            };
            let mut header = [0; 12];
            put(&mut header, 0, id);
            put(&mut header, 8, get(ck, 8).unwrap());
            let start = self.pos + 8;
            if !self.write(&header[..if matches!(id, RIFF | LIST) { 12 } else { 8 }]) {
                return 262;
            }
            put(ck, 0, id);
            put(ck, 12, start as u32);
            put(ck, 16, 0x10000000);
        } else {
            let start = get(ck, 12).unwrap() as usize;
            if start < 8 || start > self.bytes.len() {
                return NOT_FOUND;
            }
            if get(ck, 16).unwrap() & 0x10000000 != 0 {
                if self.pos < start || self.flags & 3 == 0 {
                    return 262;
                }
                let size = self.pos - start;
                if size & 1 != 0 && !self.write(&[0]) {
                    return 262;
                }
                put(&mut self.bytes, start - 4, size as u32);
                put(ck, 4, size as u32);
                put(ck, 16, 0);
            } else {
                let end = start + get(ck, 4).unwrap() as usize;
                if end > self.bytes.len() {
                    return NOT_FOUND;
                }
                self.pos = end.next_multiple_of(2).min(self.bytes.len())
            }
        }
        0
    }
}
impl Cpu {
    pub(super) fn media(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        self.reg[2] = 0;
        match op {
            // No input device is advertised. WaveInOpen cannot produce a valid handle.
            WaveInClose | WaveInStart | WaveInReset => {
                self.pop()?;
                Ok(INVALID)
            }
            WaveInPrepareHeader | WaveInUnprepareHeader | WaveInAddBuffer | WaveInGetPosition => {
                self.pop()?;
                self.ptr()?;
                self.pop()?;
                Ok(INVALID)
            }
            MmioOpen => {
                let flags = self.dword_arg()?;
                let info = self.ptr()?;
                let name = self.ptr()?;
                let slot = self
                    .user
                    .media
                    .streams
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(self.user.media.streams.len());
                if slot >= 8 || flags & 3 == 3 {
                    return Ok(0);
                }
                let mut file = None;
                let mut memory = (0, 0);
                let bytes = if name == (0, 0) {
                    if info == (0, 0) || self.read32(info, 4)? != MEM {
                        return Ok(0);
                    }
                    let len = self.read32(info, 16)? as usize;
                    if len > 65535 {
                        return Ok(0);
                    }
                    memory = ptr32(self.read32(info, 20)?);
                    self.bytes_at(memory, len)?.to_vec()
                } else {
                    let Some(key) = self.drive.path(self.string(name)?) else {
                        return Ok(0);
                    };
                    if self.drive.is_open(&key)
                        || self
                            .user
                            .media
                            .streams
                            .iter()
                            .flatten()
                            .any(|s| s.file.as_ref() == Some(&key))
                    {
                        return Ok(0);
                    }
                    if flags & 0x1000 != 0
                        && (flags & 3 == 0 || !self.drive.save_private_file(key.clone(), &[]))
                    {
                        return Ok(0);
                    }
                    let Some(b) = self.drive.files.get(&key).filter(|b| b.len() <= 65535) else {
                        return Ok(0);
                    };
                    file = Some(key);
                    b.clone()
                };
                if slot == self.user.media.streams.len() {
                    self.user.media.streams.push(None)
                }
                self.user.media.streams[slot] = Some(Stream {
                    flags,
                    file,
                    memory,
                    pos: 0,
                    bytes,
                });
                Ok(0x5100 + slot as u16)
            }
            MmioClose => {
                self.pop()?;
                let i = self.pop()?.wrapping_sub(0x5100) as usize;
                let Some(s) = self.user.media.streams.get_mut(i).and_then(Option::take) else {
                    return Ok(INVALID);
                };
                if s.flags & 3 != 0 {
                    if let Some(path) = s.file {
                        if !self.drive.save_private_file(path, &s.bytes) {
                            return Ok(262);
                        }
                    } else {
                        self.buffer(s.memory, s.bytes.len())?
                            .copy_from_slice(&s.bytes)
                    }
                }
                Ok(0)
            }
            MmioRead | MmioWrite => {
                let n = self.dword_arg()? as usize;
                let p = self.ptr()?;
                let i = self.pop()?.wrapping_sub(0x5100) as usize;
                let Some(s) = self.user.media.streams.get(i).and_then(Option::as_ref) else {
                    return self.ret32(u32::MAX);
                };
                if n > 65535 {
                    return self.ret32(u32::MAX);
                }
                if matches!(op, MmioWrite) {
                    let b = self.bytes_at(p, n)?.to_vec();
                    if !self.user.media.streams[i].as_mut().unwrap().write(&b) {
                        return self.ret32(u32::MAX);
                    }
                    Ok(n as u16)
                } else {
                    if s.flags & 3 == 1 {
                        return self.ret32(u32::MAX);
                    }
                    let len = n.min(s.bytes.len() - s.pos);
                    let b = s.bytes[s.pos..s.pos + len].to_vec();
                    if len != 0 {
                        self.buffer(p, len)?.copy_from_slice(&b)
                    }
                    self.user.media.streams[i].as_mut().unwrap().pos += len;
                    Ok(len as u16)
                }
            }
            MmioGetInfo | MmioDescend | MmioAscend | MmioCreateChunk => {
                let flags = self.pop()?;
                let parent = if matches!(op, MmioDescend) {
                    self.ptr()?
                } else {
                    (0, 0)
                };
                let p = self.ptr()?;
                let h = self.pop()?;
                let i = h.wrapping_sub(0x5100) as usize;
                let Some(s) = self.user.media.streams.get(i).and_then(Option::as_ref) else {
                    return Ok(INVALID);
                };
                if matches!(op, MmioGetInfo) {
                    let mut b = [0; 66];
                    put(&mut b, 0, s.flags);
                    put(&mut b, 40, s.pos as u32);
                    if s.file.is_none() {
                        put(&mut b, 4, MEM);
                        put(&mut b, 16, s.bytes.len() as u32);
                        put(&mut b, 20, long(s.memory));
                        put(&mut b, 24, long(s.memory).wrapping_add(s.pos as u32));
                        for j in [28, 32] {
                            put(&mut b, j, long(s.memory).wrapping_add(s.bytes.len() as u32))
                        }
                    }
                    b[64..].copy_from_slice(&h.to_le_bytes());
                    self.buffer(p, b.len())?.copy_from_slice(&b);
                    return Ok(0);
                }
                let parent = if parent == (0, 0) {
                    None
                } else {
                    Some((
                        self.read32(parent, 12)? as usize,
                        self.read32(parent, 4)? as usize,
                    ))
                };
                let mut ck = [0; 20];
                ck.copy_from_slice(self.buffer(p, 20)?);
                let stream = self.user.media.streams[i].as_mut().unwrap();
                let result = if matches!(op, MmioDescend) {
                    stream.descend(&mut ck, parent, flags)
                } else {
                    stream.chunk(&mut ck, flags, matches!(op, MmioCreateChunk))
                };
                if result == 0 {
                    self.buffer(p, 20)?.copy_from_slice(&ck)
                }
                Ok(result)
            }
            _ => self.sound(op, host),
        }
    }
    fn sound(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        match op {
            OpenSound => {
                if !host.audio_available() || self.user.media.sound {
                    return Ok(0);
                }
                self.user.media.sound = true;
                self.user.media.accent = [120, 128, 0, 0];
                Ok(1)
            }
            StopSound | CloseSound => {
                if self.user.media.sound {
                    host.audio_stop();
                    self.user.media.notes.clear();
                    if matches!(op, CloseSound) {
                        self.user.media.sound = false
                    }
                }
                Ok(0)
            }
            StartSound => {
                let m = &mut self.user.media;
                if !m.sound {
                    return Ok(65535);
                }
                if !m.notes.is_empty() && !host.audio_submit(core::mem::take(&mut m.notes), true) {
                    return Ok(65535);
                }
                Ok(0)
            }
            SetVoiceAccent => {
                let tone = self.pop()?;
                let style = self.pop()?;
                let volume = self.pop()?;
                let tempo = self.pop()?;
                let voice = self.pop()?;
                if !self.user.media.sound || voice != 1 || tempo == 0 || volume > 255 {
                    return Ok(65535);
                }
                self.user.media.accent = [tempo, volume, style, tone];
                Ok(0)
            }
            SetVoiceNote => {
                let dots = self.pop()?;
                let length = self.pop()?;
                let note = self.pop()?;
                let voice = self.pop()?;
                let m = &mut self.user.media;
                if !m.sound || voice != 1 || length == 0 || note > 84 || dots > 3 {
                    return Ok(65535);
                }
                let [tempo, vol, style, _] = m.accent;
                let base = 48_000 * 240 / (tempo as usize * length as usize);
                let frames = base * 2 - (base >> dots);
                if m.notes.len() + frames * 2 > 48000 * 8 {
                    return Ok(65535);
                }
                let mut frequency = 32703u64;
                for _ in 1..note {
                    frequency = (frequency * 69433) >> 16
                }
                let period = (48_000_000 / frequency) as usize;
                let on = match style {
                    1 => frames / 2,
                    2 => frames,
                    _ => frames * 7 / 8,
                };
                for t in 0..frames {
                    let amp = if t >= on || note == 0 {
                        0
                    } else {
                        vol as i16 * 28
                    };
                    let x = if t % period < period / 2 { amp } else { -amp };
                    m.notes.extend([x, x]);
                }
                Ok(0)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
