#![no_std]
#![no_main]
extern crate alloc;

use alloc::{collections::BTreeSet, format, string::String, vec, vec::Vec};
use yarixos_flate::{Deflater, Level, crc32::Crc32};
use yarixos_rt::{
    Error, Result, env,
    fs::{self, File},
    process,
};

yarixos_rt::entry!(main);

struct Writer {
    file: File,
    pos: u32,
    central: Vec<u8>,
    count: u16,
}

impl Writer {
    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.pos = self
            .pos
            .checked_add(bytes.len().try_into().map_err(|_| Error::LIMIT)?)
            .ok_or(Error::LIMIT)?;
        self.file.write_all(bytes)
    }

    fn member(&mut self, name: &str, src: Option<File>) -> Result<()> {
        let start = self.pos;
        let len = u16::try_from(name.len()).map_err(|_| Error::LIMIT)?;
        self.count = self
            .count
            .checked_add(1)
            .filter(|&n| n < u16::MAX)
            .ok_or(Error::LIMIT)?;
        let method: u16 = if src.is_some() { 8 } else { 0 };
        let mut fields = Vec::new();
        for v in [20u16, 0x800, method, 0, 33] {
            fields.extend(v.to_le_bytes());
        }
        fields.extend([0; 12]);
        fields.extend(len.to_le_bytes());
        self.write(b"PK\x03\x04")?;
        self.write(&fields)?;
        self.write(&[0; 2])?;
        self.write(name.as_bytes())?;
        let data = self.pos;
        let mut size = 0u32;
        let mut crc = Crc32::new();
        if let Some(f) = src {
            let mut enc = Deflater::new(Level::DEFAULT);
            let mut input = vec![0; 32768];
            let mut out = vec![0; 32768];
            loop {
                let n = f.read(&mut input)?;
                size = size.checked_add(n as u32).ok_or(Error::LIMIT)?;
                crc.update(&input[..n]);
                let mut at = 0;
                loop {
                    let p = enc
                        .deflate(&input[at..n], &mut out, n == 0)
                        .map_err(|_| Error::INVALID)?;
                    self.write(&out[..p.produced])?;
                    at += p.consumed;
                    if p.done || (n != 0 && at == n && p.produced < out.len()) {
                        break;
                    }
                    if p.consumed == 0 && p.produced == 0 {
                        return Err(Error::INVALID);
                    }
                }
                if n == 0 {
                    break;
                }
            }
        }
        for (i, v) in [crc.value(), self.pos - data, size].into_iter().enumerate() {
            fields[10 + i * 4..14 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        self.file
            .write_all_at(&fields[10..22], u64::from(start) + 14)?;
        let c = &mut self.central;
        if c.len() + 46 + name.len() > 16 << 20 {
            return Err(Error::LIMIT);
        }
        c.extend(b"PK\x01\x02");
        c.extend(20u16.to_le_bytes());
        c.extend(fields);
        c.extend([0; 12]);
        c.extend(start.to_le_bytes());
        c.extend(name.as_bytes());
        Ok(())
    }

    fn tree(&mut self, path: &str, name: &str, depth: usize) -> Result<()> {
        if depth > 64 {
            return Err(Error::LIMIT);
        }
        let meta = fs::metadata(path)?;
        if meta.is_file() {
            return self.member(name, Some(File::open(path)?));
        }
        if !meta.is_dir() {
            return Err(Error::UNSUPPORTED);
        }
        self.member(&format!("{name}/"), None)?;
        for item in fs::read_dir(path)? {
            let entry = item?;
            self.tree(
                &fs::path::join(path, &entry.name),
                &format!("{name}/{}", entry.name),
                depth + 1,
            )?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        let at = self.pos;
        let cd = core::mem::take(&mut self.central);
        self.write(&cd)?;
        self.write(b"PK\x05\x06\0\0\0\0")?;
        self.write(&self.count.to_le_bytes())?;
        self.write(&self.count.to_le_bytes())?;
        self.write(&(cd.len() as u32).to_le_bytes())?;
        self.write(&at.to_le_bytes())?;
        self.write(&[0; 2])
    }
}

fn create(output: &str, inputs: &[&str]) -> Result<()> {
    let absolute = |s: &str| fs::path::resolve("/", &env::absolute(s));
    let out = absolute(output);
    let mut roots = BTreeSet::new();
    let mut sources = Vec::new();
    for input in inputs {
        let src = absolute(input);
        let name = fs::path::file_name(&src);
        if name.is_empty()
            || src == "/"
            || out == src
            || out.starts_with(&format!("{src}/"))
            || !roots.insert(String::from(name))
        {
            return Err(Error::INVALID);
        }
        sources.push(src);
    }
    let mut writer = Writer {
        file: File::create_new(&out)?,
        central: Vec::new(),
        count: 0,
        pos: 0,
    };
    let result = sources
        .iter()
        .try_for_each(|src| writer.tree(src, fs::path::file_name(src), 0))
        .and_then(|()| writer.finish());
    drop(writer);
    if result.is_err() {
        let _ = fs::remove_file(&out);
    }
    result
}

fn main() -> i32 {
    let args: Vec<_> = process::args().skip(1).collect();
    let args = args.strip_prefix(&["-r"]).unwrap_or(&args);
    let (mut ui, _) = gzip::tool::Ui::take("zip");
    if args.len() < 2 {
        ui.msg(format_args!("usage: zip [-r] NEW.zip FILE_OR_FOLDER..."));
        return 2;
    }
    match create(args[0], &args[1..]) {
        Ok(()) => {
            ui.printf(format_args!("Created {}\n", args[0]));
            ui.flush();
            0
        }
        Err(e) => {
            ui.msg(format_args!("{}: {e}", args[0]));
            1
        }
    }
}
