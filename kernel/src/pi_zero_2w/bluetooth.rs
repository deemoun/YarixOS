//! H4 on the BCM2835 auxiliary UART. One bounded passive LE discovery
//! session per requested boot. The IRQ handler owns FIFO service.
use crate::{
    mm::mmio::MmioRegion,
    sync::{Event, Once, SpinLock},
    time::Instant,
};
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
        q.sent += 1;
        if q.sent == q.len {
            u.io.write32(IER, 1)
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
    fn command(&self, op: u16, args: &[u8], buf: &mut [u8; 255]) -> Result<usize> {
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
        self.command(0x2001, &[2, 0, 0, 0, 0, 0, 0, 0], &mut buf)?;
        self.command(0x200b, &[0, 0x60, 0, 0x30, 0, 0, 0], &mut buf)?;
        self.command(0x200c, &[1, 1], &mut buf)?;
        let result = self.scan(&mut buf);
        self.command(0x200c, &[0, 0], &mut buf)?;
        crate::info!("Bluetooth: scan complete, {} reports", result?);
        Ok(())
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
        })
        .map_err(|_| "already running")?;
    io.write32(32, 3);
    irq.write32(0x10, 1 << 29);
    let result = u.discover();
    irq.write32(0x1c, 1 << 29);
    io.write32(IER, 0);
    result
}
