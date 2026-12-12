//! Read-only metadata from firmware and driver registries. No hardware probes.
use super::{block, display, input, pci};
use crate::object::KResult;
use yarixos_abi::hardware::{self, Device};

fn record(category: u32, name: &str) -> Device {
    let mut r = Device {
        category,
        ..Device::EMPTY
    };
    let mut end = name.len().min(r.name.len() - 1);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    r.name[..end].copy_from_slice(&name.as_bytes()[..end]);
    r
}

pub fn visit(mut emit: impl FnMut(hardware::Node) -> KResult<()>) -> KResult<()> {
    if let Some(root) = crate::dtb::get().root() {
        if let Some(model) = root
            .prop_str("model")
            .or_else(|| root.prop_strs("compatible").next())
        {
            emit(hardware::Node::new(
                record(hardware::BOARD, model),
                0,
                hardware::BUS_PLATFORM,
                hardware::DETECTED,
                "",
            ))?;
        }
    }
    let mut submit = |d: Device, index: u32, bus: u32, state: u32, driver: &str| {
        emit(hardware::Node::new(d, index, bus, state, driver))
    };
    if let Some(d) = display::get() {
        let mode = d.mode();
        submit(
            Device {
                first: mode.width,
                second: mode.height,
                ..record(hardware::DISPLAY, d.name())
            },
            0,
            hardware::BUS_PLATFORM,
            hardware::BOUND,
            d.name(),
        )?;
    }
    for (index, d) in block::devices().into_iter().enumerate() {
        submit(
            Device {
                first: d.block_size() as u32,
                second: u32::from(d.read_only()),
                blocks: d.num_blocks(),
                ..record(hardware::DISK, d.name())
            },
            index as u32,
            0,
            hardware::BOUND,
            "",
        )?;
    }
    #[cfg(feature = "pi-zero-2w")]
    for (address, blocks) in crate::pi_zero_2w::usb::storage::inventory()
        .into_iter()
        .enumerate()
    {
        if let Some((blocks,block_size)) = blocks {
            submit(
                Device {
                    first: block_size as u32,
                    second: 1,
                    blocks,
                    ..record(
                        hardware::DISK,
                        &alloc::format!("USB {address} (/usb{address})"),
                    )
                },
                0x80000000 | address as u32,
                hardware::BUS_USB,
                hardware::BOUND,
                "USB mass storage",
            )?;
        }
    }
    for d in input::devices() {
        submit(
            Device {
                first: u32::from(d.id),
                second: d.kind as u32,
                ..record(hardware::INPUT, &d.name)
            },
            u32::from(d.id),
            if d.ids.0 == 3 { hardware::BUS_USB } else { 0 },
            hardware::BOUND,
            "",
        )?;
    }
    for d in pci::devices() {
        let driver=d.claimed_by();
        let device=Device{first:u32::from(d.address.bdf()),second:d.class.0,ids:(u32::from(d.ids.vendor)<<16)|u32::from(d.ids.device),..record(hardware::PCI,driver.unwrap_or("Unclaimed"))};
        let mut node=hardware::Node::new(device,device.first,hardware::BUS_PCI,if driver.is_some(){hardware::BOUND}else{hardware::DETECTED},driver.unwrap_or(""));
        if let Some(parent)=d.parent_address(){node.parent=(u64::from(hardware::PCI)<<32)|u64::from(parent.bdf());}
        emit(node)?;
    }
    for part in super::partition::INVENTORY.lock().clone() { emit(part)?; }
    Ok(())
}

use crate::object::{KernelObject, SignalState, new_koid};
use crate::sync::SpinLock;
use alloc::sync::{Arc, Weak};
static WATCHES: SpinLock<alloc::vec::Vec<Weak<Watch>>> = SpinLock::new(alloc::vec::Vec::new());
static LOG_WATCHES: SpinLock<alloc::vec::Vec<Weak<Watch>>>=SpinLock::new(alloc::vec::Vec::new());
pub struct Watch {
    log:bool,
    id: u64,
    signal: SignalState,
}
impl Watch {
    pub fn new(log:bool) -> KResult<Arc<Self>> {
        let watch = Arc::new(Self {
            log,id: new_koid(),
            signal: SignalState::new(0),
        });
        let mut list = if log{LOG_WATCHES.lock()}else{WATCHES.lock()};
        list.retain(|w| w.strong_count() > 0);
        if list.len() >= 256 {
            return Err(crate::object::Error::LIMIT);
        }
        list.push(Arc::downgrade(&watch));
        Ok(watch)
    }
    pub fn clear(&self,log:bool)->KResult<()> {
        if log!=self.log{return Err(crate::object::Error::WRONG_TYPE)}
        self.signal.update(yarixos_abi::signals::SIGNALED, 0);Ok(())
    }
}
impl KernelObject for Watch {
    fn obj_type(&self) -> u32 {
        if self.log{yarixos_abi::obj::LOG_WATCH}else{yarixos_abi::obj::HARDWARE_WATCH}
    }
    fn koid(&self) -> u64 {
        self.id
    }
    fn signals(&self) -> Option<&SignalState> {
        Some(&self.signal)
    }
}
pub fn changed() {
    notify(&WATCHES);
}
pub fn log_changed(){notify(&LOG_WATCHES)}
fn notify(watches:&SpinLock<alloc::vec::Vec<Weak<Watch>>>){
    watches.lock().retain(|w| {
        if let Some(w) = w.upgrade() {
            w.signal.update(0, yarixos_abi::signals::SIGNALED);
            true
        } else {
            false
        }
    });
}
