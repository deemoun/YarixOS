//! One explicitly selected BR/EDR peer. Reject input before authenticated encryption.
use super::*;
mod stereo;
use crate::drivers::input::{self, DeviceKind, InputDeviceInfo};
use crate::fs::secrets;
use alloc::collections::VecDeque;
use yarixos_crypto::zeroize::Zeroize;
static AUDIO: SpinLock<Option<VecDeque<u8>>> = SpinLock::new(None);
static SPACE: Event = Event::new();
pub(crate) fn audio_active() -> bool {
    stereo::active() || AUDIO.lock().is_some()
}
pub(crate) fn play(pcm: &[u8], gain: u8) -> Result<()> {
    if stereo::active() {
        return stereo::play(pcm, gain);
    }
    let mut frames = pcm.chunks(24).peekable();
    while frames.peek().is_some() {
        {
            let mut state = AUDIO.lock();
            let q = state.as_mut().ok_or("audio disconnected")?;
            for chunk in frames.by_ref().take(1600 - q.len()) {
                let sum: i32 = chunk
                    .chunks_exact(2)
                    .map(|x| i16::from_le_bytes([x[0], x[1]]) as i32)
                    .sum();
                q.push_back((sum * gain.min(100) as i32 / (12 * 256 * 100)) as i8 as u8);
            }
            if frames.peek().is_none() {
                break;
            }
            SPACE.reset();
        }
        if !SPACE.wait_timeout(Duration::from_secs(1)) {
            return Err("audio stalled");
        }
    }
    Ok(())
}
fn word(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
impl Uart {
    pub(super) fn classic(&self, addr: [u8; 6], audio: bool, b: &mut [u8; 255]) -> Result<()> {
        let fs = crate::fs::secret_volume().ok_or("no credential volume")?;
        let music = crate::bootargs::value("pi-bt-a2dp").is_some();
        if music {
            // Broadcom Update UART Baud Rate, 250MHz / (8*34).
            self.command(0xfc18, &[0, 0, 0, 16, 14, 0], b)?;
            self.io.write32(40, 33);
        }
        let ssp = crate::bootargs::has("pi-bt-ssp");
        if ssp {
            self.command(0x0c56, &[1], b)?;
        }
        let name = alloc::format!(
            "{}_{:012x}",
            if ssp { "ssp" } else { "bt" },
            u64::from_le_bytes([addr[0], addr[1], addr[2], addr[3], addr[4], addr[5], 0, 0])
        );
        let key = secrets::read(&*fs, &name).ok();
        let pin = secrets::read(&*fs, "bt_pin").ok();
        if !ssp && key.is_none() && pin.is_none() {
            return Err("set Bluetooth PIN first");
        }
        let mut req = [0; 13];
        req[..6].copy_from_slice(&addr);
        req[6..].copy_from_slice(&[0x18, 0xcc, 1, 0, 0, 0, 1]);
        self.status(0x405, &req, b)?;
        let end = Instant::now() + Duration::from_secs(45);
        let mut link = None;
        let mut authenticated = false;
        let mut pending = secrets::SecretBuf::zeroed(16);
        let mut save = false;
        let handle = loop {
            let (ev, n) = self.event(end, b)?;
            let p = &b[..n];
            match ev {
                3 if n == 11 && p[0] == 0 && p[3..9] == addr && p[9] == 1 && link.is_none() => {
                    link = Some(word(&p[1..]));
                    self.send(0x411, &p[1..3])?;
                }
                // DisplayOnly with MITM protection and dedicated bonding.
                0x31 if ssp && p == addr => {
                    let mut reply = [0; 9];
                    reply[..6].copy_from_slice(&addr);
                    reply[8] = 3;
                    self.send(0x42b, &reply)?;
                }
                0x3b if ssp && n == 10 && p[..6] == addr => {
                    let pass = u32::from_le_bytes(p[6..10].try_into().unwrap());
                    if pass > 999999 {
                        return Err("invalid pairing passkey");
                    }
                    let mut prompt = alloc::format!(
                        "Enter {pass:06} on the Bluetooth keyboard and press Enter.\r\n"
                    )
                    .into_bytes();
                    crate::console::write_bytes(&prompt);
                    prompt.as_mut_slice().zeroize();
                    b.zeroize();
                }
                0x33 if ssp && n == 10 && p[..6] == addr => {
                    self.send(0x42d, &addr)?;
                    return Err("refusing unauthenticated confirmation");
                }
                0x36 if ssp && n == 7 && p[1..] == addr && p[0] != 0 => {
                    return Err("simple pairing failed");
                }
                0x16 if ssp => return Err("legacy PIN downgrade refused"),
                0x17 | 0x16 if n == 6 && p == addr => {
                    let mut reply = [0; 23];
                    reply[..6].copy_from_slice(&addr);
                    if ev == 0x17 {
                        if let Some(k) = &key
                            && k.as_slice().len() == 16
                        {
                            reply[6..22].copy_from_slice(k.as_slice());
                            self.send(0x40b, &reply[..22])?;
                        } else {
                            self.send(0x40c, &addr)?
                        }
                    } else if let Some(pin) = &pin
                        && (1..=16).contains(&pin.as_slice().len())
                    {
                        let len = pin.as_slice().len();
                        reply[6] = len as u8;
                        reply[7..7 + len].copy_from_slice(pin.as_slice());
                        self.send(0x40d, &reply)?;
                    } else {
                        return Err("PIN unavailable");
                    }
                    reply.zeroize();
                }
                0x18 if n == 23 && p[..6] == addr => {
                    if (ssp && !matches!(p[22], 5 | 8)) || (!ssp && p[22] != 0) {
                        return Err("unexpected link key type");
                    }
                    pending.as_mut_slice().copy_from_slice(&p[6..22]);
                    save = true;
                    b.zeroize();
                }
                6 if n == 3 && p[0] == 0 && Some(word(&p[1..])) == link => {
                    authenticated = true;
                    self.send(0x413, &[p[1], p[2], 1])?
                }
                8 if n == 4
                    && authenticated
                    && p[0] == 0
                    && p[3] != 0
                    && Some(word(&p[1..])) == link =>
                {
                    break word(&p[1..]);
                }
                14 if n >= 4 && p[3] == 0 => (),
                15 if n == 4 && p[0] == 0 => (),
                5 | 3 | 6 | 8 | 14 | 15 => return Err("pairing failed"),
                _ => (),
            }
        };
        if ssp && !save && key.is_none() {
            return Err("missing authenticated key");
        }
        if save {
            secrets::write(&*fs, &name, pending.as_slice()).map_err(|_| "bond save failed")?
        }
        drop(pin);
        drop(key);
        drop(pending);
        crate::info!("Bluetooth: encrypted Classic link");
        if music {
            return self.stereo(handle);
        }
        if audio {
            let result = self.voice(handle, b);
            *AUDIO.lock() = None;
            SPACE.set();
            result
        } else {
            self.keyboard(handle)
        }
    }
    fn raw(&self, data: &[u8]) -> Result<()> {
        let mut q = self.q.lock();
        if q.sent != q.len {
            self.drained.reset();
            drop(q);
            if !self.drained.wait_timeout(Duration::from_secs(1)) {
                return Err("UART stalled");
            }
            q = self.q.lock();
        }
        q.tx[..data.len()].copy_from_slice(data);
        q.sent = 0;
        q.len = data.len();
        self.io.write32(IER, 3);
        Ok(())
    }
    fn packet(&self, end: Instant, out: &mut [u8; 255]) -> Result<(u8, u16, usize)> {
        loop {
            let kind = self.byte(end)?;
            let low = self.byte(end)?;
            if kind == 4 {
                let n = self.byte(end)? as usize;
                for x in &mut out[..n] {
                    *x = self.byte(end)?
                }
                if matches!(low, 5 | 8 | 16) {
                    return Err("link changed");
                }
                continue;
            }
            if !matches!(kind, 2 | 3) {
                return Err("bad H4");
            }
            let id = u16::from_le_bytes([low, self.byte(end)?]);
            let n = self.byte(end)? as usize;
            if kind == 2 && self.byte(end)? != 0 {
                return Err("oversized ACL");
            }
            for x in &mut out[..n] {
                *x = self.byte(end)?
            }
            return Ok((kind, id, n));
        }
    }
    fn voice(&self, h: u16, b: &mut [u8; 255]) -> Result<()> {
        // Linear signed 8-bit host samples, CVSD air coding. Pace from duplex SCO.
        let mut req = [0; 17];
        req[..2].copy_from_slice(&h.to_le_bytes());
        req[2..6].copy_from_slice(&8000u32.to_le_bytes());
        req[6..10].copy_from_slice(&8000u32.to_le_bytes());
        req[10..].copy_from_slice(&[255, 255, 64, 0, 255, 7, 0]);
        self.status(0x428, &req, b)?;
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let (ev, n) = self.event(end, b)?;
            if ev == 0x2c && n == 17 && b[0] == 0 && b[16] == 2 {
                break;
            }
            if matches!(ev, 5 | 8 | 0x2c) {
                return Err("SCO failed");
            }
        }
        let sco = word(&b[1..]);
        let mut tx = [0; 259];
        tx[..3].copy_from_slice(&[3, b[1], b[2]]);
        *AUDIO.lock() = Some(VecDeque::with_capacity(1600));
        crate::info!("Bluetooth: SCO voice ready");
        loop {
            let (kind, id, n) = self.packet(Instant::now() + Duration::from_secs(2), b)?;
            if kind != 3 || id & 4095 != sco || n == 0 {
                continue;
            }
            tx[3] = n as u8;
            {
                let mut s = AUDIO.lock();
                let q = s.as_mut().ok_or("voice stopped")?;
                for sample in &mut tx[4..4 + n] {
                    *sample = q.pop_front().unwrap_or(0)
                }
            }
            SPACE.set();
            self.raw(&tx[..4 + n])?;
        }
    }
    fn acl(&self, h: u16, cid: u16, data: &[u8]) -> Result<()> {
        let mut frame = [0; 260];
        let n = data.len();
        if n > 251 {
            return Err("ACL too long");
        }
        frame[..9].copy_from_slice(&[
            2,
            h as u8,
            (h >> 8) as u8 | 32,
            (n + 4) as u8,
            0,
            n as u8,
            0,
            cid as u8,
            (cid >> 8) as u8,
        ]);
        frame[9..9 + n].copy_from_slice(data);
        self.raw(&frame[..9 + n])
    }
    fn channel(&self, h: u16, i: usize, psm: u8) -> Result<u16> {
        let mut b = [0; 255];
        let end = Instant::now() + Duration::from_secs(15);
        let mut remote = 0;
        let local = 64 + i as u8;
        let id = 1 + 2 * i as u8;
        self.acl(h, 1, &[2, id, 4, 0, psm, 0, local, 0])?;
        let (mut inbound, mut outbound) = (false, false);
        while !(inbound && outbound) {
            let (kind, handle, n) = self.packet(end, &mut b)?;
            if kind != 2
                || handle & 4095 != h
                || n < 8
                || word(&b) as usize + 4 != n
                || word(&b[2..]) != 1
                || word(&b[6..]) as usize + 8 != n
            {
                return Err("bad L2CAP signal");
            }
            let p = &b[8..n];
            match b[4] {
                3 if b[5] == id && p.len() == 8 && word(&p[2..]) == local as u16 => {
                    if word(&p[4..]) == 1 {
                        continue;
                    }
                    if word(&p[4..]) != 0 || word(p) < 64 {
                        return Err("HID channel refused");
                    }
                    remote = word(p);
                    self.acl(h, 1, &[4, id + 1, 8, 0, p[0], p[1], 0, 0, 1, 2, 128, 0])?;
                }
                4 if p.len() >= 4
                    && word(p) == local as u16
                    && remote != 0
                    && word(&p[2..]) == 0 =>
                {
                    let [a, c] = remote.to_le_bytes();
                    self.acl(h, 1, &[5, b[5], 6, 0, a, c, 0, 0, 0, 0])?;
                    inbound = true;
                }
                5 if b[5] == id + 1
                    && p.len() >= 6
                    && word(p) == local as u16
                    && word(&p[4..]) == 0 =>
                {
                    outbound = true
                }
                10 if p.len() == 2 => self.acl(h, 1, &[11, b[5], 4, 0, p[0], p[1], 1, 0])?,
                _ => return Err("unsupported L2CAP signal"),
            }
        }
        Ok(remote)
    }
    fn keyboard(&self, h: u16) -> Result<()> {
        let remote = [self.channel(h, 0, 17)?, self.channel(h, 1, 19)?];
        let mut b = [0; 255];
        let end = Instant::now() + Duration::from_secs(15);
        self.acl(h, remote[0], &[0x70])?;
        let (kind, id, n) = self.packet(end, &mut b)?;
        if kind != 2 || id & 4095 != h || &b[..n] != [1, 0, 64, 0, 0] {
            return Err("boot protocol refused");
        }
        let k = DeviceKind::Keyboard;
        let dev = input::register_device(InputDeviceInfo {
            id: 0,
            kind: k,
            name: "Bluetooth keyboard".into(),
            keys: 104,
            abs: [None, None],
            ids: (5, 0, 0, 0),
        });
        crate::info!("Bluetooth: keyboard ready");
        let mut old = [0; 8];
        let result = loop {
            let (kind, id, n) =
                match self.packet(Instant::now() + Duration::from_secs(86400), &mut b) {
                    Ok(v) => v,
                    Err(e) => break Err(e),
                };
            if kind == 2
                && id & 4095 == h
                && id >> 12 == 2
                && n == 13
                && b[..5] == [9, 0, 65, 0, 0xa1]
            {
                if super::super::usb::publish(k, dev, &mut old, &b[5..13])
                    && crate::bootargs::has("pi-input-test")
                {
                    crate::info!("Bluetooth: key delivered");
                }
            }
        };
        super::super::usb::publish(k, dev, &mut old, &[0; 8]);
        result
    }
}
