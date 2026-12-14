//! Read-only files from the same system-image format used by the ARM kernel.
use crate::once::Once;
use alloc::{collections::BTreeMap, string::String};
use yarixos_abi::{DirEntry, Stat, fs, image as format};

#[derive(Clone, Copy)]
pub struct Node {
    ino: u64,
    pub data: Option<&'static [u8]>,
    pub path: &'static str,
}
static NODES: Once<BTreeMap<&'static str, Node>> = Once::new();
fn image_bytes() -> &'static [u8] {
    // The image packer page-aligns each file. Preserve that alignment at link
    // time so LinuxRun can map complete immutable file pages directly.
    const BYTES: &[u8] = include_bytes!(concat!(env!("YARIX_NATIVE_PROGRAMS"), "/system.img"));
    #[repr(C, align(4096))]
    struct Image([u8; BYTES.len()]);
    static IMAGE: Image = Image(*include_bytes!(concat!(env!("YARIX_NATIVE_PROGRAMS"), "/system.img")));
    &IMAGE.0
}

/// Recover a static slice only when the loader's bytes belong to the boot image.
pub fn immutable(data: &[u8]) -> Option<&'static [u8]> {
    let image = image_bytes();
    let start = (data.as_ptr() as usize).checked_sub(image.as_ptr() as usize)?;
    image.get(start..start.checked_add(data.len())?)
}

pub fn mount() {
    let data = image_bytes();
    let u32at = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize;
    let u64at = |b: &[u8], i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap()) as usize;
    assert_eq!(data[..8], format::MAGIC);
    assert_eq!(u32at(data, 8), format::VERSION as usize);
    assert_eq!(u64at(data, 16), data.len());
    let names = &data[u64at(data, 32)..][..u64at(data, 40)];
    let entries = &data[u64at(data, 24)..];
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "",
        Node {
            ino: 0,
            path: "",
            data: None,
        },
    );
    for i in 0..u32at(data, 12) {
        let e = &entries[i * format::ENTRY_SIZE..][..format::ENTRY_SIZE];
        let path = core::str::from_utf8(&names[u32at(e, 0)..][..u32at(e, 4)]).unwrap();
        for (index, _) in path.match_indices('/') {
            let dir = &path[..index];
            nodes.entry(dir).or_insert(Node {
                ino: 0,
                path: dir,
                data: None,
            });
        }
        let file = &data[u64at(e, 8)..][..u64at(e, 16)];
        assert!(
            nodes
                .insert(
                    path,
                    Node {
                        ino: 0,
                        path,
                        data: Some(file)
                    }
                )
                .is_none()
        );
    }
    nodes.entry("media").or_insert(Node{ino:0,path:"media",data:None});
    for (i, node) in nodes.values_mut().enumerate() { node.ino = i as u64 + 1; }
    NODES.call_once(|| nodes);
}
pub fn lookup(path: &[u8]) -> Option<Node> {
    let path = core::str::from_utf8(path).ok()?.strip_prefix('/')?;
    let mut normalized = String::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                normalized.truncate(normalized.rfind('/').unwrap_or(0));
            }
            name => {
                if !normalized.is_empty() {
                    normalized.push('/');
                }
                normalized.push_str(name);
            }
        }
    }
    NODES.get()?.get(normalized.as_str()).copied()
}
impl Node {
    fn children(self) -> impl Iterator<Item = &'static Node> {
        NODES.get().unwrap().values().filter(move |n| {
            !n.path.is_empty() && n.path.rsplit_once('/').map_or("", |v| v.0) == self.path
        })
    }
    pub fn stat(self) -> Stat {
        Stat {
            ino: self.ino,
            fs_id: 1,
            size: self
                .data
                .map_or_else(|| self.children().count(), |d| d.len()) as _,
            kind: if self.data.is_some() {
                fs::KIND_FILE
            } else {
                fs::KIND_DIR
            },
            mode: 0o555,
            nlink: 1,
            flags: fs::FLAG_READ_ONLY,
            ..Default::default()
        }
    }
    pub fn entries(self, skip: usize) -> impl Iterator<Item = DirEntry> {
        let shared = (self.path.is_empty() && crate::shared::root().is_some()).then(|| {
            let mut entry = DirEntry::empty();
            entry.kind = fs::KIND_DIR;
            entry.name[..6].copy_from_slice(b"shared");
            entry.name_len = 6;
            entry
        });
        self.children().map(|node| {
            let st = node.stat();
            let name = node.path.rsplit('/').next().unwrap().as_bytes();
            let mut entry = DirEntry::empty();
            entry.kind = st.kind;
            entry.size = st.size;
            entry.name[..name.len()].copy_from_slice(name);
            entry.name_len = name.len() as _;
            entry
        }).chain(shared).skip(skip)
    }
}

pub fn stats()->yarixos_abi::StatFs{
    let bytes=include_bytes!(concat!(env!("YARIX_NATIVE_PROGRAMS"),"/system.img")).len();
    let mut st=yarixos_abi::StatFs{fs_id:1,block_size:4096,total_blocks:bytes.div_ceil(4096) as u64,flags:fs::FLAG_READ_ONLY,..Default::default()};st.name[..12].copy_from_slice(b"system image");st
}
