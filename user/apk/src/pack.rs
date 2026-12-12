//! Pack an edited workspace using the guest filesystem.
use super::*;
use alloc::collections::BTreeSet;
use yarixos_rt::fs;
use yarix_apk::pack::{Identity, LIMIT, Writer};

fn io(e: yarixos_rt::Error) -> String {
    format!("{e:?}")
}
fn collect(root: &str) -> Result<(BTreeSet<String>, Vec<String>), String> {
    let mut directories = Vec::new();
    let mut files = BTreeSet::new();
    let mut todo = alloc::vec![String::new()];
    while let Some(prefix) = todo.pop() {
        for item in fs::read_dir(&format!("{root}/{prefix}")).map_err(io)? {
            let item = item.map_err(io)?;
            let name = format!("{prefix}{}", item.name);
            if item.name.chars().any(char::is_control)
                || item.name.contains(['/', '\\'])
                || matches!(item.name.as_str(), "" | "." | "..")
            {
                return Err("Invalid workspace name".into());
            }
            if item.is_dir() {
                directories.push(name.clone());
                todo.push(format!("{name}/"));
            } else if item.is_file() {
                files.insert(name);
            } else {
                return Err(format!("Unsupported workspace entry: {name}"));
            }
        }
    }
    directories.sort();
    Ok((files, directories))
}

pub enum Signing {
    Debug,
    Unsigned,
    Keystore {
        path: String,
        alias: String,
        password: zeroize::Zeroizing<String>,
        keypass: zeroize::Zeroizing<String>,
    },
}
impl Signing {
    fn identity(self) -> Result<Option<Identity>, String> {
        match self {
            Self::Unsigned => Ok(None),
            Self::Debug => debug_identity().map(Some),
            Self::Keystore {
                path,
                alias,
                password,
                keypass,
            } => {
                let file = File::open(&path).map_err(io)?;
                let size = file.metadata().map_err(io)?.size;
                if size > 4 << 20 {
                    return Err("Keystore exceeds 4 MiB".into());
                }
                let mut bytes = zeroize::Zeroizing::new(alloc::vec![0;size as usize]);
                file.read_exact(&mut bytes).map_err(io)?;
                yarix_apk::pack::store::identity(&bytes, &alias, &password, &keypass).map(Some)
            }
        }
    }
}
pub fn content_root(dir: &str) -> Result<String, String> {
    for root in [String::from(dir), fs::path::join(dir, "files")] {
        let path = fs::path::join(&root, "AndroidManifest.xml");
        if let Ok(file) = File::open(&path) {
            let mut header = [0; 4];
            if file.read_exact(&mut header).is_ok() && header == [3, 0, 8, 0] {
                return Ok(root);
            }
            return Err("The manifest must be compiled Android XML. Choose the workspace or its files folder.".into());
        }
    }
    Err("Choose a workspace or a folder containing AndroidManifest.xml".into())
}

pub fn build(dir: &str, dest: &str, sign: Signing) -> Result<(), String> {
    let identity = sign.identity()?;
    build_with_identity(dir, dest, identity.as_ref())
}

pub fn build_with_identity(
    dir: &str,
    dest: &str,
    identity: Option<&Identity>,
) -> Result<(), String> {
    let cwd = yarixos_rt::env::current_dir();
    let dir = fs::path::resolve(&cwd, dir);
    let dest = fs::path::resolve(&cwd, dest);
    if dest == dir || dest.starts_with(&format!("{dir}/")) {
        return Err("Choose an output outside the workspace".into());
    }
    let root = content_root(&dir)?;
    let (files, directories) =
        collect(&root).map_err(|e| format!("Cannot read APK files in {root}: {e}"))?;
    // Reuse compressed bytes only when the workspace still matches the snapshot.
    let snapshot = if root != dir {
        File::open(&fs::path::join(&dir, "original.apk"))
            .ok()
            .and_then(|file| {
                let package = yarix_apk::index_for_pack(file.metadata().ok()?.size, |at, b| {
                    read_at(&file, at, b)
                })
                .ok()?;
                Some((file, package))
            })
    } else {
        None
    };
    let stage = format!("{dest}.packing-{}", yarixos_rt::start::pid());
    let file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&stage)
        .map_err(io)?;
    let result = (|| {
        let mut zip = Writer::default();
        for name in &directories {
            zip.directory(name)?;
        }
        for name in files {
            let edited = File::open(&format!("{root}/{name}")).map_err(io)?;
            let len = edited.metadata().map_err(io)?.size;
            if len > LIMIT as u64 {
                return Err(format!("Entry exceeds pack limit: {name}"));
            }
            let mut bytes = alloc::vec![0;len as usize];
            edited.read_exact(&mut bytes).map_err(io)?;
            if let Some((baseline, package)) = &snapshot {
                zip.file(&name, &bytes, package, |at, b| read_at(baseline, at, b))?;
            } else {
                zip.workspace_file(&name, &bytes)?;
            }
        }
        let apk = zip.finish(identity)?;
        file.write_all(&apk).map_err(io)?;
        file.sync_all().map_err(io)?;
        File::create_new(&dest).map_err(io)?;
        if let Err(e) = fs::rename(&stage, &dest) {
            let _ = fs::remove_file(&dest);
            return Err(io(e));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&stage);
    }
    result
}

const OLD_DEBUG_KEY: &str = "/data/etc/apk-debug.p256";
const DEBUG_DIR: &str = "/data/etc/apk-debug-identity";
const DEBUG_KEY: &str = "/data/etc/apk-debug-identity/key";
fn read_seed(path: &str) -> Result<Identity, String> {
    let file = File::open(path).map_err(io)?;
    if file.metadata().map_err(io)?.size != 32 {
        return Err("Invalid guest debug key".into());
    }
    let mut bytes = zeroize::Zeroizing::new([0; 32]);
    file.read_exact(&mut bytes[..]).map_err(io)?;
    Identity::debug(&bytes[..])
}
fn debug_identity() -> Result<Identity, String> {
    if fs::exists(OLD_DEBUG_KEY) {
        return read_seed(OLD_DEBUG_KEY);
    }
    if fs::exists(DEBUG_DIR) {
        return read_seed(DEBUG_KEY);
    }
    fs::create_dir_all("/data/etc").map_err(io)?;
    let mut seed = zeroize::Zeroizing::new([0u8; 32]);
    yarixos_rt::random::fill(&mut seed[..]).map_err(io)?;
    let id = Identity::debug(&seed[..])?;
    let stage = format!("{DEBUG_DIR}.new-{}", yarixos_rt::start::pid());
    fs::create_dir(&stage).map_err(io)?;
    let publish = (|| {
        let file = File::create_new(&format!("{stage}/key")).map_err(io)?;
        file.write_all(&seed[..])
            .and_then(|_| file.sync_all())
            .map_err(io)?;
        fs::rename(&stage, DEBUG_DIR).map_err(io)
    })();
    if let Err(e) = publish {
        let _ = fs::remove_dir_all(&stage);
        return if fs::exists(DEBUG_KEY) {
            read_seed(DEBUG_KEY)
        } else {
            Err(e)
        };
    }
    Ok(id)
}

/// For unattended signing, accept secrets only from a redirected file.
pub fn read_credentials(io: &mut Io, key: &str, alias: &str) -> Result<Signing, String> {
    let stream = io
        .input
        .as_mut()
        .ok_or("Redirect keystore passwords on stdin")?;
    let ty = stream.handle().info().map_err(self::io)?.obj_type;
    if !matches!(ty, yarixos_rt::abi::obj::FILE) {
        return Err("Use the masked GUI prompt or redirect keystore passwords on stdin".into());
    }
    let mut secret = zeroize::Zeroizing::new(alloc::vec![0;8194]);
    let mut used = 0;
    while used < secret.len() {
        let n = stream.read(&mut secret[used..]).map_err(self::io)?;
        if n == 0 {
            break;
        }
        used += n;
    }
    if used == secret.len() {
        return Err("Password input too long".into());
    }
    let mut lines = core::str::from_utf8(&secret[..used])
        .map_err(|_| "Passwords must be UTF-8")?
        .lines();
    let password = lines.next().ok_or("Missing keystore password")?;
    let keypass = lines.next().unwrap_or("");
    if lines.next().is_some() {
        return Err("Expected store password and optional key password".into());
    }
    Ok(Signing::Keystore {
        path: key.into(),
        alias: alias.into(),
        password: zeroize::Zeroizing::new(password.into()),
        keypass: zeroize::Zeroizing::new(keypass.into()),
    })
}
