//! Single-device CRC32C Btrfs reader for ordinary and inline uncompressed extents.
use crate::{
    Error, Result, SectorReader,
    crc::crc32c,
    volume::{bytes, u16at, u32at, u64at},
};
use alloc::{sync::Arc, vec, vec::Vec};

type Key = (u64, u8, u64);
fn key(b: &[u8]) -> Result<Key> {
    Ok((u64at(b, 0)?, *b.get(8).ok_or(Error::Corrupt)?, u64at(b, 9)?))
}
#[derive(Clone, Copy)]
struct Tree {
    address: u64,
    level: u8,
}
struct Chunk {
    logical: u64,
    physical: u64,
    length: u64,
}
struct Volume {
    disk: Arc<dyn SectorReader>,
    node_size: usize,
    fsid: [u8; 16],
    device: u64,
    chunks: Vec<Chunk>,
    roots: Tree,
}
impl Volume {
    fn chunk(&self, logical: u64, b: &[u8]) -> Result<(usize, Chunk)> {
        let stripes = u16at(b, 44)? as usize;
        let end = 48 + stripes * 32;
        let length = u64at(b, 0)?;
        if stripes == 0 || b.len() < end || length == 0 || logical.checked_add(length).is_none() {
            return Err(Error::Corrupt);
        }
        let profile = u64at(b, 24)? & !7;
        if !matches!((profile, stripes), (0, 1) | (32, 2)) || u64at(b, 48)? != self.device {
            return Err(Error::Unsupported);
        }
        let physical = u64at(b, 56)?;
        if physical
            .checked_add(length)
            .ok_or(Error::Corrupt)?
            .div_ceil(512)
            > self.disk.sector_count()
        {
            return Err(Error::Corrupt);
        }
        Ok((
            end,
            Chunk {
                logical,
                physical,
                length,
            },
        ))
    }
    fn logical(&self, address: u64, out: &mut [u8]) -> Result<()> {
        let c = self
            .chunks
            .iter()
            .find(|c| address >= c.logical && address - c.logical < c.length)
            .ok_or(Error::Corrupt)?;
        let offset = address - c.logical;
        if out.len() as u64 > c.length - offset {
            return Err(Error::Corrupt);
        }
        bytes(&*self.disk, c.physical + offset, out)
    }
    fn scan(
        &self,
        tree: Tree,
        lo: Key,
        hi: Key,
        visit: &mut impl FnMut(Key, &[u8]) -> Result<bool>,
    ) -> Result<bool> {
        if tree.level > 7 {
            return Err(Error::Corrupt);
        }
        let mut node = vec![0; self.node_size];
        self.logical(tree.address, &mut node)?;
        if crc32c(&node[32..]) != u32at(&node, 0)?
            || node[32..48] != self.fsid
            || u64at(&node, 48)? != tree.address
            || node[100] != tree.level
        {
            return Err(Error::Corrupt);
        }
        let n = u32at(&node, 96)? as usize;
        let items = &node[101..];
        let width = if tree.level == 0 { 25 } else { 33 };
        if n > items.len() / width {
            return Err(Error::Corrupt);
        }
        for i in 0..n {
            let item = &items[i * width..(i + 1) * width];
            let k = key(item)?;
            if k > hi {
                break;
            }
            if tree.level == 0 {
                if k < lo {
                    continue;
                }
                let at = u32at(item, 17)? as usize;
                let len = u32at(item, 21)? as usize;
                if at < n * width {
                    return Err(Error::Corrupt);
                }
                if !visit(k, items.get(at..at + len).ok_or(Error::Corrupt)?)? {
                    return Ok(false);
                }
            } else {
                if i + 1 < n && key(&items[(i + 1) * width..])? <= lo {
                    continue;
                }
                if !self.scan(
                    Tree {
                        address: u64at(item, 17)?,
                        level: tree.level - 1,
                    },
                    lo,
                    hi,
                    visit,
                )? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
    fn subtree(&self, id: u64) -> Result<Tree> {
        let mut result = None;
        self.scan(
            self.roots,
            (id, 132, 0),
            (id, 132, u64::MAX),
            &mut |_, b| {
                result = Some(Tree {
                    address: u64at(b, 176)?,
                    level: *b.get(238).ok_or(Error::Corrupt)?,
                });
                Ok(false)
            },
        )?;
        result.ok_or(Error::NotFound)
    }
    fn inode(self: &Arc<Self>, tree: Tree, id: u64) -> Result<Entry> {
        let mut result = None;
        let k = (id, 1, 0);
        self.scan(tree, k, k, &mut |_, b| {
            let dir = match u32at(b, 52)? & 0xf000 {
                0x4000 => true,
                0x8000 => false,
                _ => return Err(Error::Unsupported),
            };
            result = Some(Entry {
                vol: self.clone(),
                tree,
                id,
                dir,
                size: u64at(b, 16)?,
            });
            Ok(false)
        })?;
        result.ok_or(Error::NotFound)
    }
}
/// A Btrfs directory or regular file.
pub struct Entry {
    vol: Arc<Volume>,
    tree: Tree,
    id: u64,
    dir: bool,
    size: u64,
}
impl Entry {
    /// Open the default subvolume, falling back to the top-level tree.
    pub fn probe(disk: Arc<dyn SectorReader>) -> Option<Self> {
        let mut b = [0; 4096];
        bytes(&*disk, 65536, &mut b).ok()?;
        if &b[64..72] != b"_BHRfS_M"
            || u16at(&b, 196).ok()? != 0
            || crc32c(&b[32..]) != u32at(&b, 0).ok()?
            || u64at(&b, 48).ok()? != 65536
            || u64at(&b, 136).ok()? != 1
        {
            return None;
        }
        let node_size = u32at(&b, 148).ok()? as usize;
        if !node_size.is_power_of_two() || !(4096..=65536).contains(&node_size) {
            return None;
        }
        let roots = Tree {
            address: u64at(&b, 80).ok()?,
            level: b[198],
        };
        let mut vol = Volume {
            disk,
            node_size,
            fsid: b[32..48].try_into().ok()?,
            device: u64at(&b, 201).ok()?,
            chunks: Vec::new(),
            roots,
        };
        let mut sys = b.get(811..811 + u32at(&b, 160).ok()? as usize)?;
        while !sys.is_empty() {
            let (_, ty, logical) = key(sys).ok()?;
            if ty != 228 {
                return None;
            }
            let (n, chunk) = vol.chunk(logical, sys.get(17..)?).ok()?;
            vol.chunks.push(chunk);
            sys = sys.get(17 + n..)?;
        }
        let mut chunks = Vec::new();
        vol.scan(
            Tree {
                address: u64at(&b, 88).ok()?,
                level: b[199],
            },
            (256, 228, 0),
            (256, 228, u64::MAX),
            &mut |k, b| {
                if chunks.len() >= 65536 {
                    return Err(Error::Unsupported);
                }
                chunks.push(vol.chunk(k.2, b)?.1);
                Ok(true)
            },
        )
        .ok()?;
        vol.chunks = chunks;
        let vol = Arc::new(vol);
        let mut default = 5;
        let dir = u64at(&b, 128).ok()?;
        vol.scan(
            vol.roots,
            (dir, 84, 0),
            (dir, 84, u64::MAX),
            &mut |_, mut item| {
                while !item.is_empty() {
                    let name_len = u16at(item, 27)? as usize;
                    let data_len = u16at(item, 25)? as usize;
                    if item.get(30..30 + name_len) == Some(b"default") && key(item)?.1 == 132 {
                        default = key(item)?.0;
                        return Ok(false);
                    }
                    item = item.get(30 + name_len + data_len..).ok_or(Error::Corrupt)?;
                }
                Ok(true)
            },
        )
        .ok()?;
        let tree = vol.subtree(default).ok()?;
        vol.inode(tree, 256).ok().filter(|e| e.dir)
    }
    /// Logical length.
    pub fn size(&self) -> u64 {
        self.size
    }
    /// Whether this inode is a directory.
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    /// Visit entries in directory index order.
    pub fn children(&self, mut visit: impl FnMut(&str, Self) -> bool) -> Result<()> {
        if !self.dir {
            return Err(Error::NotDir);
        }
        self.vol.scan(
            self.tree,
            (self.id, 96, 0),
            (self.id, 96, u64::MAX),
            &mut |_, mut b| {
                while !b.is_empty() {
                    let (id, ty, _) = key(b)?;
                    let data = u16at(b, 25)? as usize;
                    let len = u16at(b, 27)? as usize;
                    let name = core::str::from_utf8(b.get(30..30 + len).ok_or(Error::Corrupt)?);
                    b = b.get(30 + len + data..).ok_or(Error::Corrupt)?;
                    let Ok(name) = name else { continue };
                    if name.is_empty() || name.contains(['/', '\0']) {
                        return Err(Error::Corrupt);
                    }
                    let entry = match ty {
                        1 => self.vol.inode(self.tree, id),
                        132 => self.vol.inode(self.vol.subtree(id)?, 256),
                        _ => return Err(Error::Corrupt),
                    };
                    match entry {
                        Ok(e) => {
                            if !visit(name, e) {
                                return Ok(false);
                            }
                        }
                        Err(Error::Unsupported) => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(true)
            },
        )?;
        Ok(())
    }
    /// Look up a case-sensitive component.
    pub fn lookup(&self, name: &str) -> Result<Self> {
        let mut found = None;
        self.children(|n, e| {
            if n == name {
                found = Some(e);
                false
            } else {
                true
            }
        })?;
        found.ok_or(Error::NotFound)
    }
    /// Read inline data, regular extents, and sparse or preallocated ranges.
    pub fn read_at(&self, pos: u64, out: &mut [u8]) -> Result<usize> {
        if self.dir {
            return Err(Error::IsDir);
        }
        let n = self.size.saturating_sub(pos).min(out.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        out[..n].fill(0);
        let end = pos + n as u64;
        self.vol.scan(
            self.tree,
            (self.id, 108, 0),
            (self.id, 108, end - 1),
            &mut |k, b| {
                let ty = *b.get(20).ok_or(Error::Corrupt)?;
                let len = if ty == 0 { u64at(b, 8)? } else { u64at(b, 45)? };
                let a = pos.max(k.2);
                let z = end.min(k.2.checked_add(len).ok_or(Error::Corrupt)?);
                if a >= z {
                    return Ok(true);
                }
                if b[16..20] != [0; 4] {
                    return Err(Error::Unsupported);
                }
                let dst = &mut out[(a - pos) as usize..(z - pos) as usize];
                let offset = a - k.2;
                match ty {
                    0 => {
                        let off = usize::try_from(offset)
                            .ok()
                            .and_then(|n| n.checked_add(21))
                            .ok_or(Error::Corrupt)?;
                        dst.copy_from_slice(
                            b.get(off..off.checked_add(dst.len()).ok_or(Error::Corrupt)?)
                                .ok_or(Error::Corrupt)?,
                        )
                    }
                    1 => {
                        let logical = u64at(b, 21)?;
                        if logical != 0 {
                            let start = u64at(b, 37)?.checked_add(offset).ok_or(Error::Corrupt)?;
                            if start.checked_add(dst.len() as u64).ok_or(Error::Corrupt)?
                                > u64at(b, 29)?
                            {
                                return Err(Error::Corrupt);
                            }
                            self.vol
                                .logical(logical.checked_add(start).ok_or(Error::Corrupt)?, dst)?
                        }
                    }
                    2 => {}
                    _ => return Err(Error::Unsupported),
                }
                Ok(true)
            },
        )?;
        Ok(n)
    }
}
