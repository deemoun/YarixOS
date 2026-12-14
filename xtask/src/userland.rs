//! Userland build and system-image packing.
//!
//! Every crate under `user/` is a program: it is built for `aarch64-unknown-none`, stripped
//! (only what the loader needs: ELF header, program headers, loadable segments) and installed
//! as `/bin/<name>`. Files under `assets/` (except `*.md`) are installed at the same relative
//! path (e.g. `/fonts/Lato-Regular.ttf`). The image format is `yarixos_abi::image`. The test
//! suite (`user/tests`, `/bin/tests`) is only built and installed in the test configuration
//! (`crate::selftest()`).

use std::path::{Path, PathBuf};
use std::process::Command;

use yarixos_abi::image::{ALIGN, ENTRY_SIZE, Entry, HEADER_SIZE, Header, MAGIC, VERSION};

pub const USER_TARGET: &str = "aarch64-unknown-none";

/// User program package names (directories under `user/` with a Cargo.toml).
pub fn programs(root: &Path, include_tests: bool) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let dir = root.join("user");
    let rd = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let manifest = entry.path().join("Cargo.toml");
        let text = match std::fs::read_to_string(&manifest) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", manifest.display())),
        };
        let name = text
            .lines()
            .map(str::trim)
            .find_map(|l| {
                l.strip_prefix("name")
                    .map(str::trim_start)
                    .and_then(|r| r.strip_prefix('='))
                    .map(|r| r.trim().trim_matches('"').to_string())
            })
            .ok_or_else(|| format!("{}: no package name", manifest.display()))?;
        if include_tests || name != TEST_PROGRAM {
            out.push(name);
        }
    }
    out.sort();
    Ok(out)
}

/// Keeps only the ELF header, program headers and loadable segment contents.
pub fn strip_elf(elf: &[u8]) -> Result<Vec<u8>, String> {
    let rd16 = |o: usize| -> Result<u16, String> {
        elf.get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| "truncated ELF".to_string())
    };
    let rd32 = |o: usize| -> Result<u32, String> {
        elf.get(o..o + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .ok_or_else(|| "truncated ELF".to_string())
    };
    let rd64 = |o: usize| -> Result<u64, String> {
        elf.get(o..o + 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
            .ok_or_else(|| "truncated ELF".to_string())
    };
    if elf.get(0..4) != Some(b"\x7fELF") {
        return Err("not an ELF file".into());
    }
    let phoff = rd64(0x20)? as usize;
    let phentsize = rd16(0x36)? as usize;
    let phnum = rd16(0x38)? as usize;
    let mut end = phoff + phentsize * phnum;
    for i in 0..phnum {
        let ph = phoff + i * phentsize;
        if rd32(ph)? == 1 {
            let off = rd64(ph + 8)? as usize;
            let filesz = rd64(ph + 32)? as usize;
            end = end.max(off + filesz);
        }
    }
    let mut out = elf.get(..end).ok_or("segment beyond end of file")?.to_vec();
    // No section headers any more.
    out[0x28..0x30].fill(0); // e_shoff
    out[0x3a..0x40].fill(0); // e_shentsize, e_shnum, e_shstrndx
    Ok(out)
}

fn as_bytes<T>(v: &T) -> &[u8] {
    // SAFETY: only used on the image's repr(C) integer structs.
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, std::mem::size_of::<T>()) }
}

/// Packs `(path, contents)` pairs into a system image.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let align = ALIGN as usize;
    let entries_off = align;
    let names_off = entries_off + files.len() * ENTRY_SIZE;
    let names_len: usize = files.iter().map(|f| f.0.len()).sum();
    let mut data_off = (names_off + names_len).next_multiple_of(align);
    let mut entries = Vec::new();
    let mut names = Vec::new();
    let mut placed = Vec::new();
    // Compatibility paths can point at the same immutable image pages.
    let mut offsets = std::collections::HashMap::new();
    for (path, data) in files {
        let offset = *offsets.entry(data.as_slice()).or_insert_with(|| {
            let offset = data_off;
            placed.push((offset, data));
            data_off = (data_off + data.len()).next_multiple_of(align);
            offset
        });
        entries.push(Entry {
            name_off: names.len() as u32,
            name_len: path.len() as u32,
            data_off: offset as u64,
            size: data.len() as u64,
            _reserved: 0,
        });
        names.extend_from_slice(path.as_bytes());
    }
    let total = data_off.max(align);
    let mut out = vec![0u8; total];
    let h = Header {
        magic: MAGIC,
        version: VERSION,
        entry_count: files.len() as u32,
        total_size: total as u64,
        entries_off: entries_off as u64,
        names_off: names_off as u64,
        names_len: names_len as u64,
    };
    out[..HEADER_SIZE].copy_from_slice(as_bytes(&h));
    for (i, e) in entries.iter().enumerate() {
        let o = entries_off + i * ENTRY_SIZE;
        out[o..o + ENTRY_SIZE].copy_from_slice(as_bytes(e));
    }
    out[names_off..names_off + names_len].copy_from_slice(&names);
    for (off, data) in placed {
        out[off..off + data.len()].copy_from_slice(data);
    }
    out
}

pub fn collect_assets(
    dir: &Path,
    rel: &str,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    let mut ents: Vec<_> = rd.flatten().collect();
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with(".md") {
            continue;
        }
        let path = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if e.path().is_dir() {
            collect_assets(&e.path(), &path, out)?;
        } else {
            let data = std::fs::read(e.path()).map_err(|err| format!("{path}: {err}"))?;
            out.push((path, data));
        }
    }
    Ok(())
}

pub fn add_programs(
    root: &Path,
    bin_dir: &Path,
    progs: &[String],
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut bundle_bins = Vec::new();
    for item in std::fs::read_dir(root.join("assets/Applications")).map_err(|e| e.to_string())? {
        let dir = item.map_err(|e| e.to_string())?.path();
        if dir.extension().is_none_or(|ext| ext != "app") {
            continue;
        }
        let bytes = std::fs::read(dir.join("app.json")).map_err(|e| e.to_string())?;
        let manifest = yarixos_json::parse(&bytes)
            .map_err(|_| format!("invalid manifest in {}", dir.display()))?;
        let entry = manifest
            .get("entry")
            .and_then(|e| e.as_str())
            .ok_or("missing bundle entry")?;
        if let Some(binary) = entry
            .strip_prefix("bin/")
            .filter(|b| progs.iter().any(|p| p == b))
        {
            let name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("invalid bundle path")?;
            bundle_bins.push((binary.to_owned(), format!("Applications/{name}/{entry}")));
        }
    }
    let mut sizes = Vec::new();
    for p in progs {
        let elf = std::fs::read(bin_dir.join(p)).map_err(|e| format!("{p}: {e}"))?;
        let stripped = strip_elf(&elf).map_err(|e| format!("{p}: {e}"))?;
        sizes.push(format!("{p} {} KiB", stripped.len().div_ceil(1024)));
        if p == "xdg-open" { files.push(("bin/open".into(), stripped.clone())); }
        if p == "ys" {
            files.push(("bin/yarixscript".into(), stripped.clone()));
        }
        for (binary, dest) in &bundle_bins {
            if binary == p {
                files.push((dest.clone(), stripped.clone()));
            }
        }
        files.push((format!("bin/{p}"), stripped));
    }
    eprintln!("xtask: user programs: {}", sizes.join(", "));
    Ok(())
}

/// Optional trusted SDK libraries from a host-controlled image build directory.
/// Runtime package installation still requires signed libraries.
pub fn add_sdk_libraries(arch: &str, files: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let Some(root) = std::env::var_os("YARIX_SDK_LIB_DIR") else { return Ok(()) };
    let dir = Path::new(&root).join(arch);
    let machine = match arch { "aarch64" => 183, "x86_64" => 62, _ => return Err(arch.into()) };
    for item in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let item = item.map_err(|e| e.to_string())?;
        // CMake creates development symlinks beside versioned libraries.
        if item.file_type().map_err(|e| e.to_string())?.is_symlink() { continue; }
        let name = item.file_name().into_string().map_err(|_| "invalid library name")?;
        let path = format!("lib/{name}");
        if !yarixos_abi::dso::valid(&name) || files.iter().any(|(p,_)| p == &path) {
            return Err(format!("invalid or duplicate SDK library {name}"));
        }
        let bytes = std::fs::read(item.path()).map_err(|e| e.to_string())?;
        let image = yarixos_abi::dso::Image::parse(&bytes,machine)
            .ok_or_else(||format!("invalid {arch} library {name}"))?;
        if image.soname != Some(name.as_str()) { return Err(format!("SONAME mismatch: {name}")); }
        files.push((path,bytes));
    }
    Ok(())
}

/// Standalone ports still work on single-app images and static recovery builds.
/// Relink both clients together so a stale import table cannot reach an image.
pub fn add_qt_apps(root: &Path, arch: &str, files: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let machine: u16 = match arch {
        "aarch64" => 183,
        "x86_64" => 62,
        _ => return Err(format!("unsupported Qt architecture {arch}")),
    };
    let qt = root.join("target/qt-sources");
    let editor = qt.join(format!("editor-{arch}"));
    let writer = root.join(format!("target/focuswriter/native-{arch}"));
    let mut featherpad = editor.join("featherpad/featherpad");
    let mut focuswriter = writer.join("focuswriter");
    let read = |path: &Path| {
        let elf = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        if elf.get(18..20) != Some(&machine.to_le_bytes()) {
            return Err(format!("{} machine type does not match {arch}", path.display()));
        }
        strip_elf(&elf)
    };

    if std::env::var_os("YARIX_STATIC_QT").is_none()
        && featherpad.is_file() && focuswriter.is_file()
        && editor.join("build.ninja").is_file() && writer.join("build.ninja").is_file()
    {
        let status = Command::new("python3")
            .arg(root.join("ports/qt/shared/link.py"))
            .arg(arch)
            .status()
            .map_err(|e| format!("starting shared Qt linker: {e}"))?;
        if !status.success() {
            return Err("shared Qt link failed".into());
        }
        let output = qt.join(format!("shared-{arch}"));
        featherpad = output.join("featherpad");
        focuswriter = output.join("focuswriter");
        files.push(("lib/libyarixqt.so.1".into(), read(&output.join("libyarixqt.so.1"))?));
    }
    if featherpad.is_file() {
        files.push(("Applications/FeatherPad.app/bin/featherpad".into(), read(&featherpad)?));
        files.push(("Applications/FeatherPad.app/app.json".into(),
                    include_bytes!("../../ports/featherpad/app.json").to_vec()));
    }
    if !focuswriter.is_file() {
        return Ok(());
    }
    files.push(("Applications/FocusWriter.app/bin/focuswriter".into(), read(&focuswriter)?));
    files.push(("Applications/FocusWriter.app/app.json".into(),
                include_bytes!("../../ports/focuswriter/app.json").to_vec()));
    if writer.join("viewer").is_file() {
        files.push(("Applications/FocusWriter.app/share/viewer".into(), b"1".to_vec()));
    }
    let src = root.join(format!("target/focuswriter/src-{arch}"));
    for (source, destination) in [
        ("COPYING", "COPYING"),
        ("CREDITS", "CREDITS"),
        ("resources/symbols/symbols1600.dat", "share/symbols1600.dat"),
        ("resources/themes/gentleblues.theme", "share/themes/gentleblues.theme"),
        ("resources/themes/oldschool.theme", "share/themes/oldschool.theme"),
    ] {
        let bytes = std::fs::read(src.join(source))
            .map_err(|e| format!("reading FocusWriter {source}: {e}"))?;
        files.push((format!("Applications/FocusWriter.app/{destination}"), bytes));
    }
    Ok(())
}

/// Both native images ship the same C tools and desktop assets.
pub fn add_shared_tools(
    root: &Path,
    bin_dir: &Path,
    files: &mut Vec<(String, Vec<u8>)>,
    configure: impl Fn(&mut Command),
) -> Result<(), String> {
    for (name, script, args) in [
        ("xxd", "sdk/c/cc", &["ports/xxd/xxd.c", "-o"][..]),
        ("viberacer", "ports/small3dlib/build.sh", &[][..]),
        ("links-render", "ports/links/build.sh", &[][..]),
        ("netsurf-dom", "ports/netsurf/install.sh", &[][..]),
        ("dosbox", "ports/dosbox-pure/build-session.sh", &[][..]),
        ("dosbox-check", "ports/dosbox-pure/build-guest-check.sh", &[][..]),
    ] {
        let output = bin_dir.join(name);
        let mut cmd = Command::new(root.join(script));
        cmd.current_dir(root).args(args).arg(&output);
        configure(&mut cmd);
        if !cmd
            .status()
            .map_err(|e| format!("building {name}: {e}"))?
            .success()
        {
            return Err(format!("building {name} failed"));
        }
        let elf = std::fs::read(output).map_err(|e| format!("reading {name}: {e}"))?;
        let stripped = strip_elf(&elf)?;
        if name == "dosbox" {
            files.push(("Applications/DOSBox.app/bin/dosbox".into(), stripped.clone()));
        }
        files.push((format!("bin/{name}"), stripped));
    }
    collect_assets(&root.join("assets"), "", files)
}

/// Builds all user programs and packs the system image; returns its path.
pub fn build(root: &Path, release: bool) -> Result<PathBuf, String> {
    build_to(root, release, image_path(root, release))
}

pub fn build_to(root: &Path, release: bool, out: PathBuf) -> Result<PathBuf, String> {
    std::fs::create_dir_all(out.parent().expect("image directory")).map_err(|e| e.to_string())?;
    let profile = if release { "release" } else { "debug" };
    let progs = programs(root, crate::selftest())?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    if !progs.is_empty() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let mut cmd = Command::new(cargo);
        cmd.current_dir(root)
            .args(["build", "--target", USER_TARGET]);
        for p in &progs {
            cmd.args(["-p", p]);
        }
        if release {
            cmd.arg("--release");
        }
        let st = cmd.status().map_err(|e| format!("cargo: {e}"))?;
        if !st.success() {
            return Err("userland build failed".into());
        }
        let bin_dir = root.join("target").join(USER_TARGET).join(profile);
        add_programs(root, &bin_dir, &progs, &mut files)?;
    }
    add_shared_tools(
        root,
        &root.join("target").join(USER_TARGET).join(profile),
        &mut files,
        |_| {},
    )?;
    collect_assets(&root.join("ports/linux-runtime/aarch64"), "linux", &mut files)?;
    add_linux_shell(root,"aarch64",&mut files)?;
    add_qt_apps(root, "aarch64", &mut files)?;
    add_sdk_libraries("aarch64", &mut files)?;
    let list = out.with_file_name(if crate::selftest() {
        "roots-selftest.txt"
    } else {
        "roots.txt"
    });
    if let Some(roots) = crate::tlsserve::image_roots(root, &list)? {
        files.push(("etc/ssl/roots.bin".into(), roots));
    }
    if crate::selftest() {
        // The TLS test servers' names, so that no test query leaves for the host's DNS.
        if let Some((_, hosts)) = files.iter_mut().find(|(n, _)| n == "etc/hosts") {
            hosts.extend_from_slice(crate::tlsserve::TEST_HOSTS.as_bytes());
        }
    }
    crate::manuals::install(&mut files)?;
    let img = pack(&files);
    std::fs::write(&out, &img).map_err(|e| e.to_string())?;
    eprintln!(
        "xtask: system image {} ({} files, {} KiB)",
        out.display(),
        files.len(),
        img.len().div_ceil(1024)
    );
    Ok(out)
}

/// The test suite program, installed only in the test configuration.
const TEST_PROGRAM: &str = "tests";

/// Path of the packed image for a profile and configuration (whether or not it exists).
pub fn image_path(root: &Path, release: bool) -> PathBuf {
    root.join("target")
        .join("vibeos")
        .join(if release { "release" } else { "debug" })
        .join(if crate::selftest() {
            "system-selftest.img"
        } else {
            "system.img"
        })
}

fn add_python_modules(package: &Path, files: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    use yarixos_archive::tar::{BLOCK, Event, Kind, Reader};
    let archive = std::fs::read(package.join("stdlib.tar.gz")).map_err(|e| e.to_string())?;
    let data = yarixos_flate::gzip::decompress(&archive, 16 << 20).map_err(|e| format!("stdlib: {e:?}"))?;
    let mut reader = Reader::new();
    let mut modules = Vec::new();
    for block in data.chunks_exact(BLOCK) {
        match reader.block(block.try_into().unwrap()).map_err(|e| e.to_string())? {
            Event::Entry(entry) => {
                let path = String::from_utf8(entry.name).map_err(|e| e.to_string())?;
                if entry.kind != Kind::File || !path.ends_with(".py")
                    || path.split('/').any(|c| matches!(c, "" | "." | "..")) {
                    return Err(format!("unexpected Python module {path}"));
                }
                modules.push((format!("linux/lib/python3.11/{path}"), Vec::new()));
            }
            Event::Data(n) => modules.last_mut().ok_or("missing module")?.1.extend_from_slice(&block[..n]),
            Event::Skip => {}
            Event::End => break,
        }
    }
    reader.finish().map_err(|e| e.to_string())?;
    files.extend(modules);
    files.push(("linux/lib/python3.11/lib-dynload/README".into(), b"Built-in extensions only.\n".to_vec()));
    Ok(())
}

pub(crate) fn add_linux_shell(root: &Path, arch: &str, files: &mut Vec<(String,Vec<u8>)>) -> Result<(),String> {
    let (_, apps) = files.iter_mut().find(|(name, _)| name == "etc/apps.conf").ok_or("missing desktop launcher configuration")?;
    apps.extend_from_slice(b"Linux Shell, terminal, /bin/terminal /bin/linuxrun /linux/bin/busybox sh -i\n");
    let machine: u16 = match arch {
        "aarch64" => 183,
        "x86_64" => 62,
        _ => return Err(format!("unsupported guest architecture {arch}")),
    };
    let package = root.join("ports/python/packages");
    add_python_modules(&package, files)?;
    for (name, dest) in [("python3","linux/bin"), ("libz.so.1","linux/lib")] {
        let data = std::fs::read(package.join(format!("{name}-{arch}.gz"))).map_err(|e| e.to_string())?;
        let elf = yarixos_flate::gzip::decompress(&data, 12 << 20).map_err(|e| format!("{name}: {e:?}"))?;
        if !elf.starts_with(b"\x7fELF") || elf.get(18..20) != Some(&machine.to_le_bytes()) {
            return Err(format!("invalid {arch} ELF for {name}"));
        }
        files.push((format!("{dest}/{name}"),elf));
    }
    for (name, dest) in [("python3.11-minimal.txt","licenses"), ("zlib1g.txt","licenses")] {
        files.push((format!("{dest}/{name}"),std::fs::read(package.join(name)).map_err(|e|e.to_string())?));
    }
    // Both image builders share the same verified, architecture-specific CLI payload.
    let status = std::process::Command::new("python3")
        .arg(root.join("ports/workbench/build.py")).args([arch, "--image"])
        .status().map_err(|e| e.to_string())?;
    if !status.success() { return Err(format!("failed to stage {arch} workbench")); }
    collect_assets(&root.join("target/workbench").join(arch).join("image"), "linux/workbench", files)?;
    // pack() deduplicates aliases, so they share ypkg's executable pages.
    let ypkg = files.iter().find(|(name,_)| name=="bin/ypkg").ok_or("missing ypkg")?.1.clone();
    let navigator = std::process::Command::new("python3")
        .arg(root.join("ports/directory-navigator/stage.py")).arg(arch)
        .status().map_err(|e| e.to_string())?;
    if !navigator.success() { return Err(format!("failed to stage {arch} Directory Navigator")); }
    collect_assets(&root.join("target/dn").join(arch).join("image"), "", files)?;
    for tool in ["git", "mc", "dn", "bash", "vim", "htop", "tmux", "screen"] {
        files.push((format!("bin/{tool}"), ypkg.clone()));
    }
    let wrapper = files.iter().find(|(name,_)| name=="bin/linuxrun").ok_or("missing linuxrun")?.1.clone();
    files.push(("bin/python3".into(), wrapper));
    let dbus = root.join("ports/dbus/packages").join(arch);
    for name in [
        "dbus-daemon", "dbus-send", "qt-dbus-echo", "desktop-services", "libapparmor.so.1", "libaudit.so.1",
        "libcap-ng.so.0", "libcap.so.2", "libdbus-1.so.3", "libexpat.so.1", "libgcrypt.so.20",
        "libgpg-error.so.0", "liblz4.so.1", "liblzma.so.5", "libpcre2-8.so.0",
        "libselinux.so.1", "libsystemd.so.0", "libzstd.so.1",
    ] {
        let path = dbus.join(format!("{name}.gz"));
        let compressed = std::fs::read(&path).map_err(|e| e.to_string())?;
        let elf = yarixos_flate::gzip::decompress(&compressed, if name == "desktop-services" { 32 << 20 } else { 8 << 20 }).map_err(|e| format!("{name}: {e:?}"))?;
        let dest = match name {
            "qt-dbus-echo" => "examples/dbus",
            "desktop-services" => "bin",
            "dbus-daemon" | "dbus-send" => "linux/bin",
            lib if lib.starts_with("lib") => "linux/lib",
            _ => return Err(format!("unknown D-Bus package {name}")),
        };
        if !elf.starts_with(b"\x7fELF") || elf.get(18..20) != Some(&machine.to_le_bytes()) {
            return Err(format!("invalid {arch} ELF for {name}"));
        }
        files.push((format!("{dest}/{name}"), elf));
    }
    for name in ["player", "audiocodec"] {
        let package = root.join("ports/mpv/packages").join(format!("{name}-{arch}.gz"));
        let packed = std::fs::read(&package)
            .map_err(|e| format!("reading {}: {e}", package.display()))?;
        let elf = yarixos_flate::gzip::decompress(&packed, 32 << 20)
            .map_err(|e| format!("unpacking {arch} {name}: {e:?}"))?;
        if !elf.starts_with(b"\x7fELF") || elf.get(18..20) != Some(&machine.to_le_bytes()) {
            return Err(format!("invalid {arch} {name} executable"));
        }
        files.push((format!("bin/{name}"), elf));
    }
    let package = root.join(format!("ports/gemini/packages/gemini-{arch}.gz"));
    let compressed = std::fs::read(&package).map_err(|e| format!("reading {}: {e}", package.display()))?;
    let gemini = yarixos_flate::gzip::decompress(&compressed, 48 << 20)
        .map_err(|e| format!("unpacking Gemini Commander for {arch}: {e:?}"))?;
    if !gemini.starts_with(b"\x7fELF") || gemini.get(18..20) != Some(&machine.to_le_bytes()) {
        return Err(format!("invalid Gemini Commander executable for {arch}"));
    }
    files.push(("Applications/GeminiCommander.app/bin/gemini-commander".into(), gemini));
    let clock = root.join("ports/linux-qt/packages").join(format!("QtClock-{arch}.tar.gz"));
    if clock.is_file() {
        files.push(("examples/linux/QtClock.tar.gz".into(), std::fs::read(clock).map_err(|e| e.to_string())?));
    }
    if arch == "x86_64" {
        files.push(("linux/app-command".into(),std::fs::read(root.join("ports/linux-runtime/x86_64/app-command")).map_err(|e|e.to_string())?));
    }
    let opener = std::fs::read(root.join("ports/linux-runtime").join(arch).join("open-cli")).map_err(|e| e.to_string())?;
    for name in ["open", "xdg-open"] {
        files.push((format!("linux/bin/{name}"), opener.clone()));
    }
    let busybox = std::fs::read(root.join("ports/linux-runtime").join(arch).join("bin/busybox")).map_err(|e| e.to_string())?;
    // The image packer shares identical data pages for these multicall entries.
    for applet in ["sh", "wc", "cat", "ls", "grep", "sort", "head", "tail", "tr", "mkdir", "chmod", "cp", "mv", "rm", "uname", "env", "printf", "true", "false", "touch", "pwd", "echo", "sleep"] {
        files.push((format!("linux/bin/{applet}"), busybox.clone()));
    }
    if arch == "x86_64" {
        files.push(("linux/bin/busybox".into(),busybox));
        collect_assets(&root.join("ports/linux-runtime/x86_64/lib"), "linux/lib", files)?;
    }
    Ok(())
}
