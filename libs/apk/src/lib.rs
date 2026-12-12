//! Read-only inspection of standalone Android packages. Input is positional so both
//! the guest filesystem and host fixtures use the same analysis.
#![no_std]
extern crate alloc;

use alloc::{
    boxed::Box,
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::fmt::Write;
use yarixos_archive::zip;
use yarixos_crypto::hash::{Hash, Sha256};
use yarixos_flate::{crc32::Crc32, inflate::Inflater};
mod manifest;
mod opcodes;
pub mod pack;
mod smali;
pub use manifest::render_xml;
pub use smali::{Smali, CallSite, find_call_site};
mod report;
mod rules;
pub use report::{Report, diff_report, inspect_report, scan_report};
pub use rules::{DEFAULT_RULES, Rules};

pub type Result<T> = core::result::Result<T, String>;
pub type Fields = BTreeMap<String, String>;
pub struct Package {
    pub smali: Smali,
    pub findings: Vec<yarixos_json::Value>,
    pub scan_notes: Vec<String>,
    pub sha256: String,
    pub manifest: Fields,
    pub entries: Fields,
    pub directories: Vec<String>,
    locations: BTreeMap<String, EntryLocation>,
}

struct EntryLocation {
    crc: u32,
    start: u64,
    compressed: u64,
    size: u64,
    method: u16,
}

impl Package {
    /// Read a bounded prefix of one previously validated entry from the same APK.
    pub fn entry_prefix(
        &self,
        name: &str,
        limit: usize,
        mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    ) -> Result<(Vec<u8>, u64)> {
        let mut bytes = Vec::new();
        let size = self.stream_entry(name, limit as u64, &mut read, |chunk| {
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok((bytes, size))
    }

    /// Stream up to limit expanded bytes from an indexed file and return its full size.
    pub fn stream_entry(
        &self,
        name: &str,
        limit: u64,
        mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
        mut write: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<u64> {
        let e = self.locations.get(name).ok_or("Unknown archive entry")?;
        let mut left = e.size.min(limit);
        let mut at = e.start;
        let mut input = vec![0; 32768];
        if e.method == zip::METHOD_STORED {
            while left > 0 {
                let n = left.min(input.len() as u64) as usize;
                read(at, &mut input[..n])?;
                write(&input[..n])?;
                at += n as u64;
                left -= n as u64;
            }
        } else if left > 0 {
            let mut inf = Box::new(Inflater::new());
            let mut output = vec![0; 32768];
            let end = at + e.compressed;
            let (mut pos, mut n) = (0, 0);
            while left > 0 {
                if pos == n && at < end {
                    n = (end - at).min(input.len() as u64) as usize;
                    read(at, &mut input[..n])?;
                    at += n as u64;
                    pos = 0;
                }
                let cap = left.min(output.len() as u64) as usize;
                let step = inf
                    .inflate(&input[pos..n], &mut output[..cap])
                    .map_err(|e| e.to_string())?;
                write(&output[..step.produced])?;
                left -= step.produced as u64;
                pos += step.consumed;
                if left > 0 && (step.done || (step.consumed == 0 && step.produced == 0)) {
                    return Err("Incomplete archive entry".into());
                }
            }
        }
        Ok(e.size)
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

/// The caller must fill the entire slice or return an error.
pub fn inspect(len: u64, read: impl FnMut(u64, &mut [u8]) -> Result<()>) -> Result<Package> {
    inspect_with_rules(len, read, &Rules::parse(DEFAULT_RULES)?)
}
pub fn inspect_with_rules(
    len: u64,
    read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    rules: &Rules,
) -> Result<Package> {
    index_package(len, read, Some(rules), false)
}
/// Build the extraction index even when the manifest analyzer cannot interpret a value.
pub fn index_for_unpack(
    len: u64,
    read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    rules: &Rules,
) -> Result<Package> {
    index_package(len, read, Some(rules), true)
}
/// Verify and index the baseline for repacking without building a Smali listing.
pub fn index_for_pack(len: u64, read: impl FnMut(u64, &mut [u8]) -> Result<()>) -> Result<Package> {
    index_package(len, read, None, true)
}
fn index_package(
    len: u64,
    mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    rules: Option<&Rules>,
    unpack: bool,
) -> Result<Package> {
    let mut smali = Smali::default();
    let mut findings = Vec::new();
    let mut scan_notes = Vec::new();
    let mut tail = vec![0; len.min(zip::TAIL as u64) as usize];
    read(len - tail.len() as u64, &mut tail)?;
    let mut dir = zip::find_directory(&tail, len).map_err(|e| e.to_string())?;
    if let Some(at) = dir.zip64_record {
        let mut rec = [0; zip::ZIP64_RECORD];
        read(at, &mut rec)?;
        dir = zip::parse_zip64_record(&rec, at).map_err(|e| e.to_string())?;
    }
    if dir.entries > 65536 {
        return Err("Too many APK entries".into());
    }
    let mut cd = vec![0; dir.size as usize];
    read(dir.offset, &mut cd)?;
    let mut directories = Vec::new();
    let mut locations = BTreeMap::new();
    let mut entries = Fields::new();
    let mut manifest = None;
    let mut inf = Box::new(Inflater::new());
    let mut input = vec![0; 32768];
    let mut output = vec![0; 32768];
    let mut ranges = Vec::new();
    let mut total = 0u64;
    let mut records = zip::Entries::new(&cd, dir.entries);
    for entry in records.by_ref() {
        let e = entry.map_err(|e| e.to_string())?;
        let name = e.name_text().ok_or("Invalid ZIP name")?;
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("Invalid APK entry name".into());
        }
        if e.encrypted() || e.is_special() {
            return Err(format!("Unsupported APK entry {name}"));
        }
        if e.offset > dir.offset.saturating_sub(zip::LOCAL_HEADER as u64) {
            return Err("Invalid local offset".into());
        }
        let mut hdr = [0; zip::LOCAL_HEADER];
        read(e.offset, &mut hdr)?;
        let start = zip::local_data_start(&hdr, e.offset).map_err(|e| e.to_string())?;
        let end = start
            .checked_add(e.compressed)
            .filter(|v| *v <= dir.offset)
            .ok_or("Invalid entry range")?;
        let local_len = u16::from_le_bytes([hdr[26], hdr[27]]) as usize;
        if local_len != e.name.len()
            || u16::from_le_bytes([hdr[8], hdr[9]]) != e.method
            || u16::from_le_bytes([hdr[6], hdr[7]]) != e.flags
        {
            return Err(format!("Inconsistent ZIP header for {name}"));
        }
        let mut local_name = vec![0; local_len];
        read(e.offset + zip::LOCAL_HEADER as u64, &mut local_name)?;
        if local_name != e.name {
            return Err(format!("Mismatched ZIP name for {name}"));
        }
        ranges.push((e.offset, end, e, name));
    }
    if records.remaining_bytes() != 0 {
        return Err("Unaccounted central directory data".into());
    }
    ranges.sort_unstable_by_key(|r| r.0);
    if ranges.windows(2).any(|p| p[0].1 > p[1].0) {
        return Err("Overlapping ZIP entries".into());
    }
    for (_, end, e, name) in ranges {
        total = total
            .checked_add(e.size)
            .filter(|v| *v <= 8 << 30)
            .ok_or("APK exceeds 8 GiB expanded limit")?;
        let is_manifest = name == "AndroidManifest.xml";
        if is_manifest && !unpack && e.size > 8 << 20 {
            return Err("Manifest exceeds 8 MiB limit".into());
        }
        let dex = !name.contains('/') && name.ends_with(".dex");
        let scan_dex = rules.is_some() && dex && e.size <= 32 << 20;
        if rules.is_some() && dex && !scan_dex {
            scan_notes.push(format!("{name}: exceeds 32 MiB DEX scan limit"));
        }
        let mut payload = Vec::new();
        let mut hash = Sha256::new();
        let mut crc = Crc32::new();
        let mut size = 0u64;
        let mut consume = |bytes: &[u8]| -> Result<()> {
            size += bytes.len() as u64;
            if size > e.size {
                return Err(format!("Incorrect expanded size for {name}"));
            }
            hash.update(bytes);
            crc.update(bytes);
            if (is_manifest && !unpack) || scan_dex {
                payload.extend_from_slice(bytes)
            }
            Ok(())
        };
        let mut at = end - e.compressed;
        match e.method {
            zip::METHOD_STORED => {
                while at < end {
                    let n = (end - at).min(input.len() as u64) as usize;
                    read(at, &mut input[..n])?;
                    consume(&input[..n])?;
                    at += n as u64;
                }
            }
            zip::METHOD_DEFLATED => {
                inf.reset();
                let (mut pos, mut n) = (0, 0);
                loop {
                    if pos == n && at < end {
                        n = (end - at).min(input.len() as u64) as usize;
                        read(at, &mut input[..n])?;
                        at += n as u64;
                        pos = 0;
                    }
                    let p = inf
                        .inflate(&input[pos..n], &mut output)
                        .map_err(|e| format!("{name}: {e}"))?;
                    pos += p.consumed;
                    consume(&output[..p.produced])?;
                    if p.done {
                        if at != end || pos != n || !inf.surplus().is_empty() {
                            return Err(format!("Trailing compressed data for {name}"));
                        }
                        break;
                    }
                    if p.consumed == 0 && p.produced == 0 {
                        return Err(format!("Incomplete deflate stream for {name}"));
                    }
                }
            }
            _ => return Err(format!("Unsupported compression for {name}")),
        }
        if size != e.size || crc.value() != e.crc {
            return Err(format!("Size or CRC mismatch for {name}"));
        }
        if e.is_dir() {
            if size != 0 {
                return Err("Nonempty directory entry".into());
            }
            directories.push(name.strip_suffix('/').unwrap_or(&name).to_string());
            continue;
        }
        if is_manifest {
            manifest = Some(if unpack {
                Fields::new()
            } else {
                manifest::decode(&payload)?
            });
        }
        if scan_dex && let Some(rules) = rules {
            let before = findings.len();
            match rules.dex(&name, &payload, &mut findings) {
                Err(note) => scan_notes.push(note),
                Ok(()) => {
                    let references = findings.split_off(before);
                    if !smali.is_truncated()
                        && let Err(e) = smali::render(
                            &name,
                            &payload,
                            rules,
                            &mut smali,
                            &mut findings,
                            &mut scan_notes,
                        )
                    {
                        scan_notes.push(format!("{name}: {e}"));
                    }
                    for r in references {
                        if !findings[before..]
                            .iter()
                            .any(|f| f.get("id") == r.get("id"))
                        {
                            findings.push(r);
                        }
                    }
                }
            }
        }
        locations.insert(
            name.clone(),
            EntryLocation {
                crc: e.crc,
                start: end - e.compressed,
                compressed: e.compressed,
                size: e.size,
                method: e.method,
            },
        );
        if entries.insert(name, hex(&hash.finalize())).is_some() {
            return Err("Duplicate entry name".into());
        }
    }
    let manifest = manifest.ok_or("AndroidManifest.xml is missing")?;
    let mut whole = Sha256::new();
    let mut at = 0;
    while at < len {
        let n = (len - at).min(input.len() as u64) as usize;
        read(at, &mut input[..n])?;
        whole.update(&input[..n]);
        at += n as u64;
    }
    if !unpack && let Some(rules) = rules {
        rules.manifest(&manifest, &mut findings);
    }
    Ok(Package {
        smali,
        findings,
        scan_notes,
        sha256: hex(&whole.finalize()),
        manifest,
        locations,
        directories,
        entries,
    })
}
