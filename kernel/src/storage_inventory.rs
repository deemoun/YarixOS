//! Read-only partition metadata for the hardware inventory.
use alloc::{format, vec::Vec};
use yarixos_abi::hardware as hw;
use yarix_fs::{BlockDevice, gpt};

pub fn partitions(disk: &dyn BlockDevice, index: u32) -> Vec<hw::Node> {
    let mut result = Vec::new();
    let bs = disk.block_size();
    if !(512..=4096).contains(&bs) || disk.num_blocks() == 0 {
        return result;
    }
    let mut sector = alloc::vec![0; bs];
    if disk.read_blocks(0, &mut sector).is_err() || sector[510..512] != [0x55, 0xaa] {
        return result;
    }
    let mut add = |name: &str, scheme: &str, blocks: u64, slot:usize| {
        let mut device = hw::Device {
            category: hw::PARTITION,
            ids: slot as u32,
            first: bs as u32,
            blocks,
            ..hw::Device::EMPTY
        };
        let mut n = name.len().min(63);
        while !name.is_char_boundary(n) {
            n -= 1;
        }
        device.name[..n].copy_from_slice(&name.as_bytes()[..n]);
        let mut node = hw::Node::new(
            device,
            (index & 0x80000000) | ((index & 0x7fffffff) * 1024 + result.len() as u32),
            0,
            hw::DETECTED,
            scheme,
        );
        node.parent = (u64::from(hw::DISK) << 32) | u64::from(index);
        result.push(node);
    };
    let entries = &sector[446..510];
    if entries.chunks_exact(16).any(|e| e[4] == 0xee) {
        if bs == 512
            && let Ok(parts) = gpt::read_indexed(disk.num_blocks(), |off, buf| {
                disk.read_blocks(off / 512, buf)
                    .map_err(|_| "partition table read failed".into())
            })
        {
            for (slot,p) in parts {
                let name = if p.name.is_empty() {
                    format!("Partition at LBA {}", p.first_lba)
                } else {
                    p.name
                };
                add(&name, "GPT", p.last_lba - p.first_lba + 1,slot);
            }
        }
    } else {
        for (i, e) in entries.chunks_exact(16).enumerate() {
            let start = u32::from_le_bytes(e[8..12].try_into().unwrap()) as u64;
            let count = u32::from_le_bytes(e[12..16].try_into().unwrap()) as u64;
            if e[4] != 0 && start > 0 && count > 0 && start + count <= disk.num_blocks() {
                add(
                    &format!("Partition {} (type 0x{:02X})", i + 1, e[4]),
                    "MBR",
                    count, i+1,
                );
            }
        }
    }
    result
}
