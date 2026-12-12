use alloc::{string::String, vec::Vec};
use yarixos_rt::fs::{self, FsStats};
#[derive(Clone)]
pub struct Volume {
    pub path: String,
    pub stats: FsStats,
}

impl Volume {
    pub fn title(&self) -> &str {
        match self.path.as_str() {
            "/" => "System image",
            "/data" => "Data volume",
            "/shared" => "Host share",
            path => path,
        }
    }
}

/// The VFS exposes immediate child mounts as directory entries, including synthetic
/// mount points. Ordinary directories on the root image share its filesystem ID.
pub fn volumes() -> yarixos_rt::Result<Vec<Volume>> {
    let root = fs::statfs("/")?;
    let mut volumes = alloc::vec![Volume {
        path: "/".into(),
        stats: root
    }];
    for item in fs::read_dir("/")? {
        let Ok(item) = item else { continue };
        if !item.is_dir() {
            continue;
        }
        let path = fs::path::join("/", &item.name);
        let Ok(stats) = fs::statfs(&path) else {
            continue;
        };
        if !volumes.iter().any(|v| v.stats.fs_id == stats.fs_id) {
            volumes.push(Volume { path, stats });
        }
    }
    for base in ["/media", "/data"] {
        if base == "/data" {
            if let Ok(stats) = fs::statfs(base)
                && !volumes.iter().any(|v| v.stats.fs_id == stats.fs_id)
            {
                volumes.push(Volume {
                    path: base.into(),
                    stats,
                })
            }
            continue;
        }
        if let Ok(items) = fs::read_dir(base) {
            for item in items.flatten() {
                let path = fs::path::join(base, &item.name);
                if let Ok(stats) = fs::statfs(&path)
                    && !volumes.iter().any(|v| v.stats.fs_id == stats.fs_id)
                {
                    volumes.push(Volume { path, stats })
                }
            }
        }
    }
    volumes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(volumes)
}
