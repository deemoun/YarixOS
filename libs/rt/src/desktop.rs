//! Desktop links store one launch kind and one absolute target path. Arguments are never shell text.
use crate::{
    Error, Result,
    bundle::Bundle,
    fs,
    process::{Command, Process},
};
use alloc::{format, string::String};

pub const DIRECTORY: &str = "/data/home/Desktop";
pub const SUFFIX: &str = ".ylink";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Bundle,
    Program,
    Text,
    Html,
    Reveal,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Bundle => "bundle",
            Self::Program => "program",
            Self::Text => "text",
            Self::Html => "html",
            Self::Reveal => "reveal",
        }
    }
    pub fn open(self, target: &str) -> Result<Process> {
        fs::metadata(target)?;
        match self {
            Self::Bundle => Bundle::load(target)?.launch(),
            Self::Program => Command::new(target).spawn(),
            Self::Html => Command::new("/bin/terminal").arg("/bin/links").arg(target).spawn(),
            Self::Text => Command::new("/bin/editor").arg(target).spawn(),
            Self::Folder | Self::Reveal => Command::new("/bin/files").arg(target).spawn(),
        }
    }
}

pub fn read(path: &str) -> Result<(Kind, String)> {
    let file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len > 4096 {
        return Err(Error::TOO_BIG);
    }
    let mut bytes = alloc::vec![0; len as usize];
    file.read_exact(&mut bytes)?;
    let text = core::str::from_utf8(&bytes).map_err(|_| Error::INVALID)?;
    let (tag, target) = text.split_once('\n').ok_or(Error::INVALID)?;
    let kind = [
        Kind::Folder,
        Kind::Bundle,
        Kind::Program,
        Kind::Text,
        Kind::Html,
        Kind::Reveal,
    ]
    .into_iter()
    .find(|k| k.tag() == tag)
    .ok_or(Error::INVALID)?;
    if !target.starts_with('/') || target.contains('\0') {
        return Err(Error::INVALID);
    }
    Ok((kind, target.into()))
}

pub fn create(name: &str, kind: Kind, target: &str) -> Result<()> {
    if name.is_empty() || name.contains('/') || !target.starts_with('/') {
        return Err(Error::INVALID);
    }
    let record = format!("{}\n{}", kind.tag(), target);
    if record.len() > 4096 {
        return Err(Error::TOO_BIG);
    }
    fs::create_dir_all(DIRECTORY)?;
    for i in 1..=1000 {
        let suffix = if i == 1 {
            String::from(SUFFIX)
        } else {
            format!(" ({i}){SUFFIX}")
        };
        let mut n = name.len().min(255 - suffix.len());
        while !name.is_char_boundary(n) {
            n -= 1;
        }
        let path = format!("{DIRECTORY}/{}{suffix}", &name[..n]);
        match fs::File::create_new(&path) {
            Ok(f) => {
                if let Err(e) = f.write_all(record.as_bytes()).and_then(|_| f.sync_all()) {
                    let _ = fs::remove_file(&path);
                    return Err(e);
                }
                return Ok(());
            }
            Err(Error::ALREADY_EXISTS) => {
                if read(&path).is_ok_and(|(k, p)| k == kind && p == target) {
                    return Ok(());
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(Error::ALREADY_EXISTS)
}
