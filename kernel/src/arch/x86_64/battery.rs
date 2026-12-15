//! Copy supported battery AML before leaving the firmware mapping.
//! Only the bounded _BST interpreter can request a read from the EC.
mod aml;
pub(super) mod ec;
use crate::once::Once;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use yarixos_abi::hardware as hw;
const UNKNOWN: u32 = u32::MAX;
#[derive(Clone, Copy)]
pub struct Battery {
    id: [u8; 4],
    state: u32,
    remaining: u32,
    full: u32,
    unit: u32,
    voltage: u32,
    rate: u32,
}
impl Battery {
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.id).unwrap_or("BAT?")
    }
    pub fn percent(&self) -> Option<u32> {
        if self.remaining == UNKNOWN || matches!(self.full, 0 | UNKNOWN) {
            return None;
        }
        Some(
            ((self.remaining as u64 * 100 + self.full as u64 / 2) / self.full as u64).min(100)
                as u32,
        )
    }
    pub fn node(&self, id: u32) -> hw::Node {
        let mut d = hw::Device {
            category: hw::BATTERY,
            first: self.percent().unwrap_or(UNKNOWN),
            second: self.state,
            ids: self.voltage,
            blocks: (self.rate as u64) << 32 | self.unit as u64,
            ..hw::Device::EMPTY
        };
        d.name[..4].copy_from_slice(&self.id);
        hw::Node::new(
            d,
            id,
            hw::BUS_PLATFORM,
            if self.state == UNKNOWN {
                hw::DETECTED
            } else {
                hw::BOUND
            },
            "ACPI battery",
        )
    }
}
#[derive(Default)]
pub struct Batteries([Option<Battery>; 4], pub(super) ec::Controller);
pub static BATTERIES: Once<Batteries> = Once::new();
impl Batteries {
    pub fn iter(&self) -> impl Iterator<Item = &Battery> {
        self.0.iter().flatten()
    }
    pub fn scan(&mut self, aml: &[u8]) {
        let mut budget = aml.len().saturating_mul(4);
        for (i, b) in aml.windows(2).enumerate() {
            if b != [0x5b, 0x82] {
                continue;
            }
            let Some((body, _)) = package(&aml[i + 2..]) else {
                continue;
            };
            if body.len() > budget {
                break;
            }
            budget -= body.len();
            let Some((id, body)) = device_name(body) else {
                continue;
            };
            if !body.windows(4).any(|w| w == b"_HID") {
                continue;
            }
            let Some(hid) = value(body, b"_HID") else {
                continue;
            };
            if hid.starts_with(b"\x0dPNP0C0D\0") || hid.starts_with(&[12, 0x41, 0xd0, 0x0c, 0x0d]) {
                if LID.set(id).is_ok() {
                    if let Some((v, _)) = value(body, b"_LID").and_then(integer) {
                        LID_STATE.store(usize::from(v != 0), Relaxed);
                    } else if let Some(program) = aml::Program::parse(body, true) {
                        let _ = PROGRAMS[4].set(program);
                    }
                }
                continue;
            }
            if !hid.starts_with(b"\x0dPNP0C0A\0") && !hid.starts_with(&[12, 0x41, 0xd0, 0x0c, 0x0a])
            {
                continue;
            }
            if let Some(sta) = value(body, b"_STA").and_then(integer)
                && sta.0 & 0x11 != 0x11
            {
                continue;
            }
            let info = numbers::<4>(body, b"_BIX")
                .map(|v| (v[1], v[3]))
                .or_else(|| numbers::<3>(body, b"_BIF").map(|v| (v[0], v[2])));
            let (unit, full) = info.unwrap_or((UNKNOWN, UNKNOWN));
            let [state, rate, remaining, voltage] =
                numbers::<4>(body, b"_BST").unwrap_or([UNKNOWN; 4]);
            let item = Battery {
                id,
                state,
                remaining,
                full,
                unit,
                voltage,
                rate,
            };
            if let Some(place) = self.0.iter_mut().find(|v| v.is_none()) {
                *place = Some(item);
                if let Some(program) = aml::Program::compile(body) {
                    let i = self.iter().count() - 1;
                    let _ = PROGRAMS[i].set(program);
                }
            } else {
                break;
            }
        }
    }
}
fn device_name(mut b: &[u8]) -> Option<([u8; 4], &[u8])> {
    while matches!(b.first(), Some(0x5c | 0x5e)) {
        b = &b[1..]
    }
    let (n, b) = match *b.first()? {
        0x2e => (2, &b[1..]),
        0x2f => (*b.get(1)? as usize, &b[2..]),
        _ => (1, b),
    };
    let id: [u8; 4] = b.get(n.checked_sub(1)? * 4..n * 4)?.try_into().ok()?;
    if !id
        .iter()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
    {
        return None;
    }
    Some((id, &b[n * 4..]))
}
mod objects;
use objects::{integer, numbers, package, value};
static PROGRAMS: [Once<aml::Program>; 5] = [const { Once::new() }; 5];
static NEXT: AtomicU64 = AtomicU64::new(u64::MAX);
static INDEX: AtomicUsize = AtomicUsize::new(0);
static PENDING: AtomicUsize = AtomicUsize::new(0);
static CACHE: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
static READINGS: [[AtomicU64; 2]; 4] = [const { [const { AtomicU64::new(u64::MAX) }; 2] }; 4];
pub fn active() -> bool {
    NEXT.load(Relaxed) != u64::MAX
}
pub fn init() {
    if PROGRAMS.iter().any(Once::is_ready) {
        NEXT.store(0, Relaxed);
    }
}
pub fn capacity(i:usize, cell:Battery)->hw::Node {
    let live=PROGRAMS[i].is_ready();
    let current=if live{READINGS[i][1].load(Acquire) as u32}else{cell.remaining};
    let rate=if live{(READINGS[i][0].load(Acquire)>>32) as u32}else{cell.rate};
    let d=hw::Device{category:hw::BATTERY_CAPACITY,first:current,second:cell.full,
        ids:cell.unit,blocks:rate as u64,..hw::Device::EMPTY};
    let mut n=hw::Node::new(d,i as u32,hw::BUS_PLATFORM,hw::DETECTED,"ACPI capacity");
    n.parent=((hw::BATTERY as u64)<<32)|i as u64;
    n
}
pub fn node(i: usize, mut cell: Battery) -> hw::Node {
    if !PROGRAMS[i].is_ready() {
        return cell.node(i as u32);
    }
    let a = READINGS[i][0].load(Acquire);
    let b = READINGS[i][1].load(Acquire);
    cell.state = a as u32;
    cell.rate = (a >> 32) as u32;
    cell.remaining = b as u32;
    cell.voltage = (b >> 32) as u32;
    let mut node = cell.node(i as u32);
    if a != u64::MAX {
        node.driver.fill(0);
        node.driver[..9].copy_from_slice(b"ACPI live");
    }
    node
}
static ENABLED: Once<bool> = Once::new();
// Called only on the serialized boot CPU outside interrupt handlers.
// Re-enter the bounded method after an SCI, reusing bytes from this sample.
pub fn update(now: u64) {
    let deadline = NEXT.load(Relaxed);
    if now < deadline && PENDING.load(Relaxed) == 0 {
        return;
    }
    let Some(cells) = BATTERIES.get() else { return };
    for i in INDEX.load(Relaxed)..5 {
        let Some(program) = PROGRAMS[i].get() else {
            continue;
        };
        let pending = PENDING.load(Relaxed);
        if pending != 0 {
            let Some(result) = ec::answer(now >= deadline) else {
                return;
            };
            CACHE[pending - 1].store(result.map_or(257, |v| 1 + v as usize), Relaxed);
            PENDING.store(0, Relaxed);
        }
        let result = program.run(now, &|addr| {
            let v = CACHE[addr as usize].load(Relaxed);
            u8::try_from(v.checked_sub(1)?).ok()
        });
        let values = match result {
            Some(aml::Result::Done(v)) => v,
            Some(aml::Result::Read(addr))
                if CACHE[addr as usize].load(Relaxed) == 0
                    && *ENABLED.call_once(|| cells.1.enable().is_some())
                    && ec::request(addr) =>
            {
                PENDING.store(addr as usize + 1, Relaxed);
                INDEX.store(i, Relaxed);
                NEXT.store(now + 50, Relaxed);
                return;
            }
            _ => [UNKNOWN; 4],
        };
        if i == 4 {
            if LID_STATE.swap(values[0] as usize, AcqRel) != values[0] as usize {
                crate::warn!(
                    "ACPI lid: {}",
                    match values[0] {
                        0 => "closed",
                        1 => "open",
                        _ => "unknown",
                    }
                );
                crate::bootlog::device(crate::bootlog::DeviceState::Updated, "ACPI lid");
            }
            for entry in &CACHE {
                entry.store(0, Relaxed)
            }
            continue;
        }
        let Some(cell) = cells.0[i].as_ref() else {
            continue;
        };
        let a = values[0] as u64 | ((values[1] as u64) << 32);
        let b = values[2] as u64 | ((values[3] as u64) << 32);
        let old = READINGS[i][0].swap(a, AcqRel);
        if READINGS[i][1].swap(b, AcqRel) != b || old != a {
            let n = node(i, *cell);
            if n.device.first <= 100 {
                crate::warn!("ACPI battery {}: live {}%", cell.name(), n.device.first);
            }
            crate::bootlog::device(crate::bootlog::DeviceState::Updated, cell.name());
        }
        for entry in &CACHE {
            entry.store(0, Relaxed)
        }
    }
    INDEX.store(0, Relaxed);
    NEXT.store(now + 100, Relaxed);
}

static LID: Once<[u8; 4]> = Once::new();
static LID_STATE: AtomicUsize = AtomicUsize::new(UNKNOWN as usize);
pub fn lid() -> Option<hw::Node> {
    let name = LID.get()?;
    let mut d = hw::Device {
        category: hw::LID,
        first: LID_STATE.load(Acquire) as u32,
        ..hw::Device::EMPTY
    };
    d.name[..4].copy_from_slice(name);
    Some(hw::Node::new(
        d,
        0,
        hw::BUS_PLATFORM,
        if d.first <= 1 {
            hw::BOUND
        } else {
            hw::DETECTED
        },
        "ACPI lid",
    ))
}
pub fn panel() -> Option<[u8; 2]> {
    BATTERIES.get()?.iter().enumerate().find_map(|(i, cell)| {
        let d = node(i, *cell).device;
        (d.first <= 100).then_some([
            d.first as u8,
            u8::from(d.second != UNKNOWN && d.second & 2 != 0),
        ])
    })
}
