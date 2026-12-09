//! Zero 2 W radio pin routing. Only the boot thread changes GPIO functions.
use crate::{mm::mmio::MmioRegion, sched};
use core::time::Duration;

pub fn start() {
    let wifi = crate::bootargs::has("pi-wifi");
    let bt = crate::bootargs::has("pi-bt");
    if !wifi && !bt {
        return;
    }
    let Some(gpio) = crate::dtb::get()
        .find_path("/soc")
        .and_then(|soc| super::registers(soc, "brcm,bcm2835-gpio", 0x40, None))
    else {
        crate::warn!("Pi: no radio GPIO controller");
        return;
    };
    if bt {
        // ALT5 TXD1/RXD1, leave the PL011 console on GPIO14/15.
        for pin in [32, 33] {
            select(gpio, pin, 2)
        }
        power(gpio, 42);
        if sched::spawn("bt-hci", || {
            sched::sleep(Duration::from_millis(200));
            if let Err(e) = super::bluetooth::run() {
                crate::warn!("Bluetooth: {e}")
            }
        })
        .is_err()
        {
            crate::warn!("Bluetooth: worker unavailable")
        }
    }
    if wifi {
        if crate::bootargs::has("pi-sd") {
            crate::warn!("Wi-Fi: pi-sd owns SDHCI, skipping SDIO");
            return;
        }
        // ALT3 SD1 clock, command and four data lines.
        for pin in 34..=39 {
            select(gpio, pin, 7)
        }
        power(gpio, 41);
        if sched::spawn("wifi-sdio", || {
            sched::sleep(Duration::from_millis(200));
            if let Err(e) = super::sd::wifi() {
                crate::warn!("Wi-Fi: SDIO unavailable ({e:?})")
            }
        })
        .is_err()
        {
            crate::warn!("Wi-Fi: worker unavailable")
        }
    }
}
fn select(io: MmioRegion, pin: usize, function: u32) {
    let offset = 4 * (pin / 10);
    let shift = (pin % 10) * 3;
    io.write32(
        offset,
        (io.read32(offset) & !(7 << shift)) | (function << shift),
    );
}
fn power(io: MmioRegion, pin: usize) {
    io.write32(0x2c, 1 << (pin - 32));
    select(io, pin, 1);
    sched::sleep(Duration::from_millis(10));
    io.write32(0x20, 1 << (pin - 32));
}
