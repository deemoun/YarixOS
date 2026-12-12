//! Bulk-only SCSI transparent devices, LUN 0. Never issue media writes.
#[path = "../../fs/fat_node.rs"]
mod fat;
use super::{DATA1, IN, Port, Result};
use crate::{
    fs::{self, FileSystem, Node},
    object::{Error, KResult},
    sync::Mutex,
};
use alloc::{format, sync::Arc};
use yarixos_abi::{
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
    fn command(&mut self, cdb: &[u8], data: &mut [u8]) -> Result<bool> {
        self.tag = self.tag.wrapping_add(1);
        let tag = self.tag;
        let result = crate::usb_mass::command(self, tag, cdb, data);
        result
    }
}
impl crate::usb_mass::Bulk for Transport {
    type Error = &'static str;
    fn invalid() -> Self::Error {
        "USB transport failed"
    }
    fn transfer(
        &mut self,
        input: bool,
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error> {
        (if input {
            &mut self.input
        } else {
            &mut self.output
        })
        .transfer(&self.port, data)?;
        Ok(data.len())
    }
}
static SLOTS: Mutex<[Option<Arc<Media>>; 10]> = Mutex::new([const { None }; 10]);
pub(crate) fn inventory() -> [Option<(u64, usize)>; 10] {
    let slots = SLOTS.lock().clone();
    core::array::from_fn(|i| {
        slots[i].as_ref().map(|d| {
            let v = d.view.lock();
            (v.0.blocks, v.0.block_size)
        })
    })
}
struct Disk {
    bus: Arc<Mutex<Option<Transport>>>,
    stale: core::sync::atomic::AtomicBool,
    blocks: u64,
    block_size: usize,
}
impl Disk {
    fn sector(&self, lba: u64, data: &mut [u8]) -> KResult<()> {
        if data.len() != self.block_size || lba >= self.blocks {
            return Err(Error::IO);
        }
        let cmd = crate::usb_mass::read_block(lba as u32);
        let mut bus = self.bus.lock();
        if self.stale.load(core::sync::atomic::Ordering::Relaxed) {
            return Err(Error::IO);
        }
        if !bus
            .as_mut()
            .ok_or(Error::IO)?
            .command(&cmd, data)
            .map_err(|_| Error::IO)?
        {
            return Err(Error::IO);
        }
        Ok(())
    }
}
pub(super) fn detach(address: u8) {
    let media = { SLOTS.lock()[address as usize].take() };
    if let Some(media) = media {
        let disk = media.view.lock().0.clone();
        *disk.bus.lock() = None;
        if crate::bootargs::has("pi-input-test") {
            assert!(disk.blocks == 0 || disk.read_at(0, &mut [0]).is_err());
            crate::info!("USB: stale disk rejected");
        }
        let _ = fs::unmount(&format!("/usb{address}"));
        crate::bootlog::device(
            crate::bootlog::DeviceState::Removed,
            &format!("USB storage {address}"),
        );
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
            mass =
                d.len() >= 9 && d[3] == 0 && d[5] == 8 && matches!(d[6], 2 | 5 | 6) && d[7] == 80;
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
    crate::bootlog::device(
        crate::bootlog::DeviceState::Attached,
        &format!("USB storage {address}"),
    );
    let geometry = crate::usb_mass::capacity(|c, b| t.command(c, b), || "capacity failed")
        .inspect_err(|e| crate::bootlog::device(crate::bootlog::DeviceState::Failed, e))?;
    let (blocks, block_size) = geometry.unwrap_or((0, 2048));
    let disk = Arc::new(Disk {
        bus: Arc::new(Mutex::new(Some(t))),
        blocks,
        block_size,
        stale: false.into(),
    });
    let path = format!("/usb{address}");
    let files = files(&disk)?;
    if crate::bootargs::has("pi-input-test")
        && let Some(root) = &files
        && let Ok(file) = root.lookup("YARIX.TXT")
    {
        let mut buf = [0; 10];
        if file.read_at(509, &mut buf) == Ok(10) && &buf == b"Yarix test" {
            crate::info!("USB: {}",if disk.block_size==2048{"ISO 9660 file read"}else{"fragmented FAT file read"})
        }
    }
    let media = Arc::new(Media {
        address,
        view: Mutex::new(Volume(disk, files)),
    });
    fs::mount(&path, Arc::new(Mount(media.clone()))).map_err(|_| "mount failed")?;
    SLOTS.lock()[address as usize] = Some(media);
    crate::bootlog::device(
        if blocks > 0 {
            crate::bootlog::DeviceState::Ready
        } else {
            crate::bootlog::DeviceState::NoMedia
        },
        &path,
    );
    crate::info!("USB: {blocks} sectors at {path}/disk.img (read-only)");
    Ok(true)
}
struct Volume(Arc<Disk>, Option<Arc<dyn Node>>);
fn files(disk: &Arc<Disk>) -> Result<Option<Arc<dyn Node>>> {
    if disk.blocks == 0 {
        return Ok(None);
    }
    if disk.block_size == 2048 {
        return Ok(fat::optical(disk));
    }
    let mut b = [0; 512];
    disk.sector(0, &mut b).map_err(|_| "sector read failed")?;
    Ok(fs::media::volumes(disk.clone(), &b).into_iter().next().map(|v| v.root))
}
struct Media {
    address: u8,
    view: Mutex<Volume>,
}
impl Media {
    fn snapshot(&self) -> Volume {
        let mut view = self.view.lock();
        if view.0.block_size == 2048 {
            let disk = view.0.clone();
            let mut bus = disk.bus.lock();
            if let Some(t) = bus.as_mut() {
                let ready = t.command(&crate::usb_mass::READY, &mut []) == Ok(true);
                if !ready || disk.blocks == 0 {
                    let geometry =
                        crate::usb_mass::capacity(|c, b| t.command(c, b), || "capacity failed");
                    drop(bus);
                    if let Ok(g) = geometry {
                        let (blocks, block_size) = g.unwrap_or((0, 2048));
                        if blocks != disk.blocks || (!ready && blocks != 0) {
                            disk.stale
                                .store(true, core::sync::atomic::Ordering::Relaxed);
                            let next = Arc::new(Disk {
                                bus: disk.bus.clone(),
                                blocks,
                                block_size,
                                stale: false.into(),
                            });
                            let root = files(&next).ok().flatten();
                            *view = Volume(next, root);
                            crate::bootlog::device(
                                if blocks == 0 {
                                    crate::bootlog::DeviceState::NoMedia
                                } else {
                                    crate::bootlog::DeviceState::MediaChanged
                                },
                                &format!("USB drive {}", self.address),
                            );
                        }
                    }
                }
            }
        }
        Volume(view.0.clone(), view.1.clone())
    }
}
struct Mount(Arc<Media>);
impl FileSystem for Mount {
    fn name(&self) -> &str {
        "USB mass storage"
    }
    fn read_only(&self) -> bool {
        true
    }
    fn root(&self) -> Arc<dyn Node> {
        Arc::new(self.0.snapshot())
    }
    fn statfs(&self) -> KResult<yarixos_abi::StatFs> {
        let v = self.0.snapshot();
        let label = if v.0.blocks == 0 {
            "No media"
        } else if v.0.block_size == 2048 {
            "ISO 9660"
        } else {
            "USB storage"
        };
        let mut s = yarixos_abi::StatFs {
            block_size: v.0.block_size as u32,
            total_blocks: v.0.blocks,
            flags: yarixos_abi::fs::FLAG_READ_ONLY,
            ..Default::default()
        };
        s.name[..label.len()].copy_from_slice(label.as_bytes());
        Ok(s)
    }
}
impl Node for Volume {
    fn kind(&self) -> u32 {
        KIND_DIR
    }
    fn size(&self) -> u64 {
        u64::from(self.0.blocks != 0) + u64::from(self.1.is_some())
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>> {
        if name == "files" {
            return self.1.clone().ok_or(Error::NOT_FOUND);
        }
        if name == "disk.img" && self.0.blocks != 0 {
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
        if cookie != 0 || out.is_empty() || self.0.blocks == 0 {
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
        self.blocks * self.block_size as u64
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> KResult<usize> {
        let len = buf.len().min(self.size().saturating_sub(offset) as usize);
        let mut done = 0;
        while done < len {
            let pos = offset + done as u64;
            let mut data = [0; 2048];
            self.sector(pos / self.block_size as u64, &mut data[..self.block_size])?;
            let start = pos as usize % self.block_size;
            let n = (self.block_size - start).min(len - done);
            buf[done..done + n].copy_from_slice(&data[start..start + n]);
            done += n;
        }
        Ok(len)
    }
}
