//! One SDIO worker owns the firmware queues. The network stack only sees
//! Ethernet frames and never runs a sleeping transaction under its lock.
use super::{Backplane, Host, R1, READ, SIGNAL, STATUS, TRANSFER, WRITE};
use crate::{
    drivers::net::{self, NetDevice},
    sync::{Event, SpinLock},
    time::Instant,
};
use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use core::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering::*},
    time::Duration,
};
use yarixos_crypto::zeroize::Zeroize;
use yarix_brcm::{
    Bus, Result,
    sdpcm::{self, Packet},
};
pub(super) const CARD: u32 = 1 << 8;
static WAKE: Event = Event::new();
static RX: AtomicBool = AtomicBool::new(false);
const SDIO: u32 = 0x18002000;
const FRAME: u32 = 1 << 6;
pub(super) fn irq() {
    RX.store(true, Release);
    WAKE.set()
}
struct Device {
    mac: [u8; 6],
    link: AtomicBool,
    rx: SpinLock<VecDeque<Vec<u8>>>,
    tx: SpinLock<VecDeque<Vec<u8>>>,
    reserved: SpinLock<Option<Vec<u8>>>,
    lost: AtomicU64,
}
impl NetDevice for Device {
    fn name(&self) -> &str {
        "wlan0"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn mtu(&self) -> usize {
        1500
    }
    fn link_up(&self) -> bool {
        self.link.load(Acquire)
    }
    fn rx_dropped(&self) -> u64 {
        self.lost.load(Relaxed)
    }
    fn receive(&self, budget: usize, f: &mut dyn FnMut(&[u8])) -> usize {
        for i in 0..budget {
            let Some(frame) = self.rx.lock().pop_front() else {
                return i;
            };
            f(&frame)
        }
        budget
    }
    fn tx_slot(&self) -> Option<(*mut u8, usize)> {
        if !self.link_up() || self.tx.lock().len() >= 16 {
            return None;
        }
        let mut slot = self.reserved.lock();
        let buf = slot.get_or_insert_with(|| alloc::vec![0;1514]);
        Some((buf.as_mut_ptr(), buf.len()))
    }
    fn tx_commit(&self, len: usize) {
        if let Some(mut frame) = self.reserved.lock().take() {
            frame.truncate(len);
            self.tx.lock().push_back(frame);
        }
    }
    fn tx_flush(&self) {
        WAKE.set()
    }
}
struct Station<'a> {
    io: Backplane<'a>,
    seq: u8,
    tag: u16,
    limit: u8,
    more: bool,
    scan_done: bool,
    joining: bool,
    dev: Option<&'static Device>,
}
impl Host {
    fn fifo(&self, buf: &mut [u8], write: bool) -> Result<()> {
        for part in buf.chunks_mut(512) {
            let n = part.len() as u32;
            if n % 4 != 0 {
                return Err("unaligned FIFO transfer");
            }
            self.io.write32(4, (1 << 16) | n);
            let arg = (write as u32) << 31 | 2 << 28 | (n & 511);
            let r = self.command(53, arg, R1 | 32).map_err(|_| "FIFO command")?;
            if r & 0xcb00 != 0 {
                return Err("FIFO response");
            }
            self.wait(if write { WRITE } else { READ })
                .map_err(|_| "FIFO not ready")?;
            for word in part.chunks_exact_mut(4) {
                if write {
                    self.io
                        .write32(32, u32::from_le_bytes(word.try_into().unwrap()))
                } else {
                    word.copy_from_slice(&self.io.read32(32).to_le_bytes())
                }
            }
            self.wait(TRANSFER).map_err(|_| "FIFO timeout")?;
        }
        Ok(())
    }
}
impl Station<'_> {
    fn reg(&mut self, off: u32, val: Option<u32>) -> Result<u32> {
        let mut b = val.unwrap_or(0).to_le_bytes();
        self.io.transfer(SDIO + off, &mut b, val.is_some())?;
        Ok(u32::from_le_bytes(b))
    }
    fn wait(&mut self, end: Option<Instant>) -> Result<()> {
        let h = self.io.h;
        WAKE.reset();
        h.io.write32(SIGNAL, CARD);
        if !RX.load(Acquire)
            && !self
                .dev
                .is_some_and(|d| self.seq != self.limit && !d.tx.lock().is_empty() && end.is_none())
        {
            if let Some(end) = end {
                WAKE.wait_timeout(end.saturating_duration_since(Instant::now()));
            } else {
                WAKE.wait()
            }
        }
        h.io.write32(SIGNAL, 0);
        if RX.swap(false, AcqRel) {
            let bits = self.reg(0x20, None)?;
            self.reg(0x20, Some(bits))?;
            if bits & 0x80 != 0 {
                self.reg(0x40, Some(2))?;
            }
            self.more = bits & FRAME != 0;
        }
        Ok(())
    }
    fn rx(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.io.h.fifo(&mut buf[..12], false)?;
        let len = sdpcm::length(buf)?;
        if len == 0 {
            self.more = false;
            return Ok(0);
        }
        let padded = len.next_multiple_of(4);
        if padded > buf.len() {
            return Err("oversize receive frame");
        }
        self.io.h.fifo(&mut buf[12..padded], false)?;
        self.limit = buf[9];
        self.more = buf[6] != 0;
        Ok(len)
    }
    fn handle(&mut self, p: Packet<'_>) -> Result<()> {
        match p {
            Packet::Ethernet(frame) if (14..=1514).contains(&frame.len()) => {
                if let Some(d) = self.dev
                    && d.link_up()
                {
                    let mut q = d.rx.lock();
                    if q.len() < 32 {
                        q.push_back(frame.to_vec());
                        drop(q);
                        net::wake()
                    } else {
                        d.lost.fetch_add(1, Relaxed);
                    }
                }
            }
            Packet::Event {
                kind: 69,
                status,
                data,
                ..
            } => {
                if status == 8 {
                    if let Some(ssid) = sdpcm::scan_ssid(data) {
                        let name = core::str::from_utf8(ssid).unwrap_or("<binary>");
                        crate::info!("Wi-Fi: SSID {:?}", name);
                    }
                } else {
                    self.scan_done = true;
                    crate::info!("Wi-Fi: scan finished ({status})")
                }
            }
            Packet::Event {
                kind,
                status,
                flags,
                ..
            } if self.joining => {
                // Only the firmware supplicant KEYED event authorizes traffic.
                let keyed = kind == 46 && status == 6;
                if (keyed
                    || matches!(kind, 5 | 6 | 11 | 12)
                    || (kind == 16 && flags & 1 == 0)
                    || (kind == 46 && status == 8))
                    && let Some(d) = self.dev
                {
                    d.link.store(keyed, Release);
                    if !keyed {
                        d.tx.lock().clear();
                        d.rx.lock().clear();
                    }
                    net::wake();
                    crate::info!("Wi-Fi: WPA2 link {}", if keyed { "up" } else { "down" });
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn command(&mut self, cmd: u32, set: bool, args: &[u8], reply: &mut [u8]) -> Result<()> {
        self.tag = self.tag.wrapping_add(1);
        let n = 28 + args.len().max(reply.len());
        let mut tx = alloc::vec![0;n.next_multiple_of(4)];
        sdpcm::control(&mut tx[..n], self.seq, self.tag, cmd, set, args)?;
        self.seq = self.seq.wrapping_add(1);
        let r = self.io.h.fifo(&mut tx, true);
        tx.as_mut_slice().zeroize();
        r?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut buf = crate::fs::secrets::SecretBuf::zeroed(2048);
        while Instant::now() < deadline {
            if !self.more {
                self.wait(Some(deadline))?;
                if !self.more {
                    continue;
                }
            }
            let n = self.rx(buf.as_mut_slice())?;
            if n == 0 {
                continue;
            }
            match sdpcm::parse(&buf.as_slice()[..n])? {
                Packet::Reply { tag, failed, data } if tag == self.tag => {
                    if failed {
                        crate::warn!("Wi-Fi: firmware rejected command {cmd}");
                        return Err("firmware rejected request");
                    }
                    reply.copy_from_slice(data.get(..reply.len()).ok_or("short reply")?);
                    return Ok(());
                }
                p => self.handle(p)?,
            }
        }
        Err("command timeout")
    }
    fn set(&mut self, cmd: u32, data: &[u8]) -> Result<()> {
        self.command(cmd, true, data, &mut [])
    }
    fn var(&mut self, name: &str, value: &[u8]) -> Result<()> {
        let mut buf = name.as_bytes().to_vec();
        buf.push(0);
        buf.extend_from_slice(value);
        self.set(263, &buf)
    }
    fn join(&mut self, profile: &[u8]) -> Result<()> {
        let (ssid, key) = sdpcm::record(profile)?;
        // Infrastructure, AES-CCMP, open-system authentication and WPA2-PSK.
        for (cmd, value) in [(20, 1u32), (134, 4), (22, 0), (165, 128)] {
            self.set(cmd, &value.to_le_bytes())?
        }
        self.var("bsscfg:sup_wpa", &[0, 0, 0, 0, 1, 0, 0, 0])?;
        let mut pmk = crate::fs::secrets::SecretBuf::zeroed(68);
        let b = pmk.as_mut_slice();
        b[0] = key.len() as u8;
        b[2] = 1;
        b[4..4 + key.len()].copy_from_slice(key);
        self.set(268, b)?;
        let mut name = [0; 36];
        name[0] = ssid.len() as u8;
        name[4..4 + ssid.len()].copy_from_slice(ssid);
        self.joining = true;
        self.set(26, &name)
    }
    fn run(&mut self) -> Result<()> {
        self.reg(0x24, Some(0x200000f0))?;
        self.io
            .h
            .direct(0, 4, Some(7))
            .map_err(|_| "SDIO interrupt enable")?;
        let mut mac = [0; 6];
        self.command(262, false, b"cur_etheraddr\0", &mut mac)?;
        if mac == [0; 6] || mac[0] & 1 != 0 {
            return Err("invalid MAC");
        }
        let dev = Box::leak(Box::new(Device {
            mac,
            link: AtomicBool::new(false),
            rx: SpinLock::new(VecDeque::new()),
            tx: SpinLock::new(VecDeque::new()),
            reserved: SpinLock::new(None),
            lost: AtomicU64::new(0),
        }));
        self.dev = Some(dev);
        net::register(dev);
        super::super::radio::READY.set();
        let mut events = [0; 16];
        for e in [5, 6, 11, 12, 16, 46, 69] {
            events[e / 8] |= 1 << (e % 8)
        }
        self.var("event_msgs", &events)?;
        self.set(2, &[])?;
        let mut scan = [0; 72];
        scan[0] = 1;
        scan[4] = 1;
        scan[6] = 1;
        scan[44..50].fill(0xff);
        scan[50] = 2;
        scan[51] = 1;
        scan[52..68].fill(0xff);
        self.var("escan", &scan)?;
        let end = Instant::now() + Duration::from_secs(12);
        let mut buf = alloc::vec![0;2048];
        while !self.scan_done && Instant::now() < end {
            if !self.more {
                self.wait(Some(end))?;
                if !self.more {
                    continue;
                }
            }
            let n = self.rx(&mut buf)?;
            if n != 0 {
                self.handle(sdpcm::parse(&buf[..n])?)?
            }
        }
        if let Some(fs) = crate::fs::secret_volume()
            && let Ok(profile) = crate::fs::secrets::read(&*fs, "wifi")
        {
            self.join(profile.as_slice())?;
        } else {
            crate::info!("Wi-Fi: no saved profile");
        }
        loop {
            if !self.more {
                self.wait(None)?;
            }
            if self.more {
                let n = self.rx(&mut buf)?;
                if n != 0 {
                    self.handle(sdpcm::parse(&buf[..n])?)?
                }
            }
            // Drop the queue guard before sleeping on SDIO completion.
            let next = if self.limit != self.seq {
                dev.tx.lock().pop_front()
            } else {
                None
            };
            if let Some(frame) = next {
                let len = frame.len() + 16;
                sdpcm::header(&mut buf[..len], self.seq, 2)?;
                self.seq = self.seq.wrapping_add(1);
                buf[12..16].copy_from_slice(&[32, 0, 0, 0]);
                buf[16..len].copy_from_slice(&frame);
                buf[len..len.next_multiple_of(4)].fill(0);
                self.io.h.fifo(&mut buf[..len.next_multiple_of(4)], true)?;
                net::wake()
            }
        }
    }
}
pub(super) fn start(h: &Host) -> Result<()> {
    let mut station = Station {
        io: Backplane { h, window: None },
        seq: 0,
        tag: 0,
        limit: 1,
        more: false,
        scan_done: false,
        joining: false,
        dev: None,
    };
    let result = station.run();
    if let Some(d) = station.dev {
        d.link.store(false, Release);
        net::wake()
    }
    h.io.write32(SIGNAL, 0);
    h.io.write32(STATUS, CARD);
    result
}
