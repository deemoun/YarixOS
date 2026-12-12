#![no_std]
#![no_main]
extern crate alloc;

use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use core::fmt::Write;
use yarixos_app::{Context, WindowOptions};
use yarixos_archive::zip;
use yarix_fs::{SectorReader, iso9660::Entry};
use yarixos_rt::{
    Error, Result,
    fs::{self, File},
    process::{self, Command},
};
use yarixos_ui::App;
use yarixos_ui::{Icon, Ui, WidgetId};
yarixos_rt::entry!(main);

fn read_at(f: &File, mut off: u64, mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        let n = f.read_at(buf, off)?;
        if n == 0 {
            return Err(Error::INVALID);
        }
        buf = &mut buf[n..];
        off += n as u64;
    }
    Ok(())
}
struct Image(File, u64);
impl SectorReader for Image {
    fn sector_size(&self) -> usize {
        2048
    }
    fn sector_count(&self) -> u64 {
        self.1 / 2048
    }
    fn read_sector(&self, lba: u64, buf: &mut [u8]) -> yarix_fs::Result<()> {
        if lba >= self.sector_count() || buf.len() != 2048 {
            return Err(yarix_fs::Error::Io);
        }
        read_at(&self.0, lba * 2048, buf).map_err(|_| yarix_fs::Error::Io)
    }
}

enum Archive {
    Iso(Entry),
    Zip(zip::Directory, Vec<u8>),
}
impl Archive {
    fn open(path: &str) -> Result<Self> {
        let f = File::open(path)?;
        let size = f.metadata()?.size;
        let mut sig = [0; 4];
        read_at(&f, 0, &mut sig)?;
        if sig != *b"PK\x03\x04" && sig != *b"PK\x05\x06" {
            return Entry::probe(Arc::new(Image(f, size)))
                .map(Self::Iso)
                .ok_or(Error::UNSUPPORTED);
        }
        let mut tail = vec![0; size.min(zip::TAIL as u64) as usize];
        read_at(&f, size - tail.len() as u64, &mut tail)?;
        let mut dir = zip::find_directory(&tail, size).map_err(|_| Error::INVALID)?;
        if let Some(at) = dir.zip64_record {
            let mut rec = [0; zip::ZIP64_RECORD];
            read_at(&f, at, &mut rec)?;
            dir = zip::parse_zip64_record(&rec, at).map_err(|_| Error::INVALID)?;
        }
        let mut cd = vec![0; dir.size as usize];
        read_at(&f, dir.offset, &mut cd)?;
        Ok(Self::Zip(dir, cd))
    }

    fn list(self) -> Result<String> {
        let mut text = String::new();
        let mut truncated = false;
        let mut add = |name: &str, dir: bool, size: u64| {
            if text.len() > 128 * 1024 {
                truncated = true;
                return;
            }
            if dir {
                let _ = writeln!(text, "{}/", name.trim_end_matches('/'));
            } else {
                let _ = writeln!(text, "{name}    {size} bytes");
            }
        };
        match self {
            Self::Zip(dir, cd) => {
                for item in zip::Entries::new(&cd, dir.entries) {
                    let e = item.map_err(|_| Error::INVALID)?;
                    add(
                        &yarixos_archive::path::printable(e.name, 4096),
                        e.is_dir(),
                        e.size,
                    );
                }
            }
            Self::Iso(root) => iso_walk(root, |name, e| {
                add(name, e.is_dir(), e.size());
                Ok(())
            })?,
        }
        if truncated {
            text.push_str("… listing truncated\n");
        }
        if text.is_empty() {
            text.push_str("Empty archive");
        }
        Ok(text)
    }
}

fn iso_walk(root: Entry, mut visit: impl FnMut(&str, &Entry) -> Result<()>) -> Result<()> {
    let mut todo = vec![(String::new(), root, 0)];
    let mut count = 0usize;
    while let Some((prefix, dir, depth)) = todo.pop() {
        if depth > 64 {
            return Err(Error::LIMIT);
        }
        let mut result = Ok(());
        dir.children(|name, entry| {
            result = (|| {
                count += 1;
                if count > 65535 || prefix.len() + name.len() > 4095 {
                    return Err(Error::LIMIT);
                }
                if matches!(name, "." | "..") || name.contains(['/', '\\']) {
                    return Err(Error::INVALID);
                }
                let path = if prefix.is_empty() {
                    String::from(name)
                } else {
                    format!("{prefix}/{name}")
                };
                visit(&path, &entry)?;
                if entry.is_dir() {
                    todo.push((path, entry, depth + 1));
                }
                Ok(())
            })();
            result.is_ok()
        })
        .map_err(|_| Error::INVALID)?;
        result?;
    }
    Ok(())
}

fn extract(path: &str, dest: &str) -> Result<()> {
    let archive = Archive::open(path)?;
    fs::create_dir(dest)?;
    extract_reserved(archive, path, dest)
}

fn extract_reserved(archive: Archive, path: &str, dest: &str) -> Result<()> {
    let result = match archive {
        Archive::Zip(..) => Command::new("/bin/unzip")
            .args(["-q", "-d", dest, "--", path])
            .spawn()
            .and_then(|p| p.wait())
            .and_then(|code| {
                if code == 0 {
                    Ok(())
                } else {
                    Err(Error::INVALID)
                }
            }),
        Archive::Iso(root) => {
            let mut buf = vec![0; 32768];
            iso_walk(root, |name, entry| {
                let target = fs::path::join(dest, name);
                if entry.is_dir() {
                    return fs::create_dir(&target);
                }
                let out = File::create_new(&target)?;
                let mut off = 0;
                while off < entry.size() {
                    let n = entry.read_at(off, &mut buf).map_err(|_| Error::IO)?;
                    if n == 0 {
                        return Err(Error::IO);
                    }
                    out.write_all(&buf[..n])?;
                    off += n as u64;
                }
                Ok(())
            })
        }
    };
    if result.is_err() {
        let _ = fs::remove_dir_all(dest);
    }
    result
}

#[derive(Clone)]
enum Msg {
    Listed(Result<String>),
    Extract,
    Extracted(Result<String>),
}
struct Viewer {
    cx: Context<Msg>,
    path: String,
    list: WidgetId,
    button: WidgetId,
    status: WidgetId,
}
impl App for Viewer {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Listed(Ok(text)) => {
                ui.set_text(self.list, &text);
                ui.set_enabled(self.button, true);
                ui.set_text(self.status, "");
            }
            Msg::Listed(Err(e)) => ui.set_text(self.status, &format!("Cannot read archive: {e}")),
            Msg::Extract => {
                let path = self.path.clone();
                ui.set_enabled(self.button, false);
                ui.set_text(self.status, "Extracting…");
                if let Err(e) = self.cx.background(
                    move || {
                        let parent = fs::path::parent(&path).unwrap_or("/");
                        let archive = Archive::open(&path)?;
                        let name = fs::path::file_name(&path);
                        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
                        for folder in [parent, "/data/home"] {
                            for i in 1..1000 {
                                let leaf = if i == 1 {
                                    format!("{stem} extracted")
                                } else {
                                    format!("{stem} extracted {i}")
                                };
                                let dest = fs::path::join(folder, &leaf);
                                match fs::create_dir(&dest) {
                                    Err(Error::ALREADY_EXISTS) => continue,
                                    Err(_)
                                        if folder != "/data/home" =>
                                    {
                                        break;
                                    }
                                    result => result?,
                                }
                                extract_reserved(archive, &path, &dest)?;
                                return Ok(dest);
                            }
                        }
                        Err(Error::ALREADY_EXISTS)
                    },
                    |r| Msg::Extracted(r.and_then(|r| r)),
                ) {
                    self.update(ui, Msg::Extracted(Err(e)));
                }
            }
            Msg::Extracted(r) => {
                ui.set_enabled(self.button, true);
                let msg = match r {
                    Ok(dest) => {
                        let _ = Command::new("/bin/files").arg(&dest).spawn();
                        format!("Extracted to {dest}")
                    }
                    Err(e) => format!("Extraction failed: {e}"),
                };
                ui.set_text(self.status, &msg);
            }
        }
    }
}
fn main() -> i32 {
    let args: Vec<_> = process::args().skip(1).collect();
    let result = match args.as_slice() {
        ["--list", path] => Archive::open(path).and_then(Archive::list).map(|s| {
            let (mut ui, _) = gzip::tool::Ui::take("archive");
            ui.print(&s);
            ui.print("\n");
            ui.flush();
        }),
        ["--extract", path, dest] => extract(path, dest),
        [path] => {
            let path = yarixos_rt::env::absolute(path).into_owned();
            return yarixos_app::run(
                WindowOptions::new("Archive Viewer", 680, 470)
                    .app("Archive Viewer", Icon::Folder)
                    .open_functions(),
                move |ui, cx| {
                    let mut app = Viewer {
                        cx: cx.clone(),
                        path: path.clone(),
                        list: WidgetId::NONE,
                        status: WidgetId::NONE,
                        button: WidgetId::NONE,
                    };
                    ui.build(|b| {
                        b.column().padding(12).spacing(8).fill().children(|b| {
                            b.heading(fs::path::file_name(&path));
                            b.text_area("").read_only(true).fill().bind(&mut app.list);
                            b.row().spacing(10).children(|b| {
                                b.button("Extract and open folder")
                                    .script_id("extract")
                                    .on_click(Msg::Extract)
                                    .bind(&mut app.button);
                                b.label("Reading archive…").wrap().bind(&mut app.status);
                            });
                        });
                    });
                    ui.set_enabled(app.button, false);
                    if let Err(e) = cx.background(
                        move || Archive::open(&path).and_then(Archive::list),
                        |r| Msg::Listed(r.and_then(|r| r)),
                    ) {
                        app.update(ui, Msg::Listed(Err(e)));
                    }
                    app
                },
            );
        }
        _ => {
            gzip::tool::Ui::take("archive").0.msg(format_args!(
                "usage: archive FILE | archive --list FILE | archive --extract FILE NEW_FOLDER"
            ));
            return 2;
        }
    };
    if let Err(e) = result {
        gzip::tool::Ui::take("archive").0.msg(format_args!("{e}"));
        1
    } else {
        0
    }
}
