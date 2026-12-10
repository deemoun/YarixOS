//! Bulk-only SCSI transparent devices, LUN 0. Never issue media writes.
mod fat;
use super::{DATA1, IN, Port, Result};
use crate::{
    fs::{self, FileSystem, Node},
    object::{Error, KResult},
    sync::Mutex,
};
use alloc::{format, sync::Arc};
use vibe_abi::{
    DirEntry,
    fs::{KIND_DIR, KIND_FILE},
};
const BULK: u32 = 2 << 18;
struct Pipe {
    chars: u32,
    pid: u32,
}
impl Pipe {
    fn transfer(&mut self, p: &Port, data: &mut [u8]) -> Result<()> {
        for part in data.chunks_mut((self.chars & 1023) as usize) {
            let n = p.packet(self.chars, self.pid, part)?.ok_or("bulk NAK")?;
            self.pid ^= DATA1;
            if n != part.len() {
                return Err("short bulk transfer");
            }
        }
        Ok(())
    }
}
struct Transport {
    port: Port,
    input: Pipe,
    output: Pipe,
    tag: u32,
}
impl Transport {
    fn command(&mut self, cmd: &[u8], data: &mut [u8]) -> Result<bool> {
        self.tag = self.tag.wrapping_add(1);
        let mut cbw = [0u8; 31];
        cbw[..4].copy_from_slice(b"USBC");
        cbw[4..8].copy_from_slice(&self.tag.to_le_bytes());
        cbw[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        cbw[12] = 128;
        cbw[14] = cmd.len() as u8;
        cbw[15..15 + cmd.len()].copy_from_slice(cmd);
        self.output.transfer(&self.port, &mut cbw)?;
        self.input.transfer(&self.port, data)?;
        let mut status = [0; 13];
        self.input.transfer(&self.port, &mut status)?;
        if &status[..4] != b"USBS"
            || status[4..8] != self.tag.to_le_bytes()
            || status[12] > 1
            || (status[12] == 0 && status[8..12] != [0; 4])
        {
            return Err("invalid SCSI status");
        }
        Ok(status[12] == 0)
    }
}
static SLOTS: Mutex<[Option<Arc<Disk>>; 10]> = Mutex::new([const { None }; 10]);
struct Disk {
    bus: Mutex<Option<Transport>>,
    blocks: u64,
}
impl Disk {
    fn sector(&self, lba: u64, data: &mut [u8; 512]) -> KResult<()> {
        if lba >= self.blocks {
            return Err(Error::IO);
        }
        let mut cmd = [0; 10];
        cmd[0] = 0x28;
        cmd[2..6].copy_from_slice(&(lba as u32).to_be_bytes());
        cmd[8] = 1;
        let mut bus = self.bus.lock();
        if bus.as_mut().ok_or(Error::IO)?.command(&cmd, data) != Ok(true) {
            *bus = None;
            return Err(Error::IO);
        }
        Ok(())
    }
}
pub(super) fn detach(address: u8) {
    if let Some(disk) = SLOTS.lock()[address as usize].take() {
        *disk.bus.lock() = None;
        if crate::bootargs::has("pi-input-test") {
            assert!(disk.read_at(0, &mut [0]).is_err());
            crate::info!("USB: stale disk rejected");
        }
        let _ = fs::unmount(&format!("/usb{address}"));
    }
}
pub(super) fn attach(p: Port, address: u8, config: &[u8]) -> Result<bool> {
    let mut desc = config;
    let mut mass = false;
    let mut input = None;
    let mut output = None;
    while desc.len() >= 2 && desc[0] >= 2 && desc[0] as usize <= desc.len() {
        let (d, tail) = desc.split_at(desc[0] as usize);
        desc = tail;
        if d[1] == 4 {
            if mass {
                break;
            }
            mass = d.len() >= 9 && d[3] == 0 && d[5..8] == [8, 6, 80];
        }
        if mass && d[1] == 5 && d.len() >= 7 && d[3] & 3 == 2 {
            let size = u16::from_le_bytes([d[4], d[5]]);
            if !matches!(size, 8 | 16 | 32 | 64 | 512) || d[2] & 15 == 0 {
                return Err("invalid bulk endpoint");
            }
            let dir = if d[2] & 128 != 0 { IN } else { 0 };
            let pipe = Pipe {
                chars: BULK | dir | ((d[2] & 15) as u32) << 11 | size as u32,
                pid: 0,
            };
            if dir == IN {
                input = Some(pipe)
            } else {
                output = Some(pipe)
            }
        }
    }
    if !mass {
        return Ok(false);
    }
    let mut t = Transport {
        port: p,
        input: input.ok_or("no bulk IN")?,
        output: output.ok_or("no bulk OUT")?,
        tag: 0,
    };
    p.control([0, 9, config[5], 0, 0, 0, 0, 0], &mut [])?;
    if !t.command(&[0; 6], &mut [])? {
        t.command(&[3, 0, 0, 0, 18, 0], &mut [0; 18])?;
        if !t.command(&[0; 6], &mut [])? {
            return Err("media not ready");
        }
    }
    let mut capacity = [0; 8];
    if !t.command(&[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], &mut capacity)?
        || capacity[4..] != 512u32.to_be_bytes()
    {
        return Err("unsupported capacity");
    }
    let blocks = u32::from_be_bytes(capacity[..4].try_into().unwrap()) as u64 + 1;
    if blocks > u32::MAX as u64 {
        return Err("requires READ CAPACITY(16)");
    }
    let disk = Arc::new(Disk {
        bus: Mutex::new(Some(t)),
        blocks,
    });
    let mut sector = [0; 512];
    disk.sector(0, &mut sector)
        .map_err(|_| "sector read failed")?;
    let path = format!("/usb{address}");
    let files = fat::probe(&disk, &sector);
    if crate::bootargs::has("pi-input-test")
        && let Some(root) = &files
        && let Ok(file) = root.lookup("YARIX.TXT")
    {
        let mut buf = [0; 10];
        if file.read_at(509, &mut buf) == Ok(10) && &buf == b"Yarix test" {
            crate::info!("USB: fragmented FAT file read")
        }
    }
    fs::mount(&path, Arc::new(Volume(disk.clone(), files))).map_err(|_| "mount failed")?;
    SLOTS.lock()[address as usize] = Some(disk);
    crate::info!("USB: {blocks} sectors at {path}/disk.img (read-only)");
    Ok(true)
}
struct Volume(Arc<Disk>, Option<Arc<dyn Node>>);
impl FileSystem for Volume {
    fn name(&self) -> &str {
        "USB mass storage"
    }
    fn read_only(&self) -> bool {
        true
    }
    fn root(&self) -> Arc<dyn Node> {
        Arc::new(Volume(self.0.clone(), self.1.clone()))
    }
}
impl Node for Volume {
    fn kind(&self) -> u32 {
        KIND_DIR
    }
    fn size(&self) -> u64 {
        1 + u64::from(self.1.is_some())
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>> {
        if name == "files" {
            return self.1.clone().ok_or(Error::NOT_FOUND);
        }
        if name == "disk.img" {
            Ok(self.0.clone())
        } else {
            Err(Error::NOT_FOUND)
        }
    }
    fn readdir(&self, cookie: u64, out: &mut [DirEntry]) -> KResult<(usize, u64)> {
        if cookie == 1 && self.1.is_some() && !out.is_empty() {
            out[0] = fs::dirent("files", KIND_DIR, 0, 0);
            return Ok((1, 2));
        }
        if cookie != 0 || out.is_empty() {
            return Ok((0, cookie));
        }
        out[0] = fs::dirent("disk.img", KIND_FILE, self.0.size(), 0);
        Ok((1, 1))
    }
}
impl Node for Disk {
    fn kind(&self) -> u32 {
        KIND_FILE
    }
    fn size(&self) -> u64 {
        self.blocks * 512
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> KResult<usize> {
        let len = buf.len().min(self.size().saturating_sub(offset) as usize);
        let mut done = 0;
        while done < len {
            let pos = offset + done as u64;
            let mut data = [0; 512];
            self.sector(pos / 512, &mut data)?;
            let start = pos as usize % 512;
            let n = (512 - start).min(len - done);
            buf[done..done + n].copy_from_slice(&data[start..start + n]);
            done += n;
        }
        Ok(len)
    }
}
