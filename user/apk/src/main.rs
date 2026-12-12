#![no_std]
#![no_main]
extern crate alloc;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Write;
use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog};
use yarixos_app::{Context, WindowOptions};
use yarixos_rt::{cli::Io, fs::File, process};
use yarixos_ui::{App, Icon, Ui, WidgetId};
use yarix_apk::{Package, Report};

yarixos_rt::entry!(main);
const RULE_FILE: &str = "/etc/apk-rules.json";
const USAGE: &str = "usage: apk pack WORKSPACE --out NEW.apk [--unsigned | --ks FILE --ks-key-alias ALIAS < PASSWORDS] | apk unpack APK --out NEW_DIR | apk smali [--class DESCRIPTOR | --finding N | --out NEW_DIR] APK | apk gui | apk scan|inspect [--rules FILE] [--json] APK | apk diff [--json] OLD.apk NEW.apk";
struct Input {
    file: File,
    path: String,
    package: Package,
}
fn read_at(file: &File, mut at: u64, mut buf: &mut [u8]) -> Result<(), String> {
    while !buf.is_empty() {
        let n = file.read_at(buf, at).map_err(|e| format!("{e:?}"))?;
        if n == 0 {
            return Err("Unexpected end of file".into());
        }
        at += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}
impl Input {
    fn open(path: &str, rule_file: &str) -> Result<Self, String> {
        Self::load(path, rule_file, false)
    }
    fn load(path: &str, rule_file: &str, unpack: bool) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("{path}: {e:?}"))?;
        let len = file.metadata().map_err(|e| format!("{path}: {e:?}"))?.size;
        let config = File::open(rule_file).map_err(|e| format!("{rule_file}: {e:?}"))?;
        let rule_len = config
            .metadata()
            .map_err(|e| format!("{rule_file}: {e:?}"))?
            .size;
        if rule_len > 256 * 1024 {
            return Err("Rule file exceeds 256 KiB".into());
        }
        let mut bytes = alloc::vec![0;rule_len as usize];
        config
            .read_exact(&mut bytes)
            .map_err(|e| format!("{rule_file}: {e:?}"))?;
        let rules = yarix_apk::Rules::parse(
            core::str::from_utf8(&bytes).map_err(|_| "Rules must be UTF-8")?,
        )
        .map_err(|e| format!("{rule_file}: {e}"))?;
        let reader = |at, buf: &mut [u8]| read_at(&file, at, buf);
        let package = if unpack {
            yarix_apk::index_for_unpack(len, reader, &rules)
        } else {
            yarix_apk::inspect_with_rules(len, reader, &rules)
        }
        .map_err(|e| format!("{path}: {e}"))?;
        Ok(Self {
            file,
            path: path.into(),
            package,
        })
    }
}
fn report(inputs: &[Input]) -> Report {
    match inputs {
        [a, b] => yarix_apk::diff_report(&a.path, &a.package, &b.path, &b.package),
        [a] => yarix_apk::inspect_report(&a.path, &a.package),
        _ => unreachable!(),
    }
}
mod pack;
mod viewer;
mod workspace;
use viewer::viewer;
fn export_code(p: &Package, dir: &str) -> Result<(), String> {
    use yarixos_rt::fs;
    if p.smali.classes.is_empty() {
        return Err("No classes to export".into());
    }
    fs::create_dir(dir).map_err(|e| format!("Create new export directory {dir}: {e:?}"))?;
    for (key, range) in &p.smali.classes {
        let (dex, class) = key.split_once(' ').ok_or("Invalid class key")?;
        let name = class
            .strip_prefix('L')
            .and_then(|s| s.strip_suffix(';'))
            .ok_or("Invalid class descriptor")?;
        if name
            .split('/')
            .chain(core::iter::once(dex))
            .any(|s| s.is_empty() || s == "." || s == ".." || s.contains('\\'))
        {
            return Err(format!("Unsafe class path {key}"));
        }
        let path = format!("{dir}/{dex}/{name}.smali");
        fs::create_dir_all(fs::path::parent(&path).unwrap())
            .map_err(|e| format!("{path}: {e:?}"))?;
        let file = File::create_new(&path).map_err(|e| format!("{path}: {e:?}"))?;
        let mut content = p.smali.lines[range.clone()].join("\n");
        content.push('\n');
        file.write_all(content.as_bytes())
            .map_err(|e| format!("{path}: {e:?}"))?;
    }
    Ok(())
}
fn print_smali(io: &mut Io, p: &Package, option: Option<(&str, &str)>) -> Result<(), String> {
    for s in &p.scan_notes {
        let _ = writeln!(io.err(), "apk: {s}");
    }
    let range = match option {
        Some(("--out", dir)) => return export_code(p, dir),
        Some(("--class", class)) => p
            .smali
            .classes
            .iter()
            .find(|(k, _)| k.split_once(' ').is_some_and(|(_, c)| c == class))
            .map(|(_, r)| r.clone())
            .ok_or("Class not found")?,
        Some(("--finding", n)) => {
            let idx = n
                .parse::<usize>()
                .ok()
                .and_then(|v| v.checked_sub(1))
                .ok_or("Expected a one-based finding number")?;
            let line = p
                .findings
                .get(idx)
                .ok_or("Finding not found")?
                .get("listingLine")
                .and_then(|v| v.as_u64())
                .ok_or("This finding has no instruction location")? as usize
                - 1;
            let lines = &p.smali.lines;
            let begin = lines[..line]
                .iter()
                .rposition(|s| s.starts_with(".method "))
                .ok_or("Missing method")?;
            let end = lines[line..]
                .iter()
                .position(|s| s == ".end method")
                .ok_or("Incomplete method")?
                + line;
            for (i, s) in lines[begin..=end].iter().enumerate() {
                if begin + i == line {
                    writeln!(io.out, "    # finding {n}").map_err(|_| "Output failed")?;
                }
                writeln!(io.out, "{s}").map_err(|_| "Output failed")?;
            }
            return Ok(());
        }
        _ => 0..p.smali.lines.len(),
    };
    for line in &p.smali.lines[range] {
        writeln!(io.out, "{line}").map_err(|_| "Output failed")?;
    }
    Ok(())
}
fn main() -> i32 {
    let mut args = process::args().skip(1);
    let mode = args.next().unwrap_or("");
    let mut rule_file = RULE_FILE;
    let mut json = false;
    let mut gui = false;
    let mut unsigned = false;
    let mut keystore = None;
    let mut key_alias = None;
    let mut option = None;
    let mut literal = false;
    let mut paths = Vec::new();
    let mut io = Io::take();
    while let Some(arg) = args.next() {
        match arg {
            "--" if !literal => literal = true,
            "--class" | "--finding" | "--out"
                if (mode == "smali" || (matches!(mode, "unpack" | "pack") && arg == "--out"))
                    && !literal
                    && option.is_none() =>
            {
                let Some(value) = args.next() else {
                    let _ = writeln!(io.err(), "{USAGE}");
                    return 2;
                };
                option = Some((arg, value));
            }
            "--ks" | "--ks-key-alias" if !literal && mode == "pack" => {
                let Some(value) = args.next() else {
                    let _ = writeln!(io.err(), "{USAGE}");
                    return 2;
                };
                let opt = if arg == "--ks" {
                    &mut keystore
                } else {
                    &mut key_alias
                };
                if opt.replace(value).is_some() {
                    let _ = writeln!(io.err(), "{USAGE}");
                    return 2;
                }
            }
            "--unsigned" if !literal && mode == "pack" => unsigned = true,
            "--rules" if !literal => {
                let Some(path) = args.next() else {
                    let _ = writeln!(io.err(), "{USAGE}");
                    return 2;
                };
                rule_file = path;
            }
            "--json" if !literal => json = true,
            "--gui" if !literal => gui = true,
            s if !literal && s.starts_with('-') => {
                let _ = writeln!(io.err(), "{USAGE}");
                return 2;
            }
            _ => paths.push(arg),
        }
    }
    if matches!(mode, "pack" | "unpack")
        && !json
        && !gui
        && let ([path], Some(("--out", dest))) = (paths.as_slice(), option)
    {
        let result = if mode == "pack" {
            match (unsigned, keystore, key_alias) {
                (false, Some(key), Some(alias)) => pack::read_credentials(&mut io, key, alias)
                    .and_then(|sign| pack::build(path, dest, sign)),
                (true, None, None) => pack::build(path, dest, pack::Signing::Unsigned),
                (false, None, None) => pack::build(path, dest, pack::Signing::Debug),
                _ => Err("Use --ks and --ks-key-alias together, or --unsigned".into()),
            }
        } else {
            workspace::unpack(path, rule_file, dest)
        };
        return match result {
            Ok(()) => {
                let _ = writeln!(io.out, "Wrote {dest}");
                0
            }
            Err(e) => {
                let _ = writeln!(io.err(), "apk: {e}");
                1
            }
        };
    }
    if mode == "gui" && paths.is_empty() && !json {
        return viewer(Vec::new(), rule_file.into());
    }
    if !matches!(
        (mode, paths.len()),
        ("inspect" | "scan" | "smali", 1) | ("diff", 2)
    ) || (json && gui)
        || (mode == "smali" && (gui || json))
    {
        let _ = writeln!(io.err(), "{USAGE}");
        return 2;
    }
    if gui {
        return viewer(
            paths.into_iter().map(String::from).collect(),
            rule_file.into(),
        );
    }
    let inputs = paths
        .into_iter()
        .map(|path| Input::open(path, rule_file))
        .collect::<Result<Vec<_>, _>>();

    match inputs {
        Ok(inputs) => {
            if mode == "smali" {
                return match print_smali(&mut io, &inputs[0].package, option) {
                    Ok(()) => 0,
                    Err(e) => {
                        let _ = writeln!(io.err(), "apk: {e}");
                        1
                    }
                };
            }
            let r = if mode == "scan" {
                yarix_apk::scan_report(&inputs[0].path, &inputs[0].package)
            } else {
                report(&inputs)
            };
            if json {
                let _ = writeln!(io.out, "{}", r.json.to_string());
            } else {
                for line in r.lines {
                    let _ = writeln!(io.out, "{line}");
                }
            }
            0
        }
        Err(e) => {
            let _ = writeln!(io.err(), "apk: {e}");
            1
        }
    }
}
