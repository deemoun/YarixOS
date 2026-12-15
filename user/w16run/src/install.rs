//! Import declarative packages into a fresh per-application directory.
use super::*;
use alloc::format;
use yarixos_rt::fs;
use yarixos_w16::package::{Plan, ROOT, leaf, unpack};

pub fn read(path: &str, limit: u64) -> Option<Vec<u8>> {
    let f = File::open(path).ok()?;
    let n = f.metadata().ok()?.len();
    if n > limit {
        return None;
    }
    let mut bytes = alloc::vec![0;n as usize];
    f.read_exact(&mut bytes).ok()?;
    Some(bytes)
}
pub fn destination(plan: &Plan) -> String {
    format!("{ROOT}/apps/{}/{}", plan.folder, plan.program)
}
pub fn folder(dir: &str) -> Option<&str> {
    let name = dir.strip_prefix(ROOT)?.strip_prefix("/apps/")?;
    leaf(name).then_some(name)
}
pub fn install(dir: &str, plan: &Plan) -> Result<usize, &'static str> {
    let base = format!("{ROOT}/apps");
    let target = format!("{base}/{}", plan.folder);
    fs::create_dir_all(&base).map_err(|_| "Cannot create app storage")?;
    if fs::exists(&target) {
        return Err("Already installed. Open the installed executable in Environment Debug.");
    }
    let stage = format!("{ROOT}/.install-{}", process::pid());
    fs::create_dir(&stage).map_err(|_| "Cannot create staging directory")?;
    let result = (|| {
        let mut budget = 12 * 1024 * 1024;
        let mut count = 0;
        for name in &plan.archives {
            let bytes = read(&format!("{dir}/{name}"), 8 * 1024 * 1024)
                .ok_or("Missing or oversized setup archive")?;
            count += unpack(&bytes, &mut budget, |name, contents| {
                let path = format!("{stage}/{name}");
                let parent = path.rsplit_once('/').unwrap().0;
                fs::create_dir_all(parent).is_ok()
                    && File::create_new(&path)
                        .and_then(|f| f.write_all(contents))
                        .is_ok()
            })
            .ok_or("Invalid archive, duplicate file or disk full")?;
        }
        let image = read(&format!("{stage}/{}", plan.program), 4194304)
            .ok_or("Missing application executable")?;
        yarixos_w16::imports(&image, |_, _, _, _| {})
            .map_err(|_| "Expected a 16-bit NE application")?;
        if let Some((ini, section, key)) = &plan.ini {
            let path = format!("{stage}/{ini}");
            if !fs::exists(&path) {
                let mut contents = format!("[{section}]\r\n{key}=C:\\{}\r\n", plan.folder);
                // Use the default layout on first run. The legacy options
                // wizard needs additional owner-drawn control support.
                if plan.program == "TCMD16.EXE" && ini == "WINCMD.INI" {
                    contents.push_str(&format!(
                        "FirstTime=0\r\n[left]\r\npath=C:\\{}\\\r\n[right]\r\npath=C:\\\r\n",
                        plan.folder
                    ));
                }
                fs::write(&path, contents).map_err(|_| "Cannot write application settings")?;
            }
        }
        fs::write(&format!("{stage}/.launch"), &plan.program)
            .map_err(|_| "Cannot write launcher")?;
        fs::rename(&stage, &target).map_err(|_| "Cannot publish application")?;
        Ok(count)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

// Snapshot only regular package files, never a path supplied by a DOS call.
pub fn snapshot(dir: &str) -> Vec<(String, Vec<u8>)> {
    let mut result = Vec::new();
    if folder(dir).is_none() {
        return result;
    }
    let mut budget = 12 * 1024 * 1024;
    let mut remaining = 512;
    let mut pending = alloc::vec![String::new()];
    while let Some(prefix) = pending.pop() {
        let Ok(entries) = fs::read_dir(&format!("{dir}/{prefix}")) else {
            continue;
        };
        for entry in entries.flatten() {
            if remaining == 0 {
                return result;
            }
            remaining -= 1;
            if !leaf(&entry.name) {
                continue;
            }
            let rel = format!("{prefix}{}", entry.name);
            if rel.len() > 120 {
                continue;
            }
            if entry.is_dir() {
                pending.push(format!("{rel}/"))
            } else if entry.is_file()
                && !(prefix.is_empty() && rel.ends_with(".INI"))
                && let Some(bytes) = read(&format!("{dir}/{rel}"), budget.min(4194304))
            {
                budget -= bytes.len() as u64;
                result.push((rel, bytes));
            }
        }
    }
    result
}
