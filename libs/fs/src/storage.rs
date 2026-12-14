//! Volume-local storage operations. Shared data is always committed before cloning.
use crate::{BS, BlockDevice, Error, Fs, INLINE_MAX, Ino, Kind, Result, fs::Class, layout::*};
use alloc::{format, vec, vec::Vec};

pub(crate) fn target_path(s: &str) -> Result<&str> {
    let path = s.strip_prefix("/data/").unwrap_or(s);
    for part in path.split('/') {
        if matches!(part, ".secrets" | "modules") {
            return Err(Error::Invalid);
        }
        crate::dir::valid_name(part)?;
    }
    Ok(path)
}
pub(crate) fn volume_path(s: &str) -> Result<&str> {
    if !s.starts_with("/data/") {
        return Err(Error::Invalid);
    }
    target_path(s)
}

// Disjoint physical runs, keyed by start, with exclusive end and the number
// of owners beyond the first. Reconstructible from committed extent records.
#[derive(Default)]
pub(crate) struct Shares(alloc::collections::BTreeMap<u64, (u64, u32)>);
impl Shares {
    fn split(&mut self, at: u64) {
        if let Some((_, (end, count))) = self.0.range_mut(..at).next_back()
            && *end > at
        {
            let tail = (*end, *count);
            *end = at;
            self.0.insert(at, tail);
        }
    }
    // Isolate one uniform range. Zero means a single live owner.
    fn take_run(&mut self, start: u64, end: u64) -> (u64, u32) {
        self.split(start);
        self.split(end);
        self.0
            .remove(&start)
            .unwrap_or_else(|| (self.0.range(start..end).next().map_or(end, |(&s, _)| s), 0))
    }
    fn put(&mut self, start: u64, end: u64, count: u32) {
        if let Some((_, (prev, n))) = self.0.range_mut(..start).next_back()
            && *prev == start
            && *n == count
        {
            *prev = end;
        } else {
            self.0.insert(start, (end, count));
        }
    }
    pub(crate) fn add(&mut self, mut start: u64, end: u64) -> Result<()> {
        while start < end {
            let (next, count) = self.take_run(start, end);
            self.put(start, next, count.checked_add(1).ok_or(Error::Corrupt)?);
            start = next;
        }
        Ok(())
    }
}
impl<D: BlockDevice> Fs<D> {
    // Only the last live owner may pass a block to the snapshot-aware allocator.
    pub(crate) fn release_data(&mut self, start: u64, len: u64, txn: u64) -> Result<()> {
        let end = start + len;
        let mut run = start;

        while run < end {
            let (next, count) = self.extra.take_run(run, end);
            match count {
                0 => self.free_blocks(run, next - run, txn)?,
                1 => {}
                n => self.extra.put(run, next, n - 1),
            }
            run = next;
        }
        Ok(())
    }
    /// Duplicate extent descriptors and share committed physical blocks.
    pub fn reflink(&mut self, source: &str, path: &str) -> Result<Ino> {
        self.writable()?;
        let src = self.resolve(source)?;
        self.access(src, 4)?;
        let mut i = self.inode(src)?;
        if i.is_dir() {
            return Err(Error::IsDir);
        }
        let (dir, name) = self.resolve_parent(path)?;
        self.sync()?;
        let mut n = 0;
        let mut cursor = self.seek(&k_ext(src, 0))?;
        while let Some(p) = cursor {
            let k = self.path_key(&p)?;
            if k.a != k_ext(src, 0).a {
                break;
            }
            n += 1;
            cursor = self.path_next(p)?;
        }
        self.ensure_space(self.meta_bound(n + 5, n + 3), Class::Normal)?;
        let dst = self.create_mode(dir, name, Kind::File, i.mode)?;
        self.op(|fs| {
            if i.flags & F_INLINE != 0 {
                let v = fs.tree_with(&k_inline(src), |v| v.to_vec())?.ok_or(Error::Corrupt)?;
                fs.tree_put(k_inline(dst), &v)?;
            }
            // Each insertion can split a tree node. Re-seek by logical offset
            // so memory stays bounded even for heavily fragmented files.
            let mut fb = 0;
            for _ in 0..n {
                let p = fs.seek(&k_ext(src, fb))?.ok_or(Error::Corrupt)?;
                let (k, v) = fs.path_with(&p, |k, v| (k, v.to_vec()))?;
                if k.a != k_ext(src, 0).a {
                    return Err(Error::Corrupt);
                }
                let e = Ext::decode(k.b, &v, fs.data_start, fs.total, fs.seq, fs.checked)?;
                fb = e.end();
                fs.shared = true;
                fs.extra.add(e.disk, e.disk + e.len)?;
                fs.tree_put(k_ext(dst, e.fb), &v)?;
            }
            let dest = fs.inode(dst)?;
            i.uid = dest.uid;
            i.gid = dest.gid;
            i.mode &= 0o777;
            i.nlink = 1;
            i.parent = dir;
            i.crtime = fs.now();
            fs.put_inode(dst, &i)?;
            Ok(dst)
        })
    }
    /// Store a compressible small file in an LZ4 inline item.
    pub fn compress(&mut self, path: &str) -> Result<bool> {
        self.writable()?;
        let ino = self.resolve(path)?;
        self.access(ino, 6)?;
        let mut i = self.inode(ino)?;
        if i.is_dir() {
            return Err(Error::IsDir);
        }
        if i.flags & PACKED != 0 {
            return Ok(true);
        }
        if i.size > PACK_LIMIT {
            return Err(Error::Unsupported);
        }
        if i.blocks == 0 {
            return Ok(false);
        }
        let mut bytes = vec![0; i.size as usize];
        self.read_at(ino, 0, &mut bytes)?;
        let v = crate::lz4::encode(&bytes);
        if v.len() > INLINE_MAX || v.len() >= bytes.len() {
            return Ok(false);
        }
        let blocks = i.size.div_ceil(BS as u64);
        self.ensure_space(self.meta_bound(2 * blocks + 3, 2), Class::Normal)?;
        self.op(|fs| {
            fs.storage = true;
            fs.punch(ino, 0, blocks, &mut i)?;
            fs.tree_put(k_inline(ino), &v)?;
            i.flags = F_INLINE | PACKED;
            fs.put_inode(ino, &i)?;
            Ok(true)
        })
    }
    /// Enumerate committed free runs while holding exclusive volume access.
    pub fn trim(&mut self) -> Result<u64> {
        self.volume_admin()?;
        self.writable()?;
        self.sync()?;
        let mut pos = self.data_start;
        let mut blocks = 0;
        let spb = self.disk.spb;
        while let Some(b) = self.space.next_free(pos, self.total) {
            let n = self.space.run_len(b, (self.total - b).min(32768));
            self.disk.dev.discard(b * spb, n * spb)?;
            pos = b + n;
            blocks += n;
        }
        Ok(blocks)
    }
    pub(crate) fn storage_request(&mut self, arg: &str) -> Result<Vec<u8>> {
        let (op, args) = arg.split_once(' ').unwrap_or((arg, ""));
        match op {
            "trim" if args.is_empty() => return Ok(format!("{} free blocks discarded\n", self.trim()?).into_bytes()),
            "compress" => {
                let packed = self.compress(volume_path(args)?)?;
                self.sync()?;
                return Ok(if packed {
                    b"packed\n".to_vec()
                } else {
                    b"unchanged\n".to_vec()
                });
            }
            "linkstat" => {
                let (dir, name) = self.resolve_parent(volume_path(args)?)?;
                let ino = self.raw_lookup(dir, name)?;
                if self.inode(ino)?.flags & SYMBOLIC == 0 { return Err(Error::Invalid); }
                let s = self.stat(ino)?;
                let mut out = Vec::with_capacity(64);
                for value in [s.ino, s.size, s.mode as u64, s.nlink as u64, s.uid as u64,
                              s.gid as u64, s.crtime, s.mtime] {
                    out.extend_from_slice(&value.to_le_bytes());
                }
                return Ok(out);
            }
            "readlink" => {
                let mut v = self.readlink(volume_path(args)?)?;
                v.push(b'\n');
                return Ok(v);
            }
            _ => {
                let (a, b) = args.split_once('\t').ok_or(Error::Invalid)?;
                let dst = volume_path(b)?;
                match op {
                    "clone" => {
                        self.reflink(volume_path(a)?, dst)?;
                    }
                    "link" => self.hard_link(volume_path(a)?, dst)?,
                    "symlink" => self.symlink(a, dst)?,
                    _ => return Err(Error::Invalid),
                }
            }
        }
        self.sync()?;
        Ok(Vec::new())
    }
}
