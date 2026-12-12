//! Read once before the live desktop starts. No driver probes or disk writes.
use super::*;
use alloc::string::String;
use core::fmt::Write;

struct Row {
    bus: &'static str,
    address: String,
    kind: &'static str,
    ids: String,
    class: u32,
}
#[derive(Default)]
pub struct Inventory(Vec<Row>);
impl Inventory {
    pub fn pci(&mut self, address: String, ids: u32, class: u32) {
        let kind = match class >> 8 {
            0x0101 => "IDE",
            0x0106 => "SATA",
            0x0108 => "NVMe",
            0x0200 => "Ethernet",
            0x0280 => "Network",
            0x0300 => "VGA",
            0x0302 => "3D controller",
            0x0403 => "HD audio",
            0x0600 => "Host bridge",
            0x0601 => "ISA bridge",
            0x0604 => "PCI bridge",
            0x0c03 if class & 255 == 48 => "USB xHCI",
            0x0c03 => "USB controller",
            0x0c05 => "SMBus",
            0x0100 => "SCSI",
            0x0500 => "RAM controller",
            _ => "Other PCI",
        };
        self.add("PCI", address, kind, ids, class)
    }
    #[cfg(not(feature = "bios"))]
    pub fn usb(&mut self, i: usize, ids: u32, c: u8, s: u8, p: u8) {
        let kind = match (c, p) {
            (3, 1) => "Keyboard",
            (3, 2) => "Mouse",
            (3, _) => "HID",
            (8, _) => "Mass storage",
            (9, _) => "Hub",
            (1, _) => "Audio",
            (14, _) => "Camera",
            (224, _) => "Wireless",
            _ => "USB interface",
        };
        self.add(
            "USB",
            format!("Interface {i}"),
            kind,
            ids,
            u32::from_be_bytes([0, c, s, p]),
        )
    }
    fn add(
        &mut self,
        bus: &'static str,
        address: String,
        kind: &'static str,
        ids: u32,
        class: u32,
    ) {
        self.0.push(Row {
            bus,
            address,
            kind,
            ids: format!("{:04x}:{:04x}", ids as u16, ids >> 16),
            class,
        })
    }
}
pub struct Inspector {
    inventory: Inventory,
    id: Option<ClientId>,
    page: usize,
    rows: usize,
    summary: String,
    status: &'static str,
}
impl Inspector {
    pub fn scan(fw: &Firmware) -> Self {
        let mut inventory = Inventory::default();
        fw.devices(&mut inventory);
        inventory
            .0
            .sort_by(|a, b| a.bus.cmp(b.bus).then(a.address.cmp(&b.address)));
        let pci = inventory.0.iter().filter(|r| r.bus == "PCI").count();
        let usb = if cfg!(feature = "bios") {
            "BIOS  ·  USB devices unavailable".into()
        } else {
            format!("UEFI  ·  {} USB interfaces", inventory.0.len() - pci)
        };
        let summary = format!(
            "x86-64   /   {} × {}   /   {pci} PCI functions   /   {usb}",
            fw.size.0, fw.size.1
        );
        Self {
            inventory,
            id: None,
            page: 0,
            rows: ((fw.size.1 - 260) / 30).clamp(3, 12) as usize,
            summary,
            status: "Live session has no native PCI or USB drivers",
        }
    }
    fn pages(&self) -> usize {
        self.inventory.0.len().div_ceil(self.rows).max(1)
    }
    pub fn open(&mut self, wm: &mut Engine, fonts: Fonts, now: u64) {
        if let Some(id) = self.id.take() {
            wm.client_disconnected(now, id)
        }
        self.id = self.draw(wm, fonts, now);
    }
    pub fn event(&mut self, wm: &mut Engine, fonts: Fonts, now: u64, id: ClientId, event: &Event) {
        if self.id != Some(id) {
            return;
        }
        match *event {
            Event::CloseRequested { .. } => {
                wm.client_disconnected(now, id);
                self.id = None
            }
            Event::PointerButton {
                pressed: true,
                button: Button::Left,
                x,
                y,
                ..
            } if (14..48).contains(&y) => {
                let action = match x {
                    16..=116 => 0,
                    124..=224 => 1,
                    232..=380 => 2,
                    _ => return,
                };
                self.action(wm, fonts, now, action)
            }
            _ => (),
        }
    }
    pub fn action(&mut self, wm: &mut Engine, fonts: Fonts, now: u64, a: u16) {
        if self.id.is_none() {
            return;
        }
        match a {
            0 => self.page = self.page.saturating_sub(1),
            1 => self.page = (self.page + 1).min(self.pages() - 1),
            _ => self.status = self.export(),
        }
        self.draw(wm, fonts, now);
    }
    fn export(&self) -> &'static str {
        let mut report = format!(
            "YarixOS Hardware Inspector\n{}\nBus Address Vendor:Device Class Type NativeDriver\n",
            self.summary
        );
        for r in &self.inventory.0 {
            let _ = writeln!(
                report,
                "{} {} {} {:06x} {} unbound",
                r.bus, r.address, r.ids, r.class, r.kind
            );
        }
        report.push_str("End hardware report\n");
        // SAFETY: only access the debug console on a hypervisor with QEMU's
        // debugcon signature. Port E9 accepts individual bytes without waiting.
        unsafe {
            if core::arch::x86_64::__cpuid(1).ecx & (1 << 31) == 0 {
                return "Export requires a QEMU debug console";
            }
            let sig: u8;
            core::arch::asm!("in al,0xe9",out("al")sig);
            if sig != 0xe9 {
                return "Export unavailable. Start QEMU with -debugcon file:hardware.txt";
            }
            for b in report.bytes() {
                core::arch::asm!("out 0xe9,al",in("al")b)
            }
        }
        "Report sent to QEMU debug console"
    }
    fn draw(&self, wm: &mut Engine, fonts: Fonts, now: u64) -> Option<ClientId> {
        let (w, h) = (
            wm.screen_size().w.clamp(600, 766) as usize,
            156 + self.rows * 30,
        );
        let mut pixels = Pixels(vec![0xfff6f9fc; w * h]);
        let mut c = Canvas::new(&mut pixels.0, w as i32, h as i32, w)?;
        let mut cache = GlyphCache::new(96 * 1024);
        let ink = Color::rgb(25, 51, 76);
        let teal = Color::rgb(0, 100, 112);
        let mut label = |c: &mut Canvas, x, y, text: &str, color, mono| {
            draw_text(
                c,
                &mut cache,
                &TextStyle::new(if mono { fonts.mono } else { fonts.ui }, 14., color),
                Point::new(x, y),
                text,
            );
        };
        for (x, width, name) in [
            (16, 100, "F4   Previous"),
            (124, 100, "F5   Next"),
            (232, 148, "F6   Export report"),
        ] {
            c.fill_rect(yarixos_gfx::Rect::new(x, 14, width, 34), teal);
            label(&mut c, x + 10, 36, name, Color::rgb(255, 255, 255), false);
        }
        label(
            &mut c,
            w as i32 - 122,
            36,
            &format!("Page {} of {}", self.page + 1, self.pages()),
            ink,
            false,
        );
        label(&mut c, 16, 72, &self.summary, ink, false);
        c.fill_rect(
            yarixos_gfx::Rect::new(0, 84, w as i32, 30),
            Color::rgb(219, 234, 241),
        );
        let cols = [16, 66, 192, 306, 392, w as i32 - 80];
        for (x, t) in cols.into_iter().zip([
            "Bus",
            "Address",
            "Vendor : ID",
            "Class",
            "Device type",
            "Native",
        ]) {
            label(&mut c, x, 104, t, teal, false)
        }
        for (i, r) in self
            .inventory
            .0
            .iter()
            .skip(self.page * self.rows)
            .take(self.rows)
            .enumerate()
        {
            let y = 114 + i as i32 * 30;
            if i % 2 == 0 {
                c.fill_rect(
                    yarixos_gfx::Rect::new(0, y, w as i32, 30),
                    Color::rgb(255, 255, 255),
                )
            }
            for (j, (x, t)) in cols
                .into_iter()
                .zip([
                    r.bus,
                    &r.address,
                    &r.ids,
                    &format!("{:06x}", r.class),
                    r.kind,
                    "None",
                ])
                .enumerate()
            {
                label(&mut c, x, y + 20, t, ink, (1..4).contains(&j))
            }
        }
        label(&mut c, 16, h as i32 - 16, self.status, teal, false);
        if let Some(id) = self.id {
            wm.client_request(
                now,
                id,
                Request::Commit {
                    window: 1,
                    damage: Damage::from_rect(Rect::new(0, 0, w as i32, h as i32)),
                },
                &pixels,
            );
            Some(id)
        } else {
            window(wm, now, "Hardware Inspector", w, h, pixels)
        }
    }
}
