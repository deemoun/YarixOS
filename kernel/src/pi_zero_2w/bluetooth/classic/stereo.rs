//! Outgoing AVDTP source, one SBC sink, single-packet signalling.
use super::*;
use crate::sync::Mutex;
use yarix_brcm::sbc::Encoder;
struct Stream {
    handle: u16,
    cid: u16,
    sequence: u16,
    timestamp: u32,
    next: Instant,
    encoder: Encoder,
}
static STREAM: Mutex<Option<Stream>> = Mutex::new(None);
pub(super) fn active() -> bool {
    STREAM.lock().is_some()
}
pub(super) fn play(mut pcm: &[u8], gain: u8) -> Result<()> {
    let uart = PORT.get().ok_or("no HCI")?;
    while !pcm.is_empty() {
        let mut guard = STREAM.lock();
        let s = guard.as_mut().ok_or("stream closed")?;
        let mut packet = [0; 237];
        packet[..2].copy_from_slice(&[128, 96]);
        packet[2..4].copy_from_slice(&s.sequence.to_be_bytes());
        packet[4..8].copy_from_slice(&s.timestamp.to_be_bytes());
        packet[8..12].copy_from_slice(b"YARX");
        let n = pcm.len().min(1024);
        let frames = n.div_ceil(256);
        packet[12] = frames as u8;
        for (i, chunk) in pcm[..n].chunks(256).enumerate() {
            packet[13 + i * 56..69 + i * 56].copy_from_slice(&s.encoder.encode(chunk, gain))
        }
        if s.next > Instant::now() {
            crate::sched::sleep_until(s.next)
        }
        uart.acl(s.handle, s.cid, &packet[..13 + frames * 56])?;
        s.timestamp = s.timestamp.wrapping_add(frames as u32 * 64);
        s.sequence = s.sequence.wrapping_add(1);
        s.next = Instant::now() + Duration::from_nanos(frames as u64 * 64 * 1000000000 / 48000);
        pcm = &pcm[n..]
    }
    Ok(())
}
impl Uart {
    fn signal<'a>(&self, h: u16, cid: u16, req: &[u8], buf: &'a mut [u8; 255]) -> Result<&'a [u8]> {
        self.acl(h, cid, req)?;
        let (kind, id, n) = self.packet(Instant::now() + Duration::from_secs(4), buf)?;
        if kind != 2
            || id & 4095 != h
            || n < 6
            || word(buf) as usize + 4 != n
            || word(&buf[2..]) != 64
            || buf[4] != req[0] | 2
            || buf[5] != req[1]
        {
            return Err("AVDTP request rejected");
        }
        Ok(&buf[6..n])
    }
    pub(super) fn stereo(&self, h: u16) -> Result<()> {
        let cid = self.channel(h, 0, 25)?;
        let mut b = [0; 255];
        let endpoints = self.signal(h, cid, &[16, 1], &mut b)?;
        let sink = endpoints
            .chunks_exact(2)
            .find(|s| s[0] & 2 == 0 && s[0] >= 4 && s[1] >> 3 == 1)
            .ok_or("no free audio sink")?[0]
            & 252;
        let mut caps = self.signal(h, cid, &[32, 2, sink], &mut b)?;
        let mut compatible = false;
        while caps.len() >= 2 {
            let end = caps[1] as usize + 2;
            let c = caps.get(..end).ok_or("truncated capabilities")?;
            if c.len() == 8
                && c[..4] == [7, 6, 0, 0]
                && c[4] & 0x12 == 0x12
                && c[5] & 0x1a == 0x1a
                && c[6] <= 24
                && c[7] >= 24
            {
                compatible = true
            }
            caps = &caps[end..]
        }
        if !compatible {
            return Err("unsupported SBC configuration");
        }
        self.signal(
            h,
            cid,
            &[48, 3, sink, 4, 1, 0, 7, 6, 0, 0, 0x12, 0x1a, 24, 24],
            &mut b,
        )?;
        self.signal(h, cid, &[64, 6, sink], &mut b)?;
        let media = self.channel(h, 1, 25)?;
        self.signal(h, cid, &[80, 7, sink], &mut b)?;
        *STREAM.lock() = Some(Stream {
            handle: h,
            cid: media,
            sequence: 0,
            timestamp: 0,
            next: Instant::now(),
            encoder: Encoder::new(),
        });
        crate::info!("Bluetooth: A2DP stereo ready");
        let result = (|| {
            if crate::bootargs::has("pi-input-test") {
                play(&[0; 256], 0)?
            }
            // Disconnect, reconfiguration or remote suspend ends this stream.
            self.packet(Instant::now() + Duration::from_secs(86400), &mut b)?;
            Err("stream stopped")
        })();
        *STREAM.lock() = None;
        result
    }
}
