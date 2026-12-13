//! Snapshot records occupy reserved bytes of the alternating superblocks.
//! An ancestor generation pins old blocks without a scan at snapshot time.
//! Only pruning and rollback trace the union of reachable blocks.
use crate::{BS, BlockDevice, Error, Fs, Kind, Result, crc::crc32c, layout::*, node};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::fmt::Write;

const MAX: usize = 32;
const SLOT: usize = 112;
const START: usize = 160;
const _: () = assert!(START + MAX * SLOT <= BS - 4);

#[derive(Clone, Default)]
pub(crate) struct Catalog {
    entries: Vec<Entry>,
    pub(crate) head: u64,
    pending: u64,
    limit: u8,
    pub(crate) flip: bool,
}
#[derive(Clone)]
struct Entry {
    name: String,
    id: u64,
    root: u64,
    level: usize,
    nodes: u64,
    time: u64,
    auto: bool,
}
fn valid(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && !matches!(name, "." | "..")
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
impl Catalog {
    pub(crate) fn decode(sb: &Super, b: &[u8]) -> Result<Self> {
        if sb.incompat & SNAPSHOTS == 0 {
            return Ok(Self {
                limit: 4,
                ..Default::default()
            });
        }
        let mut c = Self {
            head: get64(b, 128),
            pending: get64(b, 136),
            limit: b[144],
            flip: b[146] == 1,
            entries: Vec::new(),
        };
        if b[146] > 1 || !(1..=16).contains(&c.limit) || b[145] as usize > MAX {
            return Err(Error::Corrupt);
        }
        for i in 0..b[145] as usize {
            let s = &b[START + i * SLOT..][..SLOT];
            let len = s[43] as usize;
            if len > 48 || s[42] > 1 {
                return Err(Error::Corrupt);
            }
            let e = Entry {
                name: core::str::from_utf8(&s[48..48 + len])
                    .map_err(|_| Error::Corrupt)?
                    .to_string(),
                id: get64(s, 0),
                root: get64(s, 16),
                nodes: get64(s, 24),
                time: get64(s, 32),
                level: get16(s, 40) as usize,
                auto: s[42] != 0,
            };
            if !valid(&e.name)
                || e.id <= c.entries.last().map_or(0, |v| v.id)
                || e.id > sb.seq
                || e.root < 2 + 2 * sb.bm_blocks
                || e.root >= sb.total
                || e.nodes == 0
                || e.nodes > sb.used
                || e.level >= node::MAX_LEVELS
                || c.entries.iter().any(|v| v.name == e.name)
            {
                return Err(Error::Corrupt);
            }
            c.entries.push(e);
        }
        let automatic = c.entries.iter().filter(|e| e.auto).count();
        if automatic > c.limit as usize
            || c.entries.len() - automatic > 16
            || !c.contains(c.head)
            || !c.contains(c.pending)
        {
            return Err(Error::Corrupt);
        }
        Ok(c)
    }
    fn contains(&self, id: u64) -> bool {
        id == 0 || self.entries.iter().any(|e| e.id == id)
    }
    pub(crate) fn enabled(&self) -> bool {
        self.flip || !self.entries.is_empty() || self.limit != 4
    }
    pub(crate) fn encode(&self, b: &mut [u8]) {
        if !self.enabled() {
            return;
        }
        put64(b, 128, self.head);
        put64(b, 136, self.pending);
        b[144] = self.limit;
        b[146] = self.flip as u8;
        b[145] = self.entries.len() as u8;
        for (i, e) in self.entries.iter().enumerate() {
            let s = &mut b[START + i * SLOT..][..SLOT];
            put64(s, 0, e.id);
            put64(s, 16, e.root);
            put64(s, 24, e.nodes);
            put64(s, 32, e.time);
            put16(s, 40, e.level as u16);
            s[42] = e.auto as u8;
            s[43] = e.name.len() as u8;
            s[48..48 + e.name.len()].copy_from_slice(e.name.as_bytes());
        }
        put32(b, BS - 4, crc32c(&b[..BS - 4]));
    }
    fn remove(&mut self, i: usize) {
        let old = self.entries.remove(i);
        if self.head == old.id {
            self.head = 0;
        }
    }
    // After deleting the active base, other branches can still share a subset
    // of its blocks. Use exact pins until a new base is taken.
    fn needs_pins(&self) -> bool {
        self.head == 0 && !self.entries.is_empty()
    }
    fn prune(&mut self) -> bool {
        let mut changed = false;
        while self.entries.iter().filter(|e| e.auto).count() > self.limit as usize {
            let i = self.entries.iter().position(|e| e.auto).unwrap();
            self.remove(i);
            changed = true;
        }
        changed
    }
    fn find(&self, name: &str) -> Result<Entry> {
        self.entries
            .iter()
            .find(|e| e.name == name)
            .cloned()
            .ok_or(Error::NotFound)
    }
}

impl<D: BlockDevice> Fs<D> {
    // Read-only tree view under the same exclusive volume lock. No Path survives the swap.
    fn view<T>(&mut self, e: &Entry, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let old = (self.root, self.root_level, self.nodes, self.ro);
        (self.root, self.root_level, self.nodes, self.ro) = (e.root, e.level, e.nodes, true);
        let old_policy = self.policy.clone();
        let result = if self.security {
            self.load_policy().and_then(|_| read(self))
        } else {
            read(self)
        };
        self.policy = old_policy;
        (self.root, self.root_level, self.nodes, self.ro) = old;
        result
    }

    // Trace each root independently. Metadata has one owner per root. Only
    // shared-extent volumes allow repeated data references within a root.
    fn trace(&mut self, refs: &mut [u64], limit: u64, verify: bool) -> Result<()> {
        self.walk_refs(refs, limit, verify, false)
    }
    pub(crate) fn rebuild_shares(&mut self) -> Result<()> {
        let mut refs = vec![0; self.total.div_ceil(64) as usize];
        self.walk_refs(&mut refs, self.seq, false, true)
    }
    fn walk_refs(&mut self, refs: &mut [u64], limit: u64, verify: bool, rebuild: bool) -> Result<()> {
        let mut data = if self.shared {
            vec![0u64; refs.len()]
        } else {
            Vec::new()
        };
        let mut seen = vec![0u64; refs.len()];
        let mut mark = |d: u64| -> Result<()> {
            let word = &mut seen[(d / 64) as usize];
            let mask = 1 << (d % 64);
            if *word & mask != 0 {
                return Err(Error::Corrupt);
            }
            *word |= mask;
            Ok(())
        };
        let mut stack = vec![(self.root, self.root_level, limit)];
        let mut count = 0;
        while let Some((d, level, bound)) = stack.pop() {
            self.check_ptr(d)?;
            if !self.space.is_used(d) {
                return Err(Error::Corrupt);
            }
            mark(d)?;
            count += 1;
            if count > self.nodes {
                return Err(Error::Corrupt);
            }
            let ci = self.nget(d, level, bound)?;
            let b = &self.cache.buf(ci)[..];
            let generation = node::txn(b);
            for i in 0..node::nitems(b) {
                if level > 0 {
                    stack.push((node::child(b, i), level - 1, generation));
                    continue;
                }
                let k = node::key(b, i);
                if k.a & 15 != T_EXTENT {
                    continue;
                }
                let v = node::val(b, i);
                let e = Ext::decode(k.b, v, self.data_start, self.total, generation, self.checked)?;
                for j in 0..e.len {
                    if !self.space.is_used(e.disk + j) {
                        return Err(Error::Corrupt);
                    }
                    let block = e.disk + j;
                    if self.shared {
                        let w = &mut data[(block / 64) as usize];
                        let bit = 1 << (block % 64);
                        if *w & bit == 0 {
                            mark(block)?;
                            *w |= bit;
                        } else if rebuild {
                            self.extra.add(block, block + 1)?;
                        }
                    } else {
                        mark(block)?;
                    }
                    if verify && self.checked {
                        self.disk.read(e.disk + j, &mut self.stage[..BS])?;
                        if crc32c(&self.stage[..BS]) != get32(v, EXT_LEN + 4 * j as usize) {
                            return Err(Error::Corrupt);
                        }
                    }
                }
            }
        }
        if count != self.nodes {
            return Err(Error::Corrupt);
        }
        for (dst, src) in refs.iter_mut().zip(seen) {
            *dst |= src
        }
        Ok(())
    }

    pub(crate) fn trace_snapshots(&mut self, refs: &mut [u64], verify: bool) -> Result<()> {
        for e in self.catalog.entries.clone() {
            self.view(&e, |fs| fs.trace(refs, e.id, verify))?;
        }
        Ok(())
    }
    pub(crate) fn rebuild_pins(&mut self) -> Result<()> {
        if self.catalog.needs_pins() {
            let mut bits = vec![0u64; self.total.div_ceil(64) as usize];
            self.trace_snapshots(&mut bits, false)?;
            self.pins = bits;
        }
        Ok(())
    }
    fn publish_catalog(&mut self, next: Catalog, collect: bool) -> Result<()> {
        if collect {
            let mut refs = vec![0u64; self.total.div_ceil(64) as usize];

            for e in &next.entries {
                self.view(e, |fs| fs.trace(&mut refs, e.id, false))?;
            }
            let pins = if next.needs_pins() { refs.clone() } else { Vec::new() };
            self.trace(&mut refs, self.seq, false)?;
            self.pins = pins;
            // No allocation can intervene before the bitmap and root set commit together.
            for d in self.data_start..self.total {
                if self.space.is_used(d) && refs[(d / 64) as usize] & (1 << (d % 64)) == 0 {
                    self.cache.discard(d);
                    self.space.free_deferred(d, 1)?;
                }
            }
        }
        if !next.needs_pins() {
            self.pins = Vec::new();
        }
        self.catalog = next;
        self.mutations += 1;
        if collect {
            return self.commit();
        }
        // No allocation change. Publish just the alternate superblock, retaining
        // the same bitmap. The next regular commit must use the opposite bitmap.
        self.catalog.flip = !self.catalog.flip;
        let result = self.write_super();
        if let Err(e) = result {
            self.poison(e);
        }
        result
    }
    /// Pin a committed tree. Manual snapshots are never pruned automatically.
    pub fn snapshot_create(&mut self, name: &str) -> Result<()> {
        if !valid(name) || name.starts_with("pre-update-") {
            return Err(Error::InvalidName);
        }
        self.create_root(Some(name)).map(drop)
    }
    fn create_root(&mut self, name: Option<&str>) -> Result<String> {
        self.writable()?;
        self.sync()?;
        let id = self.txn;
        let label = name.map(String::from).unwrap_or_else(|| format!("pre-update-{id}"));
        let mut next = self.catalog.clone();
        if next.entries.iter().any(|e| e.name == label) {
            return Err(Error::Exists);
        }
        if name.is_some() && next.entries.iter().filter(|e| !e.auto).count() >= 16 {
            return Err(Error::NoSpace);
        }
        next.entries.push(Entry {
            name: label.clone(),
            id,
            root: self.root,
            level: self.root_level,
            nodes: self.nodes,
            time: self.now(),
            auto: name.is_none(),
        });
        next.head = id;
        let collect = next.prune();
        self.publish_catalog(next, collect)?;
        Ok(label)
    }
    /// Delete a name and reclaim only blocks unreachable from all remaining trees.
    pub fn snapshot_delete(&mut self, name: &str) -> Result<()> {
        self.writable()?;
        self.sync()?;
        let mut next = self.catalog.clone();
        let i = next
            .entries
            .iter()
            .position(|e| e.name == name)
            .ok_or(Error::NotFound)?;
        next.remove(i);
        self.publish_catalog(next, true)
    }
    /// Schedule a root switch for the next writable mount. Recovery only.
    pub fn schedule_rollback(&mut self, name: &str) -> Result<()> {
        if !self.recovery || !self.ro || self.is_poisoned() || self.has_unsynced_changes() || self.fault.is_some() {
            return Err(Error::ReadOnly);
        }
        let e = self.catalog.find(name)?;
        self.cache.clear();
        let mut refs = vec![0u64; self.total.div_ceil(64) as usize];
        self.view(&e, |fs| fs.trace(&mut refs, e.id, true))?;
        let mut next = self.catalog.clone();
        next.pending = e.id;
        self.ro = false;
        let r = self.publish_catalog(next, false);
        self.ro = true;
        r
    }
    pub(crate) fn apply_rollback(&mut self) -> Result<()> {
        if self.catalog.pending == 0 {
            return Ok(());
        }
        let e = self
            .catalog
            .entries
            .iter()
            .find(|e| e.id == self.catalog.pending)
            .cloned()
            .ok_or(Error::Corrupt)?;
        (self.root, self.root_level, self.nodes) = (e.root, e.level, e.nodes);
        let mut next = self.catalog.clone();
        next.head = e.id;
        next.pending = 0;
        self.nget(e.root, e.level, e.id)?;
        if !self.inode(crate::ROOT_INO)?.is_dir() {
            return Err(Error::Corrupt);
        }
        self.publish_catalog(next, true)
    }
}

impl<D: BlockDevice> Fs<D> {
    /// Execute a snapshot operation. Only grant recovery and update authority to
    /// callers selected by the kernel. Reads carry a generation to detect name reuse.
    pub fn snapshot_request(&mut self, request: &str, recovery: bool, updater: bool) -> Result<Vec<u8>> {
        let (op, arg) = request.split_once(' ').unwrap_or((request, ""));
        if op == "accounts" {
            return self.manage(arg);
        }
        if op != "storage" {
            self.volume_admin()?;
        }
        match op {
            "list" if arg.is_empty() => {
                let mut text = format!("Automatic retention: {}\n", self.catalog.limit);
                for e in &self.catalog.entries {
                    let kind = if e.auto { "update" } else { "manual" };
                    let state = if self.catalog.pending == e.id {
                        " pending rollback"
                    } else {
                        ""
                    };
                    let _ = writeln!(
                        text,
                        "{}  {}  generation {}  {} ns{}",
                        e.name, kind, e.id, e.time, state
                    );
                }
                return Ok(text.into_bytes());
            }
            "storage" => return self.storage_request(arg),
            "create" => self.snapshot_create(arg)?,
            "delete" => self.snapshot_delete(arg)?,
            "auto" if updater && arg.is_empty() => {
                self.create_root(None)?;
            }
            "rollback" if recovery => self.schedule_rollback(arg)?,
            "rollback" => return Err(Error::ReadOnly),
            "retain" => {
                let limit = arg.parse::<u8>().map_err(|_| Error::Invalid)?;
                if !(1..=16).contains(&limit) {
                    return Err(Error::Invalid);
                }
                self.writable()?;
                self.sync()?;
                let mut next = self.catalog.clone();
                next.limit = limit;
                let collect = next.prune();
                self.publish_catalog(next, collect)?;
            }
            "read" => {
                let mut fields = arg.splitn(4, ' ');
                let mut field = || fields.next().ok_or(Error::Invalid);
                let e = self.catalog.find(field()?)?;
                let id = field()?.parse::<u64>().map_err(|_| Error::Invalid)?;
                let off = field()?.parse::<u64>().map_err(|_| Error::Invalid)?;
                if id != 0 && id != e.id {
                    return Err(Error::NotFound);
                }
                let path = field()?.strip_prefix("/data/").ok_or(Error::Invalid)?;
                if matches!(path.split('/').next(), Some(".secrets" | "modules"))
                    || path.contains('\0')
                    || path.split('/').any(|c| matches!(c, "" | "." | ".."))
                {
                    return Err(Error::Invalid);
                }
                return self.view(&e, |fs| {
                    let ino = fs.resolve(path)?;
                    fs.access(ino, 4)?;
                    let st = fs.stat(ino)?;
                    if st.kind != Kind::File {
                        return Err(Error::IsDir);
                    }
                    let mut out = vec![0; 10 + 32768];
                    put64(&mut out, 0, e.id);
                    put16(&mut out, 8, st.mode);
                    let n = fs.read_at(ino, off, &mut out[10..])?;
                    out.truncate(n + 10);
                    Ok(out)
                });
            }
            _ => return Err(Error::Invalid),
        }
        Ok(Vec::new())
    }
}
