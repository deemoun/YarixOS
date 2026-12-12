//! Local media handlers and blocking codec operations. GUI callers use yarix_sdk::media.
use crate::{
    Error,
    channel::Channel,
    fs,
    process::{Command, Process},
};
use alloc::{format, string::String, vec::Vec};

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "ogg", "oga", "opus", "aac", "m4a", "mp2", "aif", "aiff",
];
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4"];
pub const SAMPLE_RATE: u64 = 48_000;
pub const MP3_RATES: [u32; 4] = [320, 256, 192, 128];
pub const DEFAULT_MP3_RATE: u32 = MP3_RATES[0];

pub fn open_video(path: &str) -> crate::Result<Process> {
    Command::new("/bin/player")
        .arg(&crate::env::absolute(path))
        .spawn()
}
pub fn open_audio(path: &str) -> crate::Result<Process> {
    crate::launch::open_with("com.yarixos.yarixamp", path)
}

pub type Result<T = ()> = core::result::Result<T, &'static str>;

// Drain stdout with backpressure. Closing the reader also stops the codec on app exit.
fn stream(path: &str, args: &[&str], mut consume: impl FnMut(&[u8]) -> Result) -> Result {
    let (rx, tx) = Channel::create().map_err(|_| "No audio channel")?;
    let (input, stdin) = Channel::create().map_err(|_| "No input channel")?;
    drop(input);
    let child = Command::new("/bin/audiocodec")
        .arg(path)
        .args(args.iter().copied())
        .handle(stdin.into_handle())
        .handle(tx.into_handle())
        .spawn()
        .map_err(|_| "Codec launch failed")?;
    let mut bytes = Vec::with_capacity(4608);
    let mut handles = Vec::new();
    let outcome = loop {
        match rx.recv(&mut bytes, &mut handles, None) {
            Ok(()) => {
                if let Err(e) = consume(&bytes) {
                    break Err(e);
                }
            }
            Err(Error::PEER_CLOSED) => break Ok(()),
            Err(_) => break Err("Audio channel failed"),
        }
    };
    if outcome.is_err() {
        let _ = child.kill();
    }
    let status = child.wait();
    outcome?;
    match status {
        Ok(0) => Ok(()),
        Ok(2) => Err("Cannot open input file"),
        Ok(4) => Err("Unreadable or unsupported format"),
        Ok(5 | 6) => Err("Missing or unsupported audio codec"),
        Ok(7) => Err("MP3 encoder unavailable"),
        Ok(14) => Err("Cannot seek in this file"),
        _ => Err("Cannot decode this file"),
    }
}

/// Create a new tagged MP3. Never replace an existing file.
pub fn encode_mp3(path: &str, dest: &str, rate: u32) -> Result {
    if !MP3_RATES.contains(&rate) {
        return Err("Unsupported MP3 bitrate");
    }
    let file = fs::File::create_new(dest).map_err(|_| "Choose a new writable filename")?;
    let result = stream(path, &[&format!("{rate}")], |data| {
        file.write_all(data)
            .map_err(|_| "Write failed; check free space")
    })
    .and_then(|_| file.sync_all().map_err(|_| "Cannot sync output"));
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

/// Stream stereo S16 PCM at 48 kHz. Each callback borrows the same reusable
/// buffer and receives the total duration in microseconds (zero if unknown).
/// Returning an error cancels decoding and reaps the worker.
pub fn decode(
    path: &str,
    start_seconds: u64,
    mut consume: impl FnMut(u64, &mut [i16]) -> Result,
) -> Result {
    if start_seconds > i32::MAX as u64 {
        return Err("Invalid seek position");
    }
    let mut duration = None;
    let mut samples = Vec::with_capacity(2304);
    stream(path, &["play", &format!("{start_seconds}")], |data| {
        let Some(us) = duration else {
            duration = Some(u64::from_le_bytes(
                data.try_into().map_err(|_| "Bad audio header")?,
            ));
            return Ok(());
        };
        if data.len() % 4 != 0 {
            return Err("Invalid stereo samples");
        }
        samples.clear();
        samples.extend(
            data.chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]])),
        );
        consume(us, &mut samples)
    })
}

/// Source properties before resampling. Missing stream fields are zero or empty.
/// Attached album covers are excluded from the video dimensions.
#[derive(Clone, Debug)]
pub struct Info {
    pub duration_us: u64,
    pub sample_rate: u32,
    pub channels: u32,
    pub width: u32,
    pub height: u32,
    pub audio_codec: String,
    pub video_codec: String,
    pub title: String,
    pub artist: String,
    pub album: String,
}

fn parse_info(data: &[u8]) -> Option<Info> {
    let mut fields = data.get(..28)?.chunks_exact(4);
    let mut word = || Some(u32::from_le_bytes(fields.next()?.try_into().ok()?));
    if word()? != 1 {
        return None;
    }
    let mut strings = core::str::from_utf8(&data[28..])
        .ok()?
        .split_terminator('\0');
    if !data.ends_with(&[0]) {
        return None;
    }
    let info = Info {
        sample_rate: word()?,
        channels: word()?,
        width: word()?,
        height: word()?,
        duration_us: u64::from_le_bytes(data[20..28].try_into().ok()?),
        audio_codec: strings.next()?.into(),
        video_codec: strings.next()?.into(),
        title: strings.next()?.into(),
        artist: strings.next()?.into(),
        album: strings.next()?.into(),
    };
    strings.next().is_none().then_some(info)
}

/// Inspect source streams without opening a window or audio device. Blocks.
pub fn probe(path: &str) -> Result<Info> {
    let mut data = Vec::new();
    stream(path, &["info"], |chunk| {
        if data.len() + chunk.len() > 16 * 1024 {
            return Err("Oversized media information");
        }
        data.extend_from_slice(chunk);
        Ok(())
    })?;
    parse_info(&data).ok_or("Invalid media information")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_distinguishes_empty_tags_from_truncated_records() {
        let mut data = Vec::new();
        for word in [1u32, 44100, 2, 320, 180] {
            data.extend_from_slice(&word.to_le_bytes());
        }
        data.extend_from_slice(&18000000u64.to_le_bytes());
        data.extend_from_slice(b"aac\0h264\0\0\0\0");
        let info = parse_info(&data).unwrap();
        assert_eq!(
            (
                info.sample_rate,
                info.channels,
                info.width,
                info.height,
                info.duration_us
            ),
            (44100, 2, 320, 180, 18000000)
        );
        assert_eq!(info.video_codec, "h264");
        assert_eq!(info.album, "");
        for n in 0..data.len() {
            assert!(parse_info(&data[..n]).is_none());
        }
        data[0] = 2;
        assert!(parse_info(&data).is_none());
    }
}
