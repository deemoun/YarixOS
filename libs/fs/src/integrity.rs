//! Checksums live in the same COW leaf item as the extent they describe.
use crate::{BS, BlockDevice, Error, Fs, Ino, Result, crc::crc32c, layout::*, node::Key};
use alloc::vec::Vec;

/// First failed CRC32C comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataFault {
    /// File inode.
    pub inode: Ino,
    /// Zero-based block within the file.
    pub file_block: u64,
    /// Physical volume block.
    pub disk_block: u64,
    /// Stored CRC32C.
    pub expected: u32,
    /// Observed CRC32C.
    pub actual: u32,
}

/// A resumable walk. Never retain a tree path across unlocks.
#[derive(Default)]
pub struct Scrub {
    next: Key,
    offset: u64,
    /// Number of verified data blocks.
    pub blocks: u64,
}

impl<D: BlockDevice> Fs<D> {
    pub(crate) fn sums(&mut self, ino: Ino, e: Ext) -> Result<Vec<u8>> {
        if !self.checked {
            return Ok(Vec::new());
        }
        self.tree_with(&k_ext(ino, e.fb), |v| v[EXT_LEN..].to_vec())?
            .ok_or(Error::Corrupt)
    }

    pub(crate) fn verify(&mut self, inode: Ino, e: Ext, sums: &[u8], disk_block: u64, actual: u32) -> Result<()> {
        let i = disk_block
            .checked_sub(e.disk)
            .filter(|i| *i < e.len)
            .ok_or(Error::Corrupt)?;
        let expected = get32(sums, 4 * i as usize);
        if expected != actual {
            self.freeze(DataFault {
                inode,
                file_block: e.fb + i,
                disk_block,
                expected,
                actual,
            });
            return Err(Error::Corrupt);
        }
        Ok(())
    }

    /// Check at most 16 tree items and 16 physical data blocks. Returns true at EOF.
    /// Run between commits. Concurrent edits behind the cursor wait for the next pass.
    pub fn scrub_step(&mut self, cursor: &mut Scrub) -> Result<bool> {
        if !self.checked {
            return Err(Error::Unsupported);
        }
        if self.is_poisoned() {
            return Err(Error::Poisoned);
        }
        if self.has_unsynced_changes() {
            return Ok(false);
        }
        if cursor.next == Key::default() {
            self.cache.clear();
        }
        let mut budget = 16;
        for _ in 0..16 {
            let Some(p) = self.seek(&cursor.next)? else {
                return Ok(true);
            };
            let key = self.path_key(&p)?;
            if key != cursor.next {
                cursor.offset = 0;
            }
            if key.a & 15 == T_EXTENT {
                let ino = key.a >> 4;
                let e = self.ext_at(&p, ino)?.map_err(|_| Error::Corrupt)?;
                let sums = self.sums(ino, e)?;
                let count = e.len.saturating_sub(cursor.offset).min(budget);
                if count == 0 {
                    cursor.offset = 0;
                } else {
                    self.disk
                        .read(e.disk + cursor.offset, &mut self.stage[..count as usize * BS])?;
                }
                for j in 0..count as usize {
                    let d = e.disk + cursor.offset;
                    self.verify(ino, e, &sums, d, crc32c(&self.stage[j * BS..(j + 1) * BS]))?;
                    cursor.blocks += 1;
                    cursor.offset += 1;
                    budget -= 1;
                    if budget == 0 {
                        cursor.next = key;
                        return Ok(false);
                    }
                }
            }
            cursor.offset = 0;
            cursor.next = if key.b != u64::MAX {
                Key { b: key.b + 1, ..key }
            } else if key.a != u64::MAX {
                Key { a: key.a + 1, b: 0 }
            } else {
                return Ok(true);
            };
        }
        Ok(false)
    }
}
