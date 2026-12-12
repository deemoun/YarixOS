//! Build the unpacked workspace from a private snapshot of the input.
use super::*;
use yarixos_rt::fs;

fn io(e: yarixos_rt::Error) -> String {
    format!("{e:?}")
}

pub fn unpack(source: &str, rules: &str, dir: &str) -> Result<(), String> {
    if dir.is_empty() || fs::exists(dir) {
        return Err(format!("Choose a new workspace directory: {dir}"));
    }
    let stage = format!("{dir}.unpacking-{}", yarixos_rt::start::pid());
    fs::create_dir(&stage).map_err(io)?;
    let result = (|| {
        let original = format!("{stage}/original.apk");
        fs::copy(source, &original).map_err(io)?;
        let input = Input::load(&original, rules, true)?;
        let p = &input.package;
        for name in p.entries.keys().chain(&p.directories) {
            if name.contains('\\') || name.split('/').any(|c| matches!(c, "" | "." | "..")) {
                return Err(format!("Unsafe archive path: {name}"));
            }
        }
        let mut explicit = alloc::collections::BTreeSet::new();
        for name in &p.directories {
            if !explicit.insert(name) || p.entries.contains_key(name) {
                return Err(format!("Conflicting directory: {name}"));
            }
        }
        for name in p.entries.keys().chain(&p.directories) {
            for (end, _) in name.match_indices('/') {
                if p.entries.contains_key(&name[..end]) {
                    return Err(format!("Conflicting path: {name}"));
                }
            }
        }
        for name in &p.directories {
            fs::create_dir_all(&format!("{stage}/files/{name}")).map_err(io)?;
        }
        let decoded = format!("{stage}/decoded");
        fs::create_dir(&decoded).map_err(io)?;
        let mut warnings = p.scan_notes.join("\n");
        for name in p.entries.keys() {
            let dest = format!("{stage}/files/{name}");
            fs::create_dir_all(fs::path::parent(&dest).unwrap()).map_err(io)?;
            let file = File::create_new(&dest).map_err(io)?;
            let size = p.stream_entry(
                name,
                u64::MAX,
                |at, b| read_at(&input.file, at, b),
                |b| file.write_all(b).map_err(io),
            )?;
            if name == "AndroidManifest.xml" || (name.starts_with("res/") && name.ends_with(".xml"))
            {
                let xml = if size <= 8 << 20 {
                    yarix_apk::render_xml(&fs::read(&dest).map_err(io)?)
                } else {
                    Err("XML exceeds 8 MiB limit".into())
                };
                match xml {
                    Ok(xml) => {
                        let path = format!("{decoded}/{name}");
                        fs::create_dir_all(fs::path::parent(&path).unwrap()).map_err(io)?;
                        fs::write(&path, xml).map_err(io)?;
                    }
                    Err(e) => {
                        let _ = writeln!(warnings, "\n{name}: {e}");
                    }
                }
            }
        }
        if !p.smali.classes.is_empty() {
            export_code(p, &format!("{decoded}/smali"))?;
        }
        if !warnings.is_empty() {
            fs::write(&format!("{decoded}/warnings.txt"), warnings).map_err(io)?;
        }
        // Reserve the final name exclusively so even a concurrent creator of an
        // empty directory keeps ownership of their destination.
        fs::create_dir(dir).map_err(io)?;
        if let Err(e) = fs::rename(&stage, dir) {
            let _ = fs::remove_dir(dir);
            return Err(io(e));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}
