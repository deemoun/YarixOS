use alloc::{format, string::String, vec, vec::Vec};
use yarix_fs::{
    BlockDevice,
    gpt::{self, Guid, Partition},
};
use yarixos_rt::fs::{self, File};
pub type Result<T> = core::result::Result<T, String>;
pub const TYPES: [&str; 6] = ["yarix-fs", "FAT32", "exFAT", "ext2", "ext3", "Btrfs"];
const BASIC: Guid = Guid(
    0xebd0a0a2,
    0xb9e5,
    0x4433,
    [0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99, 0xc7],
);
const LINUX: Guid = Guid(
    0x0fc63daf,
    0x8483,
    0x4772,
    [0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4],
);
#[derive(Clone)]
pub struct Spec {
    pub kind: usize,
    pub name: String,
    pub mib: u64,
    pub source: String,
}
pub fn check(s: &Spec) -> Result<()> {
    if s.kind >= TYPES.len() || !(1..=2048).contains(&s.mib) {
        return Err("Choose a size from 1 to 2048 MiB".into());
    }
    if s.name.encode_utf16().count() > 36 || s.name.chars().any(char::is_control) {
        return Err("GPT names allow up to 36 UTF-16 units and no control characters".into());
    }
    if s.kind == 1 && s.mib < 34 {
        return Err("FAT32 needs at least 34 MiB".into());
    }
    if matches!(s.kind, 3 | 4)
        && s.source.is_empty()
        && (s.mib > 128 || s.mib < if s.kind == 4 { 8 } else { 2 })
    {
        return Err("Use 2–128 MiB for ext2 or 8–128 MiB for ext3".into());
    }
    Ok(())
}
pub(super) fn guid() -> Result<Guid> {
    let mut bytes = [0u8; 16];
    if yarixos_rt::sys::random(&mut bytes).map_err(err)? != 16 {
        return Err("Random identifier unavailable".into());
    }
    bytes[7] = (bytes[7] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    Ok(Guid::from_bytes(&bytes))
}
pub fn err(e: yarixos_rt::Error) -> String {
    format!("{e}")
}
pub fn read(f: &File, mut at: u64, mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        let n = f.read_at(buf, at).map_err(err)?;
        if n == 0 {
            return Err("Unexpected end of image".into());
        }
        at += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}
pub struct Slice<'a> {
    pub file: &'a File,
    pub start: u64,
    pub len: u64,
}
impl Slice<'_> {
    pub fn put(&self, off: u64, data: &[u8]) -> Result<()> {
        if off
            .checked_add(data.len() as u64)
            .is_none_or(|n| n > self.len)
        {
            return Err("Write exceeds partition".into());
        }
        self.file.write_all_at(data, self.start + off).map_err(err)
    }
}
impl BlockDevice for Slice<'_> {
    fn block_size(&self) -> usize {
        512
    }
    fn num_blocks(&self) -> u64 {
        self.len / 512
    }
    fn read_only(&self) -> bool {
        false
    }
    fn read_blocks(&self, l: u64, b: &mut [u8]) -> yarix_fs::Result<()> {
        if l > self.num_blocks() || b.len() as u64 > self.len - l * 512 {
            return Err(yarix_fs::Error::Io);
        }
        read(self.file, self.start + l * 512, b).map_err(|_| yarix_fs::Error::Io)
    }
    fn write_blocks(&self, l: u64, b: &[u8]) -> yarix_fs::Result<()> {
        self.put(l.checked_mul(512).ok_or(yarix_fs::Error::Io)?, b)
            .map_err(|_| yarix_fs::Error::Io)
    }
    fn flush(&self) -> yarix_fs::Result<()> {
        self.file.sync_all().map_err(|_| yarix_fs::Error::Io)
    }
}
fn fat(v: &Slice, id: Guid) -> Result<()> {
    let sectors = v.num_blocks() as usize;
    let g = yarix_fs::fat32_layout::geometry(sectors)?;
    let (boot, info) = yarix_fs::fat32_layout::boot_records(
        &g,
        sectors,
        (v.start / 512) as u32,
        *b"NO NAME    ",
        2,
        1,
        3,
        id.0,
    );
    for base in [0, 6 * 512] {
        v.put(base, &boot)?;
        v.put(base + 512, &info)?;
        v.put(base + 1534, &[85, 170])?;
    }
    for i in 0..2 {
        v.put(
            (32 + i * g.fat_sectors as u64) * 512,
            &[248, 255, 255, 15, 255, 255, 255, 15, 255, 255, 255, 15],
        )?;
    }
    Ok(())
}
fn identify(f: &File, start: u64, len: u64) -> Result<&'static str> {
    let mut h = [0u8; 2048];
    if len < 2048 {
        return Ok("Unknown");
    }
    read(f, start, &mut h)?;
    if len >= 8192
        && matches!(
            yarix_fs::probe(&Slice {
                file: f,
                start,
                len
            }),
            Ok(yarix_fs::Probe::YarixFs)
        )
    {
        return Ok("yarix-fs");
    }
    if &h[3..11] == b"EXFAT   " {
        return Ok("exFAT");
    }
    if &h[82..90] == b"FAT32   " && h[510..512] == [85, 170] {
        return Ok("FAT32");
    }
    if h[1080..1082] == [83, 239] {
        let flags = u32::from_le_bytes(h[1120..1124].try_into().unwrap());
        return Ok(if flags & !2 != 0 {
            "ext4 or other ext"
        } else if h[1116] & 4 != 0 {
            "ext3"
        } else {
            "ext2"
        });
    }
    if len >= 65608 {
        let mut magic = [0; 8];
        read(f, start + 65600, &mut magic)?;
        if &magic == b"_BHRfS_M" {
            return Ok("Btrfs");
        }
    }
    Ok("Unknown")
}
pub fn create(path: &str, specs: &[Spec]) -> Result<()> {
    if specs.is_empty() || specs.len() > 128 {
        return Err("Add 1 to 128 partitions".into());
    }
    let disk = guid()?;
    let mut parts = Vec::new();
    let mut next = 2048;
    for s in specs {
        check(s)?;
        let n = s.mib * 2048;
        let kind = match s.kind {
            0 => gpt::YARIX_DATA_TYPE,
            1 | 2 => BASIC,
            _ => LINUX,
        };
        parts.push(Partition {
            type_guid: kind,
            guid: guid()?,
            name: if s.name.is_empty() {
                TYPES[s.kind].into()
            } else {
                s.name.clone()
            },
            first_lba: next,
            last_lba: next + n - 1,
        });
        next += n;
    }
    let sectors = next + 33;
    let f = File::create_new(path).map_err(err)?;
    let result = (|| {
        f.set_len(sectors * 512).map_err(err)?;
        for (p, s) in parts.iter().zip(specs) {
            let v = Slice {
                file: &f,
                start: p.first_lba * 512,
                len: s.mib << 20,
            };
            if !s.source.is_empty() {
                let src = File::open(&s.source).map_err(err)?;
                let m = src.metadata().map_err(err)?;
                if !m.is_file() || m.len() != v.len || identify(&src, 0, m.len())? != TYPES[s.kind]
                {
                    return Err(
                        "Source must be a matching raw filesystem of the selected size".into(),
                    );
                }
                if s.kind == 5 {
                    let mut fields = [0; 32];
                    read(&src, 65536 + 112, &mut fields)?;
                    if u64::from_le_bytes(fields[..8].try_into().unwrap()) > v.len
                        || u64::from_le_bytes(fields[24..32].try_into().unwrap()) != 1
                    {
                        return Err(
                            "Btrfs import requires a complete single-device filesystem".into()
                        );
                    }
                }
                let mut buf = vec![0; 65536];
                let mut pos = 0;
                while pos < v.len {
                    let n = (v.len - pos).min(buf.len() as u64) as usize;
                    read(&src, pos, &mut buf[..n])?;
                    if buf[..n].iter().any(|&x| x != 0) {
                        v.put(pos, &buf[..n])?
                    }
                    pos += n as u64;
                }
            } else {
                match s.kind {
                    0 => yarix_fs::format(
                        &v,
                        &yarix_fs::FormatOptions {
                            uuid: u64::from_le_bytes(p.guid.bytes()[..8].try_into().unwrap()),
                            ..Default::default()
                        },
                    )
                    .map_err(|e| format!("yarix-fs: {e:?}"))?,
                    1 => fat(&v, p.guid)?,
                    2 => super::formats::exfat(&v, p.guid)?,
                    3 | 4 => super::formats::ext(&v, p.guid, s.kind == 4)?,
                    _ => {}
                }
            }
        }
        for (lba, data) in gpt::build(sectors, disk, &parts) {
            f.write_all_at(&data, lba * 512).map_err(err)?
        }
        f.sync_all().map_err(err)?;
        if gpt::read_at(sectors, |at, b| read(&f, at, b))? != parts {
            return Err("GPT verification failed".into());
        }
        Ok(())
    })();
    drop(f);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}
pub fn inspect(path: &str) -> Result<Vec<String>> {
    let f = File::open(path).map_err(err)?;
    let size = f.metadata().map_err(err)?.len();
    let parts = gpt::read_at(size / 512, |at, b| read(&f, at, b))?;
    let mut rows = Vec::new();
    for p in parts {
        let n = (p.last_lba - p.first_lba + 1) * 512;
        let v = Slice {
            file: &f,
            start: p.first_lba * 512,
            len: n,
        };
        let fs = if p.type_guid == gpt::YARIX_DATA_TYPE
            && matches!(yarix_fs::probe(&v), Ok(yarix_fs::Probe::YarixFs))
        {
            "yarix-fs"
        } else {
            identify(&f, v.start, n)?
        };
        rows.push(format!(
            "{}    {} MiB    {}    LBA {}",
            p.name,
            n >> 20,
            if fs == "Unknown" {
                "Unformatted / unknown"
            } else {
                fs
            },
            p.first_lba
        ));
    }
    Ok(rows)
}
