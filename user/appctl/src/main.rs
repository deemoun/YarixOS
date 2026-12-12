#![no_std]
#![no_main]
extern crate alloc;
use core::fmt::Write;
macro_rules! say {
    ($out:expr, $($arg:tt)*) => {{ let _=writeln!($out, $($arg)*); }};
}
mod deb;
mod picker;
use alloc::{format, string::String, vec::Vec};
use yarixos_rt::{
    Error, Result,
    bundle::{Bundle, INSTALLED},
    cli::Out,
    fs, process,
};
yarixos_rt::entry!(main);
const BAD: Error = Error::INVALID;
const LIBS: &str = "/data/LinuxPackages";
fn valid(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('.')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
}
fn tree(src: &str, dst: &str, depth: u8) -> Result<()> {
    if depth == 0 {
        return Err(BAD);
    }
    for e in fs::read_dir(src)? {
        let e = e?;
        let a = format!("{src}/{}", e.name);
        let b = format!("{dst}/{}", e.name);
        if e.is_dir() {
            fs::create_dir(&b)?;
            tree(&a, &b, depth - 1)?
        } else if e.is_file() {
            fs::copy(&a, &b)?;
            fs::chmod(&b, fs::metadata(&a)?.mode & 0o777)?;
        } else {
            return Err(BAD);
        }
    }
    Ok(())
}
// Read DT_NEEDED via load segments so stripped ELF images work too.
fn needed(out: &mut Out, b: &[u8], executable: bool) -> Result<Vec<String>> {
    if b.len() < 64
        || !b.starts_with(b"\x7fELF\x02\x01")
        || !matches!(b[16..18], [2, 0] | [3, 0])
        || b[18..20]
            != if cfg!(target_arch = "aarch64") {
                [183, 0]
            } else {
                [62, 0]
            }
    {
        say!(out, "Expected a matching 64-bit guest ELF");
        return Err(BAD);
    }
    let word = |s: &[u8]| usize::from_le_bytes(s[..8].try_into().unwrap());
    let region = |off: usize, n: usize| b.get(off..).and_then(|s| s.get(..n)).ok_or(BAD);
    let stride = u16::from_le_bytes([b[54], b[55]]) as usize;
    if stride < 56 {
        return Err(BAD);
    }
    let headers = region(
        word(&b[32..]),
        stride * u16::from_le_bytes([b[56], b[57]]) as usize,
    )?
    .chunks_exact(stride);
    let entry = word(&b[24..]);
    if executable
        && (entry == 0
            || !headers.clone().any(|h| {
                h[..4] == [1, 0, 0, 0]
                    && h[4] & 1 != 0
                    && entry
                        .checked_sub(word(&h[16..]))
                        .is_some_and(|offset| offset < word(&h[32..]))
                    && region(word(&h[8..]), word(&h[32..])).is_ok()
            }))
    {
        say!(out, "ELF has no executable entry point");
        return Err(BAD);
    }
    let mut names = Vec::new();
    let mut base = 0;
    for h in headers.clone().filter(|h| h[..4] == [2, 0, 0, 0]) {
        for pair in region(word(&h[8..]), word(&h[32..]))?.chunks_exact(16) {
            let v = word(&pair[8..]);
            match word(pair) {
                0 => break,
                1 if names.len() < 1024 => names.push(v),
                1 => return Err(Error::TOO_BIG),
                5 => base = v,
                _ => (),
            }
        }
    }
    let mut out = Vec::new();
    if names.is_empty() {
        return Ok(out);
    }
    for h in headers.filter(|h| h[..4] == [1, 0, 0, 0]) {
        let delta = base.wrapping_sub(word(&h[16..]));
        if delta >= word(&h[32..]) {
            continue;
        }
        let strings = &region(word(&h[8..]), word(&h[32..]))?[delta..];
        for i in names {
            let s = strings.get(i..).ok_or(BAD)?;
            let name = core::str::from_utf8(&s[..s.iter().position(|x| *x == 0).ok_or(BAD)?])
                .map_err(|_| BAD)?;
            if !valid(name) {
                return Err(BAD);
            }
            out.push(String::from(name));
        }
        return Ok(out);
    }
    Err(BAD)
}
// Keep sibling libraries private to this transaction until the application is published.
fn sibling_library(out: &mut Out, source: &str, root: &str, name: &str) -> Result<bool> {
    let dir = fs::path::parent(source).ok_or(BAD)?;
    let mut candidates = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = fs::path::join(dir, &entry.name);
        if entry.is_file()
            && entry.name.ends_with(".deb")
            && entry.size <= 48 << 20
            && path != source
        {
            candidates.push(path);
        }
    }
    candidates.sort();
    let tmp = format!("{root}/.dependency");
    for path in candidates {
        fs::create_dir_all(&format!("{tmp}/lib"))?;
        fs::create_dir_all(&format!("{tmp}/bin"))?;
        let found = deb::extract(out, &fs::read(&path)?, &tmp, None).is_ok()
            && fs::exists(&format!("{tmp}/lib/{name}"));
        if found {
            fs::copy(&format!("{tmp}/lib/{name}"), &format!("{root}/lib/{name}"))?;
            say!(out, "Bundling {name} from {path}");
        }
        fs::remove_dir_all(&tmp)?;
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}
fn resolve(out: &mut Out, root: &str, entry: &str, source: &str) -> Result<()> {
    let mut queue = needed(out, &fs::read(entry)?, true)?;
    let mut seen = Vec::new();
    let mut missing = false;
    while let Some(name) = queue.pop() {
        if seen.contains(&name) {
            continue;
        }
        let dst = format!("{root}/lib/{name}");
        if !fs::exists(&dst) && !fs::exists(&format!("/linux/lib/{name}")) {
            for e in fs::read_dir(LIBS)? {
                let src = format!("{LIBS}/{}/lib/{name}", e?.name);
                if fs::exists(&src) {
                    say!(out, "Bundling {name} from {src}");
                    fs::copy(&src, &dst)?;
                    break;
                }
            }
            if !fs::exists(&dst) && !sibling_library(out, source, root, &name)? {
                say!(out, "Missing {name}");
                missing = true
            }
        }
        if fs::exists(&dst) {
            queue.extend(needed(out, &fs::read(&dst)?, false)?)
        }
        seen.push(name);
    }
    if missing {
        Err(Error::NOT_FOUND)
    } else {
        Ok(())
    }
}
fn refresh() {
    if let Ok(mut c) = yarixos_app::Connection::connect("Application Installer", None) {
        let _ = c.send(&yarixos_app::Request::RefreshDesktop);
    }
}
fn prepare(out: &mut Out, src: &str, stage: &str, choice: Option<&str>) -> Result<String> {
    let meta = fs::metadata(src)?;
    if meta.is_dir() {
        Bundle::load(src)?;
        tree(src, stage, 32)?;
        let bundle = Bundle::load(stage)?;
        needed(out, &fs::read(bundle.executable())?, true)?;
        fs::chmod(bundle.executable(), 0o755)?;
        return Ok(format!("{INSTALLED}/{}.app", bundle.id));
    }
    if meta.len() > 48 << 20 {
        return Err(Error::TOO_BIG);
    }
    fs::create_dir(&format!("{stage}/bin"))?;
    fs::create_dir(&format!("{stage}/lib"))?;
    let bytes = fs::read(src)?;
    let (id, entry) = if bytes.starts_with(b"!<arch>") {
        deb::extract(out, &bytes, stage, choice)?
    } else {
        let name = fs::path::file_name(src);
        if !valid(name) {
            return Err(BAD);
        }
        let dest = format!("{stage}/bin/{name}");
        fs::write(&dest, &bytes)?;
        fs::chmod(&dest, 0o755)?;
        (
            format!("linux.{}", name.replace('+', "_")),
            Some(String::from(name)),
        )
    };
    drop(bytes);
    let Some(name) = entry else {
        return Ok(format!("{LIBS}/{id}"));
    };
    resolve(out, stage, &format!("{stage}/bin/{name}"), src)?;
    fs::write(
        &format!("{stage}/app.json"),
        format!(
            r#"{{"id":"{id}","name":"{name}","kind":"linux","entry":"bin/{name}","icon":"terminal"}}"#
        ),
    )?;
    let installed = format!("{INSTALLED}/{id}.app");
    shell_command(stage, &installed, &name, &format!("{installed}/bin/{name}"))?;
    Bundle::load(stage)?;
    Ok(format!("{INSTALLED}/{id}.app"))
}
fn shell_command(stage: &str, installed: &str, name: &str, executable: &str) -> Result<()> {
    let commands = format!("{stage}/commands");
    fs::create_dir_all(&commands)?;
    let shim = format!("{commands}/{name}");
    if fs::exists(&shim) {
        return Ok(());
    }
    let mut template = fs::read("/linux/app-command")?;
    for (marker, value) in [
        ("YARIX_APP_EXECUTABLE_V1", String::from(executable)),
        (
            "YARIX_APP_LIBRARY_PATH_V1",
            format!("LD_LIBRARY_PATH={installed}/lib:/linux/lib"),
        ),
    ] {
        let offset = template
            .windows(marker.len())
            .position(|s| s == marker.as_bytes())
            .ok_or(BAD)?;
        let field = template.get_mut(offset..offset + 512).ok_or(BAD)?;
        if value.len() >= field.len() {
            return Err(Error::TOO_BIG);
        }
        field.fill(0);
        field[..value.len()].copy_from_slice(value.as_bytes());
    }
    fs::write(&shim, template)?;
    fs::chmod(&shim, 0o755)
}

fn configure(bundle: &Bundle, root: &str, mode: &str, args: &str) -> Result<()> {
    bundle.save_launch_options(mode, args)?;
    shell_command(
        root,
        root,
        fs::path::file_name(bundle.executable()),
        bundle.executable(),
    )
}
fn read_path(input: &mut yarixos_rt::io::Stream, out: &mut Out) -> Result<String> {
    let mut bytes = Vec::new();
    loop {
        let mut ch = [0];
        out.flush();
        if input.read(&mut ch)? == 0 {
            return Err(BAD);
        }
        match ch[0] {
            b'\r' | b'\n' => {
                say!(out, "");
                break;
            }
            3 | 27 => return Err(BAD),
            8 | 127 => {
                if bytes.pop().is_some() {
                    out.write_bytes(b"\x08 \x08")
                }
            }
            32..=255 => {
                if bytes.len() >= 1024 {
                    return Err(Error::TOO_BIG);
                }
                bytes.push(ch[0]);
                out.write_bytes(&ch)
            }
            _ => (),
        }
    }
    String::from_utf8(bytes).map_err(|_| BAD)
}
fn run(out: &mut Out, mut stream: Option<yarixos_rt::io::Stream>) -> Result<()> {
    let mut args = process::args().skip(1);
    let action = args.next().unwrap_or("");
    let mut line = String::new();
    let source = args.next();
    if action == "prompt"
        && source.is_none()
        && let Some(input) = stream.as_mut()
    {
        say!(
            out,
            "Application Installer\nEnter the path of a .app directory, Linux ELF or .deb"
        );
        line = read_path(input, out)?;
    }
    fs::create_dir_all(INSTALLED)?;
    fs::create_dir_all(LIBS)?;
    if action == "list" {
        for dir in [INSTALLED, LIBS] {
            for e in fs::read_dir(dir)? {
                let n = e?.name;
                say!(out, "{}", n.strip_suffix(".app").unwrap_or(&n))
            }
        }
        return Ok(());
    }
    let src = source.unwrap_or(&line);
    if src.is_empty() {
        return Err(BAD);
    }
    if action == "configure" && valid(src) {
        let root = format!("{INSTALLED}/{src}.app");
        let bundle = Bundle::load(&root)?;
        if let Some(mode) = args.next() {
            let values: Vec<_> = args.collect();
            return configure(&bundle, &root, mode, &values.join("\n"));
        }
        process::Command::new("/bin/appctl")
            .args(["launch-options", &root])
            .spawn()?;
        return Ok(());
    }
    if action == "run" && valid(src) {
        Bundle::load(&format!("{INSTALLED}/{src}.app"))?.launch_with_args(args)?;
        return Ok(());
    }
    if !matches!(action, "install" | "inspect" | "prompt") {
        return Err(BAD);
    }
    let stage = format!("/data/.install-{}", yarixos_rt::time::wall_clock_ns()?);
    fs::create_dir(&stage)?;
    let result = (|| {
        let dst = prepare(out, &yarixos_rt::env::absolute(src), &stage, args.next())?;
        say!(out, "Compatible ELF architecture. Destination {dst}");
        if action == "inspect" {
            return Ok(());
        }
        if fs::exists(&dst) {
            return Err(Error::ALREADY_EXISTS);
        }
        if action == "prompt" {
            say!(
                out,
                "Install this package? Only install trusted files. [y/N]"
            );
            out.flush();
            let mut buf = [0; 64];
            let input = stream.as_mut().ok_or(BAD)?;
            if input.read(&mut buf)? == 0 || !matches!(buf[0], b'y' | b'Y') {
                return Ok(());
            }
        }
        fs::rename(&stage, &dst)?;
        refresh();
        say!(out, "Installed {dst}");
        Ok(())
    })();
    if fs::exists(&stage) {
        fs::remove_dir_all(&stage)?
    }
    result
}
fn main() -> i32 {
    let mut args = process::args().skip(1);
    let action = args.next();
    if matches!(action, Some("pick-file" | "launch-options")) {
        return args.next().map_or(2, |root| {
            picker::run_picker(root, action == Some("pick-file"))
        });
    }
    let mut io = yarixos_rt::cli::Io::take();
    let out = &mut io.out;
    match run(out, io.input.take()) {
        Ok(()) => 0,
        Err(e) => {
            say!(
                out,
                "appctl: {e}\nUsage: appctl inspect|install FILE [PROGRAM] | list | run ID [ARGS...] | configure ID [file|arguments|interactive [ARGS...]]"
            );
            1
        }
    }
}
