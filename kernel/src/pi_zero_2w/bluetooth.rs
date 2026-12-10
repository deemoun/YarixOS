//! H4 on the BCM2835 auxiliary UART. One bounded passive LE discovery
//! session per requested boot. The IRQ handler owns FIFO service.
mod classic;
use crate::{
    mm::mmio::MmioRegion,
    sync::{Event, Once, SpinLock},
    time::Instant,
};
pub(crate) use classic::{audio_active, play};
use core::time::Duration;
type Result<T> = core::result::Result<T, &'static str>;
const IO: usize = 0;
const IER: usize = 4;
const LSR: usize = 20;
struct Queue {
    rx: [u8; 1024],
    head: usize,
    count: usize,
    overflow: bool,
    tx: [u8; 260],
    sent: usize,
    len: usize,
}
struct Uart {
    io: MmioRegion,
    irq: MmioRegion,
    q: SpinLock<Queue>,
    ready: Event,
    drained: Event,
}
static PORT: Once<Uart> = Once::new();
pub fn interrupt() {
    let Some(u) = PORT.get() else { return };
    if u.irq.read32(4) & (1 << 29) == 0 {
        return;
    }
    let mut q = u.q.lock();
    // The mini UART has eight slots in each direction.
    for _ in 0..8 {
        let status = u.io.read32(LSR);
        q.overflow |= status & 2 != 0;
        if status & 1 == 0 {
            break;
        }
        let b = u.io.read32(IO) as u8;
        if q.count == q.rx.len() {
            q.overflow = true;
            continue;
        }
        let tail = (q.head + q.count) % q.rx.len();
        q.rx[tail] = b;
        q.count += 1;
    }
    if q.sent < q.len && u.io.read32(LSR) & 32 != 0 {
        u.io.write32(IO, q.tx[q.sent] as u32);
        let sent = q.sent;
        q.tx[sent] = 0;
        q.sent += 1;
        if q.sent == q.len {
            u.io.write32(IER, 1);
            u.drained.set();
        }
    }
    if q.count != 0 || q.overflow {
        u.ready.set()
    }
}
impl Uart {
    fn byte(&self, end: Instant) -> Result<u8> {
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("timeout");
            }
            {
                let mut q = self.q.lock();
                if q.overflow {
                    return Err("UART overrun");
                }
                if q.count > 0 {
                    let b = q.rx[q.head];
                    let head = q.head;
                    q.rx[head] = 0;
                    q.head = (q.head + 1) % q.rx.len();
                    q.count -= 1;
                    return Ok(b);
                }
                self.ready.reset();
            }
            if !self.ready.wait_timeout(left) {
                return Err("timeout");
            }
        }
    }
    fn event(&self, end: Instant, buf: &mut [u8; 255]) -> Result<(u8, usize)> {
        if self.byte(end)? != 4 {
            return Err("unexpected H4 packet");
        }
        let event = self.byte(end)?;
        let n = self.byte(end)? as usize;
        for b in &mut buf[..n] {
            *b = self.byte(end)?
        }
        Ok((event, n))
    }
    fn send(&self, op: u16, args: &[u8]) -> Result<()> {
        if args.len() > 255 {
            return Err("command too long");
        }
        {
            let mut q = self.q.lock();
            if q.sent != q.len {
                return Err("UART busy");
            }
            q.tx[..4].copy_from_slice(&[1, op as u8, (op >> 8) as u8, args.len() as u8]);
            q.tx[4..4 + args.len()].copy_from_slice(args);
            q.sent = 0;
            q.len = 4 + args.len();
            self.io.write32(IER, 3);
        }
        Ok(())
    }
    fn command(&self, op: u16, args: &[u8], buf: &mut [u8; 255]) -> Result<usize> {
        self.send(op, args)?;
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            let (kind, n) = self.event(end, buf)?;
            if kind == 0x3e {
                continue;
            }
            if kind != 14 || n < 4 || buf[1..3] != op.to_le_bytes() {
                return Err("invalid command completion");
            }
            if buf[3] != 0 {
                return Err("controller rejected command");
            }
            return Ok(n);
        }
    }
    fn discover(&self) -> Result<()> {
        let mut buf = [0; 255];
        self.command(0x0c03, &[], &mut buf)?;
        if self.command(0x1001, &[], &mut buf)? < 12 {
            return Err("short version");
        }
        crate::info!(
            "Bluetooth: HCI version {}, manufacturer {}",
            buf[4],
            u16::from_le_bytes([buf[8], buf[9]])
        );
        let mut patch = include_bytes!(concat!(env!("OUT_DIR"), "/bluetooth.hcd")).as_slice();
        if !patch.is_empty() {
            if buf[8..10] != [15, 0] {
                return Err("patch requires Broadcom controller");
            }
            self.command(0xfc2e, &[], &mut buf)?;
            crate::sched::sleep(Duration::from_millis(50));
            // The build script validates the entire HCD before embedding it.
            while !patch.is_empty() {
                let op = u16::from_le_bytes([patch[0], patch[1]]);
                let end = 3 + patch[2] as usize;
                self.command(op, &patch[3..end], &mut buf)?;
                patch = &patch[end..];
            }
            crate::sched::sleep(Duration::from_millis(250));
            self.command(0x0c03, &[], &mut buf)?;
            crate::info!("Bluetooth: controller patch applied");
        }
        self.command(
            0x0c01,
            &[0xff, 0xff, 0xfb, 0xff, 7, 0xf8, 0xbf, 0x3d],
            &mut buf,
        )?;
        for (arg, audio) in [
            ("pi-bt-a2dp", true),
            ("pi-bt-keyboard", false),
            ("pi-bt-audio", true),
        ] {
            if let Some(v) = crate::bootargs::value(arg) {
                return self.classic(peer_address(v)?, audio, &mut buf);
            }
        }
        let target = crate::bootargs::value("pi-bt-peer")
            .map(peer_address)
            .transpose()?;
        self.command(0x2001, &[3, 0, 0, 0, 0, 0, 0, 0], &mut buf)?;
        self.command(0x200b, &[0, 0x60, 0, 0x30, 0, 0, 0], &mut buf)?;
        self.command(0x200c, &[1, 1], &mut buf)?;
        let result = self.scan(&mut buf);
        self.command(0x200c, &[0, 0], &mut buf)?;
        crate::info!("Bluetooth: scan complete, {} reports", result?);
        if let Some(addr) = target {
            self.test_link(addr, &mut buf)?;
        }
        Ok(())
    }
    fn status(&self, op: u16, args: &[u8], buf: &mut [u8; 255]) -> Result<()> {
        self.send(op, args)?;
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            let (event, n) = self.event(end, buf)?;
            if event == 0x3e {
                continue;
            }
            if event != 15 || n != 4 || buf[0] != 0 || buf[2..4] != op.to_le_bytes() {
                return Err("command status error");
            }
            return Ok(());
        }
    }

    // Explicit opt-in link test. Never connect to arbitrary scan results.
    fn test_link(&self, addr: [u8; 6], buf: &mut [u8; 255]) -> Result<()> {
        let mut request = [
            0x60, 0, 0x30, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 24, 0, 40, 0, 0, 0, 0xf4, 1, 0, 0, 0, 0,
        ];
        request[6..12].copy_from_slice(&addr);
        self.status(0x200d, &request, buf)?;
        let end = Instant::now() + Duration::from_secs(8);
        let handle = loop {
            match self.event(end, buf) {
                Ok((0x3e, n)) if n >= 19 && buf[0] == 1 => {
                    if buf[1] != 0 || buf[5] != 0 || buf[6..12] != addr {
                        return Err("connection failed");
                    }
                    break [buf[2], buf[3]];
                }
                Ok(_) => continue,
                Err(e) => {
                    let _ = self.command(0x200e, &[], buf);
                    return Err(e);
                }
            }
        };
        self.status(0x0406, &[handle[0], handle[1], 0x13], buf)?;
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let (kind, n) = self.event(end, buf)?;
            if kind == 5 && n == 4 && buf[0] == 0 && buf[1..3] == handle {
                crate::info!("Bluetooth: LE link connected and disconnected");
                return Ok(());
            }
        }
    }
    fn scan(&self, buf: &mut [u8; 255]) -> Result<usize> {
        let end = Instant::now() + Duration::from_secs(5);
        let mut count = 0;
        while count < 64 {
            match self.event(end, buf) {
                Err("timeout") => break,
                Err(e) => return Err(e),
                Ok((0x3e, n)) if n >= 2 && buf[0] == 2 => {
                    let mut data = &buf[2..n];
                    for _ in 0..buf[1] {
                        if data.len() < 10 || data[8] > 31 {
                            return Err("invalid advertising report");
                        }
                        let size = data[8] as usize;
                        if size + 10 > data.len() {
                            return Err("short advertising report");
                        }
                        count += 1;
                        if let Some(name) = local_name(&data[9..9 + size]) {
                            crate::info!("Bluetooth: advertised name {name}");
                        }
                        crate::info!(
                            "Bluetooth: LE advertiser {count}, RSSI {}",
                            data[9 + size] as i8
                        );
                        data = &data[10 + size..];
                        if count == 64 {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(count)
    }
}
pub fn run() -> Result<()> {
    let soc = crate::dtb::get().find_path("/soc").ok_or("missing SoC")?;
    let aux = super::registers(soc, "brcm,bcm2835-aux", 8, None).ok_or("missing AUX")?;
    let io = super::registers(soc, "brcm,bcm2835-aux-uart", 0x2c, Some((1, 29)))
        .ok_or("missing mini UART")?;
    let irq = super::arm_irq(soc).ok_or("missing interrupt controller")?;
    aux.write32(4, aux.read32(4) | 1);
    io.write32(32, 0);
    io.write32(IER, 0);
    io.write32(12, 3);
    io.write32(8, 6);
    io.write32(40, 270); // 250 MHz / (8 * 271) ~= 115200
    let u = PORT
        .set(Uart {
            io,
            irq,
            q: SpinLock::new(Queue {
                rx: [0; 1024],
                head: 0,
                count: 0,
                overflow: false,
                tx: [0; 260],
                sent: 0,
                len: 0,
            }),
            ready: Event::new(),
            drained: Event::new(),
        })
        .map_err(|_| "already running")?;
    io.write32(32, 3);
    irq.write32(0x10, 1 << 29);
    let result = u.discover();
    irq.write32(0x1c, 1 << 29);
    io.write32(IER, 0);
    result
}

fn peer_address(value: &str) -> Result<[u8; 6]> {
    let mut parts = value.split(':');
    let mut addr = [0; 6];
    for byte in addr.iter_mut().rev() {
        let part = parts.next().ok_or("short peer address")?;
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid peer address");
        }
        *byte = u8::from_str_radix(part, 16).map_err(|_| "invalid peer address")?;
    }
    if parts.next().is_some() || addr == [0; 6] || addr == [255; 6] {
        return Err("invalid peer address");
    }
    Ok(addr)
}
fn local_name(mut payload: &[u8]) -> Option<&str> {
    while let Some((&len, rest)) = payload.split_first() {
        let (field, tail) = rest.split_at_checked(len as usize)?;
        let (&kind, value) = field.split_first()?;
        if matches!(kind, 8 | 9) && !value.is_empty() && value.iter().all(|b| matches!(b, 32..=126))
        {
            return core::str::from_utf8(value).ok();
        }
        payload = tail;
    }
    None
}
