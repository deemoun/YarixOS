//! Zero 2 W radio pin routing. Only the boot thread changes GPIO functions.
use crate::{mm::mmio::MmioRegion, sched};
use core::time::Duration;

pub(super) static READY: crate::sync::Event = crate::sync::Event::new();
pub fn start() {
    let wifi = crate::bootargs::has("pi-wifi") && crate::bootargs::value("net") != Some("off");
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
        super::route(gpio, super::BOARD.bt_uart);
        power(gpio, super::BOARD.bt_enable);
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
        super::route(gpio, super::BOARD.sdio);
        power(gpio, super::BOARD.wifi_enable);
        if sched::spawn("wifi-sdio", || {
            sched::sleep(Duration::from_millis(200));
            if let Err(e) = super::sd::wifi() {
                crate::warn!("Wi-Fi: SDIO unavailable ({e:?})")
            }
            READY.set();
        })
        .is_err()
        {
            crate::warn!("Wi-Fi: worker unavailable")
        } else {
            READY.wait_timeout(Duration::from_secs(10));
        }
    }
}
fn power(io: MmioRegion, pin: usize) {
    let bank = 4 * (pin / 32);
    let bit = 1 << (pin % 32);
    io.write32(0x28 + bank, bit);
    super::select(io, pin, 1);
    sched::sleep(Duration::from_millis(10));
    io.write32(0x1c + bank, bit);
}
