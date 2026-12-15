//! File activation shared by Files and the command-line and Linux desktop openers.
use crate::{
    Error, Result,
    bundle::Bundle,
    desktop::{self, Kind},
    env, fs, launch,
    process::{Command, Process},
};
use alloc::{format, string::String, vec};

enum Handler {
    Web,
    Desktop(Kind),
    Native,
    Linux,
    Calculator,
    Player,
    Music,
    Dos,
    Installer,
    Apk,
    Archive,
    FocusWriter,
    Viewer,
    Unavailable(Error),
}

pub struct Decision {
    path: String,
    target: String,
    mode: u32,
    format: &'static str,
    reason: &'static str,
    handler: Handler,
}

impl Decision {
    pub fn explain(&self) -> String {
        let handler = match self.handler {
            Handler::Web => "Browser",
            Handler::Desktop(Kind::Text) => "Editor",
            Handler::Desktop(Kind::Html) => "Browser",
            Handler::Desktop(Kind::Folder | Kind::Reveal) => "Files",
            Handler::Desktop(Kind::Bundle) => "application bundle",
            Handler::Desktop(Kind::Program) | Handler::Native => "native terminal",
            Handler::Calculator => "Calculator",
            Handler::Music => "YarixAmp",
            Handler::Player => "Player (libmpv)",
            Handler::Linux => "Linux Shell (linuxrun)",
            Handler::Dos => "DOSBox Pure",
            Handler::Installer => "Application Installer",
            Handler::Apk => "APK Inspector",
            Handler::FocusWriter => "FocusWriter",
            Handler::Viewer => "Document Viewer",
            Handler::Archive => "Archive Viewer",
            Handler::Unavailable(_) => "none",
        };
        format!(
            "{} | {} | mode {:04o} | handler: {} | {}",
            self.path,
            self.format,
            self.mode & 0o7777,
            handler,
            self.reason
        )
    }
    pub fn open(self) -> Result<Process> {
        let path = self.target.as_str();
        match self.handler {
            Handler::Viewer => launch::resolve("com.yarixos.focuswriter")?
                .command().arg("--view").arg(path).spawn(),
            Handler::FocusWriter => launch::open_with("com.yarixos.focuswriter", path),
            Handler::Archive => Command::new("/bin/archive").arg(path).spawn(),
            Handler::Web => Command::new("/bin/browser").arg(path).spawn(),
            Handler::Desktop(k) => k.open(path),
            Handler::Dos => launch::open_with("com.yarixos.dosbox", path),
            Handler::Installer => Command::new("/bin/terminal").args(["/bin/appctl", "prompt", path]).spawn(),
            Handler::Apk => Command::new("/bin/apk")
                .args(["inspect", "--gui", "--", path])
                .spawn(),
            Handler::Music => crate::media::open_audio(path),
            Handler::Player => crate::media::open_video(path),
            Handler::Calculator => launch::app("com.yarixos.calculator"),
            Handler::Native | Handler::Linux => {
                let mut term = Command::new("/bin/terminal");
                if matches!(self.handler, Handler::Linux) {
                    // env executes the absolute path through the Linux guest's execve,
                    // including programs on the writable x86 data volume.
                    term = term.args(["/bin/linuxrun", "/linux/bin/env", path]);
                } else {
                    term = term.arg(path);
                }
                term.current_dir(fs::path::parent(path).unwrap_or("/"))
                    .spawn()
            }
            Handler::Unavailable(e) => Err(e),
        }
    }
}

// Identify the ISO BMFF file-type box without matching other formats such as AVIF.
fn is_mp4(head: &[u8], size: u64) -> bool {
    if head.len() < 16 || &head[4..8] != b"ftyp" {
        return false;
    }
    let len = u32::from_be_bytes(head[..4].try_into().unwrap()) as usize;
    if len < 16 || len % 4 != 0 || len as u64 > size {
        return false;
    }
    let supported =
        |b: &[u8]| matches!(b, b"isom" | b"iso2" | b"mp41" | b"mp42" | b"avc1" | b"M4V ");
    if matches!(
        &head[8..12],
        b"avif" | b"avis" | b"mif1" | b"heic" | b"heix"
    ) {
        return false;
    }
    supported(&head[8..12]) || head[16..len.min(head.len())].chunks_exact(4).any(supported)
}

fn bytes_at(file: &fs::File, mut offset: u64, mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        let n = file.read_at(buf, offset)?;
        if n == 0 {
            return Err(Error::INVALID);
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

// Shared libraries and PIE executables both use ET_DYN. Require an entry point
// inside an executable load segment before offering any launch action.
fn executable_entry(file: &fs::File, head: &[u8], size: u64) -> Result<bool> {
    let word = |offset| u64::from_le_bytes(head[offset..offset + 8].try_into().unwrap());
    let entry = word(24);
    let start = word(32);
    let stride = u16::from_le_bytes([head[54], head[55]]) as u64;
    let count = u16::from_le_bytes([head[56], head[57]]) as u64;
    if entry == 0
        || stride < 56
        || count > 1024
        || start
            .checked_add(stride * count)
            .is_none_or(|end| end > size)
    {
        return Ok(false);
    }
    for i in 0..count {
        let mut segment = [0; 56];
        bytes_at(file, start + stride * i, &mut segment)?;
        if segment[..4] == [1, 0, 0, 0] && segment[4] & 1 != 0 {
            let address = u64::from_le_bytes(segment[16..24].try_into().unwrap());
            let length = u64::from_le_bytes(segment[32..40].try_into().unwrap());
            let offset = u64::from_le_bytes(segment[8..16].try_into().unwrap());
            if entry.checked_sub(address).is_some_and(|v| v < length)
                && offset.checked_add(length).is_some_and(|v| v <= size)
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn writer_installed() -> bool {
    fs::metadata("/Applications/FocusWriter.app/app.json").is_ok_and(|m| m.is_file())
}

fn viewer_installed() -> bool {
    fs::metadata("/Applications/FocusWriter.app/share/viewer").is_ok_and(|m| m.is_file())
}

enum ZipKind {
    Apk,
    Document(&'static str),
    Preview(&'static str),
    Archive,
}

fn zip_kind(file: &fs::File, size: u64, ext: &str, head: &[u8]) -> Result<ZipKind> {
    use yarixos_archive::zip;
    let mut tail = vec![0; size.min(zip::TAIL as u64) as usize];
    bytes_at(file, size - tail.len() as u64, &mut tail)?;
    let mut d = zip::find_directory(&tail, size).map_err(|_| Error::INVALID)?;
    if let Some(at) = d.zip64_record {
        let mut record = [0; zip::ZIP64_RECORD];
        bytes_at(file, at, &mut record)?;
        d = zip::parse_zip64_record(&record, at).map_err(|_| Error::INVALID)?;
    }
    let mut directory = alloc::vec::Vec::new();
    directory
        .try_reserve_exact(d.size as usize)
        .map_err(|_| Error::NO_MEMORY)?;
    directory.resize(d.size as usize, 0);
    bytes_at(file, d.offset, &mut directory)?;
    let mut kind = ZipKind::Archive;
    for entry in zip::Entries::new(&directory, d.entries) {
        let e = entry.map_err(|_| Error::INVALID)?;
        if e.is_dir() || e.is_special() {
            continue;
        }
        match e.name {
            b"AndroidManifest.xml" => return Ok(ZipKind::Apk),
            b"ppt/presentation.xml" if ext == "pptx" => kind = ZipKind::Preview("PowerPoint"),
            b"xl/workbook.xml" if ext == "xlsx" => kind = ZipKind::Preview("Excel workbook"),
            b"word/document.xml" if ext == "docx" => kind = ZipKind::Document("Word document"),
            // Match FocusWriter's ODT reader. The first ZIP member must be
            // the uncompressed text mimetype, including the name at byte 30.
            b"content.xml" if ext == "odt"
                && head.get(30..77) == Some(b"mimetypeapplication/vnd.oasis.opendocument.text") =>
            {
                kind = ZipKind::Document("OpenDocument text");
            }
            _ => {}
        }
    }
    Ok(kind)
}

const DEFAULTS: &str = "/data/home/.open-with";

/// Only extension keys are stored. File contents never become commands.
pub fn extension(path: &str) -> Option<&str> {
    let (base, ext) = path.rsplit('/').next()?.rsplit_once('.')?;
    (!base.is_empty() && (1..=24).contains(&ext.len()) &&
        ext.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(ext)
}

fn preference(path: &str) -> Result<String> {
    let ext = extension(path).ok_or(Error::INVALID)?;
    Ok(format!("{DEFAULTS}/{}", ext.to_ascii_lowercase()))
}

pub fn set_text_default(path: &str, value: Option<Kind>) -> Result<()> {
    let key = preference(path)?;
    let tag = match value {
        Some(Kind::Text) => "editor",
        Some(Kind::Html) => "browser",
        Some(_) => return Err(Error::INVALID),
        None => return match fs::remove_file(&key) {
            Err(Error::NOT_FOUND) => Ok(()),
            result => result,
        },
    };
    fs::create_dir_all(DEFAULTS)?;
    fs::write_atomic(&key, tag.as_bytes())
}

fn text_default(path: &str) -> Option<Kind> {
    let file = fs::File::open(&preference(path).ok()?).ok()?;
    let mut bytes = [0; 8];
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let tag = bytes.get_mut(..len)?;
    file.read_exact(tag).ok()?;
    match &*tag {
        b"editor" => Some(Kind::Text),
        b"browser" => Some(Kind::Html),
        _ => None,
    }
}

pub fn recognize(input: &str) -> Result<Decision> {
    if input.is_empty() {
        return Err(Error::INVALID);
    }
    if let Some(address) = input.strip_prefix("https://").or_else(|| input.strip_prefix("http://")) {
        if address.split(['/', '?', '#']).next().unwrap_or("").is_empty() || input.chars().any(char::is_control) {
            return Err(Error::INVALID);
        }
        return Ok(Decision { path: input.into(), target: input.into(), mode: 0, format: "web URI",
            reason: "HTTP or HTTPS URL", handler: Handler::Web });
    }
    let path = fs::path::resolve("/", &env::absolute(input));
    let meta = fs::metadata(&path)?;
    let mut target = path.clone();
    let unavailable = Handler::Unavailable(Error::UNSUPPORTED);
    let (format, handler, reason) = if meta.is_dir() {
        if path.ends_with(".app") {
            let b = Bundle::load(&path)?;
            let executable = fs::metadata(b.executable())?;
            if path.starts_with("/data/") && executable.mode & 0o111 == 0 {
                (
                    "application bundle",
                    Handler::Unavailable(Error::ACCESS),
                    "bundle entry has no execute bit",
                )
            } else {
                (
                    "application bundle",
                    Handler::Desktop(Kind::Bundle),
                    "bundle manifest",
                )
            }
        } else {
            (
                "directory",
                Handler::Desktop(Kind::Folder),
                "directory entry",
            )
        }
    } else if !meta.is_file() {
        ("special file", unavailable, "no desktop association")
    } else if path.ends_with(desktop::SUFFIX) {
        let (kind, dest) = desktop::read(&path)?;
        if matches!(kind, Kind::Program | Kind::Bundle) {
            if dest.ends_with(desktop::SUFFIX) {
                return Err(Error::INVALID);
            }
            let mut result = recognize(&dest)?;
            result.path = format!("{path} -> {}", result.path);
            return Ok(result);
        }
        target = dest;
        (
            "desktop shortcut",
            Handler::Desktop(kind),
            "stored desktop association",
        )
    } else {
        let file = fs::File::open(&path)?;
        let mut head = [0; 1024];
        let head = &mut head[..meta.size.min(1024) as usize];
        file.read_exact(head)?;
        let ext = path
            .rsplit('/')
            .next()
            .and_then(|n| n.rsplit_once('.'))
            .map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
        let text = !head.iter().any(|b| *b < 32 && !matches!(b, 9..=13))
            && core::str::from_utf8(head)
                .err()
                .is_none_or(|e| e.error_len().is_none() && meta.size > head.len() as u64);
        let mut descriptor = [0; 7];
        if meta.size >= 17 * 2048 && bytes_at(&file, 16 * 2048, &mut descriptor).is_ok()
            && &descriptor[1..] == b"CD001\x01" && descriptor[0] <= 3 {
            ("ISO 9660 disc image", Handler::Archive, "ISO 9660 volume descriptor")
        } else if head.starts_with(b"\x7fELF") {
            if head.len() < 64
                || head[4..7] != [2, 1, 1]
                || !matches!(u16::from_le_bytes([head[16], head[17]]), 2 | 3)
            {
                (
                    "ELF",
                    unavailable,
                    "unsupported ELF class, encoding or object type",
                )
            } else {
                let machine = u16::from_le_bytes([head[18], head[19]]);
                let format = match machine {
                    183 => "AArch64 ELF",
                    62 => "x86-64 ELF",
                    _ => "ELF",
                };
                let native = path.starts_with("/bin/") || path.starts_with("/Applications/");
                let packaged = native
                    || path.starts_with("/linux/bin/")
                    || matches!(
                        path.as_str(),
                        "/examples/linux/hello-x86_64" | "/examples/linux/hello-aarch64"
                    );
                if machine
                    != if cfg!(target_arch = "aarch64") {
                        183
                    } else {
                        62
                    }
                {
                    (format, unavailable, "architecture differs from this guest")
                } else if !executable_entry(&file, head, meta.size)? {
                    (format, unavailable, "no executable entry in a load segment")
                } else if !packaged && meta.mode & 0o111 == 0 {
                    (
                        format,
                        Handler::Unavailable(Error::ACCESS),
                        "execute permission required",
                    )
                } else if path == "/bin/calc" {
                    (format, Handler::Calculator, "installed Calculator")
                } else if let Some((prefix, _)) = path.rsplit_once(".app/")
                    && let Ok(bundle) = Bundle::load(&path[..prefix.len() + 4])
                    && bundle.executable() == path
                {
                    target = path[..prefix.len() + 4].into();
                    (
                        format,
                        Handler::Desktop(Kind::Bundle),
                        "manifest executable",
                    )
                } else if native {
                    (format, Handler::Native, "installed YarixOS executable")
                } else {
                    (format, Handler::Linux, "Linux ABI assumed for external ELF")
                }
            }
        } else if head.starts_with(b"!<arch>\ndebian-binary") {
            ("Debian package", Handler::Installer, "Debian ar header")
        } else if crate::media::AUDIO_EXTENSIONS.contains(&ext.as_str()) {
            ("Audio", Handler::Music, "audio file extension")
        } else if is_mp4(head, meta.size) {
            if fs::metadata("/bin/player").is_ok_and(|m| m.is_file()) {
                ("MP4 media", Handler::Player, "ISO media file-type box")
            } else {
                (
                    "MP4 media",
                    unavailable,
                    "Player is unavailable in this image",
                )
            }
        } else if head.starts_with(b"%PDF-") && viewer_installed() {
            ("PDF document", Handler::Viewer, "PDF signature")
        } else if text && matches!(ext.as_str(), "csv" | "tsv") && viewer_installed() {
            ("Delimited table", Handler::Viewer, "text with a table extension")
        } else if ext == "rtf" && head.starts_with(b"{\\rtf") && writer_installed() {
            ("Rich text", Handler::FocusWriter, "RTF header")
        } else if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
            match zip_kind(&file, meta.size, &ext, head)? {
                ZipKind::Apk => ("Android APK", Handler::Apk, "ZIP contains AndroidManifest.xml"),
                ZipKind::Preview(name) if viewer_installed() => {
                    (name, Handler::Viewer, "ZIP contains presentation or workbook XML")
                }
                ZipKind::Document(name) if writer_installed() => {
                    (name, Handler::FocusWriter, "ZIP contains document XML")
                }
                _ => ("ZIP archive", Handler::Archive, "ZIP central directory"),
            }
        } else if head.starts_with(b"MZ") && head.len() >= 28 {
            let mut signature = [0; 4];
            let pe = head.get(60..64).is_some_and(|at| {
                bytes_at(
                    &file,
                    u32::from_le_bytes(at.try_into().unwrap()) as u64,
                    &mut signature,
                )
                .is_ok()
                    && (signature == *b"PE\0\0" || signature.starts_with(b"NE"))
            });
            if pe {
                (
                    "Windows executable",
                    unavailable,
                    "requires a Windows loader",
                )
            } else {
                (
                    "DOS executable",
                    Handler::Dos,
                    "MZ executable opened in emulator",
                )
            }
        } else if ext == "com" && !head.is_empty() && meta.size <= 0xff00 || ext == "bat" && text {
            (
                "DOS program",
                Handler::Dos,
                "legacy DOS filename association",
            )
        } else if text && let Some(kind) = text_default(&path) {
            ("text", Handler::Desktop(kind), "saved text association")
        } else if text && matches!(ext.as_str(), "htm" | "html") {
            (
                "HTML",
                Handler::Desktop(Kind::Html),
                "HTML document association",
            )
        } else if text {
            (
                "text",
                Handler::Desktop(Kind::Text),
                "readable text content",
            )
        } else {
            ("binary data", unavailable, "no registered handler")
        }
    };
    Ok(Decision {
        path,
        target,
        mode: meta.mode,
        format,
        reason,
        handler,
    })
}
