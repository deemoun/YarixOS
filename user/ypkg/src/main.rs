#![no_std]
#![no_main]
extern crate alloc;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Write;
use yarix_update::{Arch, ypkg::*};
use yarixos_crypto::{
    ed25519::VerifyingKey,
    hash::{Hash, Sha256},
};
use yarixos_rt::{
    abi::{identity, sandbox as sb},
    accounts::Catalog,
    cli, fs,
    process::{self, Command},
};
mod center;
mod library;
#[path = "../../update/src/fetch.rs"]
mod fetch;
yarixos_rt::entry!(main);
type R<T> = Result<T, &'static str>;
const SOURCE: &str = include_str!("../../../assets/etc/ypkg.conf");
const MAX: usize = yarix_update::MAX_PAYLOAD + HEADER;
const BAD: &str = "invalid package catalog";
const IO: &str = "package storage error";
fn bytes(path: &str, max: usize) -> R<Vec<u8>> {
    let f = fs::File::open(path).map_err(|_| "cannot open source")?;
    let len = f.metadata().map_err(|_| IO)?.len() as usize;
    if len > max {
        return Err("file too large");
    }
    let mut data = Vec::new();
    data.try_reserve_exact(len).map_err(|_| "low memory")?;
    data.resize(len, 0);
    f.read_exact(&mut data).map_err(|_| IO)?;
    Ok(data)
}
fn source(path: &str, max: usize) -> R<Vec<u8>> {
    if path.starts_with("https://") {
        fetch::fetch(path, max)
    } else if path.starts_with('/') {
        bytes(path, max)
    } else {
        Err("use an absolute path or https://")
    }
}
fn text(path: &str) -> R<String> {
    match fs::metadata(path) {
        Err(yarixos_rt::Error::NOT_FOUND) => Ok(String::new()),
        Ok(_) => String::from_utf8(bytes(path, 65536)?).map_err(|_| BAD),
        _ => Err(IO),
    }
}
fn key() -> R<VerifyingKey> {
    let raw = bytes("/etc/ypkg.pub", 32)
        .map_err(|_| "external packages require /etc/ypkg.pub in the system image")?;
    VerifyingKey::from_bytes(raw.as_slice().try_into().map_err(|_| BAD)?).map_err(|_| BAD)
}
fn inspect(data: &[u8]) -> R<(&str, [u8; 32])> {
    let arch = if cfg!(target_arch = "aarch64") {
        Arch::Aarch64
    } else {
        Arch::X86_64
    };
    verify(data, arch, &key()?)
        .map_err(|_| "package signature, digest, manifest or architecture rejected")
}
fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}
#[derive(Clone)]
struct Package {
    id: String,
    spec: String,
    path: String,
}
impl Package {
    fn tool(&self) -> Option<&'static str> {
        if self.id != "base" { return None; }
        match self.path.as_str() {
            "/linux/workbench/libexec/vim" => Some("Vim 9.0 Tiny"),
            "/linux/workbench/libexec/htop" => Some("htop 3.2.2"),
            "/linux/workbench/libexec/tmux" => Some("tmux 3.3a"),
            "/linux/workbench/libexec/screen" => Some("GNU Screen 4.9"),
            "/linux/workbench/libexec/bash" => Some("GNU Bash 5.2.15"),
            "/linux/bin/dn" => Some("Directory Navigator 1.1.21"),
            "/linux/workbench/libexec/git" => Some("Git 2.39.5"),
            "/linux/workbench/libexec/mc" => Some("Midnight Commander 4.8.29"),
            _ => None,
        }
    }
    fn manifest(&self) -> Manifest<'_> {
        Manifest::parse(&self.spec).expect("validated manifest")
    }
    fn check(&self) -> R<Option<[u8; 32]>> {
        if self.id == "base" {
            return Ok(None);
        }
        let data = bytes(&self.path, MAX)?;
        let (spec, hash) = inspect(&data)?;
        if spec != self.spec || hex(&Sha256::digest(&data)) != self.id {
            return Err("modified package");
        }
        Ok(Some(hash))
    }
}
#[derive(Clone)]
struct Installed {
    pkg: Package,
    grant: u8,
    scope: String,
}
fn get<'a>(items: &'a [Installed], n: &str) -> Option<&'a Installed> {
    items.iter().find(|i| i.pkg.manifest().name == n)
}
fn candidate<'a>(items: &'a [Package], n: &str) -> Option<&'a Package> {
    items
        .iter()
        .filter(|p| p.manifest().name == n)
        .max_by_key(|p| p.manifest().version)
}
struct Db {
    root: String,
    uid: u32,
    available: Vec<Package>,
    active: Vec<Installed>,
    previous: Vec<Installed>,
    history: Vec<String>,
    saved: bool,
}
fn home() -> R<(String, u32)> {
    let uid = fs::raw::identity(identity::UID, 0, 0).map_err(|_| IO)? as u32;
    let dir = if uid == 0 {
        String::from("/data/.ypkg-root")
    } else {
        let path = Catalog::load().home(uid);
        if !path.starts_with("/data") {
            return Err("no local home");
        }
        format!("{path}/.ypkg")
    };
    Ok((dir, uid))
}
fn private(path: &str, uid: u32) -> R<()> {
    fs::create_dir_all(path).map_err(|_| IO)?;
    let meta = fs::metadata(path).map_err(|_| IO)?;
    if meta.uid != uid || !meta.is_dir() {
        return Err("unsafe directory owner");
    }
    if meta.mode & 0o777 != 0o700 {
        fs::chmod(path, 0o700).map_err(|_| IO)?
    }
    Ok(())
}
struct Lock(String);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::sync();
    }
}
fn lock() -> R<Lock> {
    let (dir, uid) = home()?;
    private(&dir, uid)?;
    let file = format!("{dir}/lock");
    let f = fs::File::create_new(&file)
        .map_err(|_| "package manager busy or stale lock (ypkg unlock)")?;
    let lock = Lock(file);
    f.write_all(
        format!(
            "{}",
            fs::raw::identity(identity::PID, 0, 0).map_err(|_| IO)?
        )
        .as_bytes(),
    )
    .map_err(|_| IO)?;
    Ok(lock)
}
fn scope_ok(dir: &str) -> bool {
    dir == "-"
        || (dir.starts_with("/data/")
            && dir.len() <= 256
            && !dir.contains(char::is_whitespace)
            && !dir[1..].split('/').any(|s| {
                matches!(
                    s,
                    "" | "." | ".." | ".ypkg" | ".ypkg-root" | ".secrets" | "modules"
                )
            }))
}
impl Db {
    fn load() -> R<Self> {
        let (root, uid) = home()?;
        let mut db = Self {
            root,
            uid,
            available: Vec::new(),
            active: Vec::new(),
            previous: Vec::new(),
            history: Vec::new(),
            saved: false,
        };
        for line in SOURCE.lines() {
            let (path, spec) = line.split_once(' ').ok_or(BAD)?;
            Manifest::parse(spec).map_err(|_| BAD)?;
            db.available.push(Package {
                id: "base".into(),
                spec: spec.into(),
                path: path.into(),
            });
        }
        for line in text(&format!("{}/index", db.root))?.lines() {
            let (id, spec) = line.split_once(' ').ok_or(BAD)?;
            let p = db.cached(id, spec)?;
            db.available.push(p);
        }
        let mut seeded = false;
        let mut tools_seeded = false;
        let mut bash_seeded = false;
        let mut dn_seeded = false;
        for line in text(&format!("{}/state", db.root))?.lines() {
            if line == "terminal-v1" { tools_seeded = true; continue; }
            if line == "bash-v1" {
                bash_seeded = true;
                continue;
            }
            if line == "dn-v1" {
                dn_seeded = true;
                continue;
            }
            if line == "workbench-v1" {
                seeded = true;
                continue;
            }
            if line == "saved" {
                db.saved = true;
                continue;
            }
            if let Some(s) = line.strip_prefix("log ") {
                db.history.push(s.into());
                continue;
            }
            let mut f = line.splitn(5, ' ');
            let tag = f.next().ok_or(BAD)?;
            let grant: u8 = f.next().ok_or(BAD)?.parse().map_err(|_| BAD)?;
            let scope = f.next().filter(|s| scope_ok(s)).ok_or(BAD)?;
            let id = f.next().ok_or(BAD)?;
            let spec = f.next().ok_or(BAD)?;
            let pkg = if id == "base" {
                db.available
                    .iter()
                    .find(|p| p.id == id && p.spec == spec)
                    .ok_or(BAD)?
                    .clone()
            } else {
                db.cached(id, spec)?
            };
            if grant & !pkg.manifest().rights != 0 {
                return Err(BAD);
            }
            let list = match tag {
                "active" => &mut db.active,
                "previous" => &mut db.previous,
                _ => return Err(BAD),
            };
            if get(list, pkg.manifest().name).is_some() {
                return Err(BAD);
            }
            list.push(Installed {
                pkg,
                grant,
                scope: scope.into(),
            });
        }
        // Seed fresh accounts and pre-workbench catalogs once. Explicit removals persist.
        if !seeded || !dn_seeded || !bash_seeded || !tools_seeded {
            for pkg in db.available.iter().filter(|p| {
                p.tool().is_some() && !match p.manifest().name {
                    "vim" | "htop" | "tmux" | "screen" => tools_seeded,
                    "bash" => bash_seeded,
                    "dn" => dn_seeded,
                    _ => seeded,
                }
            }) {
                for list in [&mut db.active, &mut db.previous] {
                    if get(list, pkg.manifest().name).is_none() {
                        list.push(Installed { pkg: pkg.clone(), grant: 0, scope: "-".into() });
                    }
                }
            }
        }
        Ok(db)
    }
    fn cached(&self, id: &str, spec: &str) -> R<Package> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(BAD);
        }
        Manifest::parse(spec).map_err(|_| BAD)?;
        Ok(Package {
            id: id.into(),
            path: format!("{}/{id}.ypkg", self.root),
            spec: spec.into(),
        })
    }
    fn import(&self, path: &str) -> R<Package> {
        let data = source(path, MAX)?;
        let (spec, _) = inspect(&data)?;
        let pkg = self.cached(&hex(&Sha256::digest(&data)), spec)?;
        fs::write_atomic(&pkg.path, &data).map_err(|_| IO)?;
        fs::chmod(&pkg.path, 0o500).map_err(|_| IO)?;
        Ok(pkg)
    }
    fn refresh(&self, base: &str) -> R<String> {
        let base = base.trim_end_matches('/');
        if base.contains(char::is_whitespace) {
            return Err(BAD);
        }
        let data = source(&format!("{base}/index"), 8192)?;
        let list = core::str::from_utf8(&data).map_err(|_| BAD)?;
        let mut index = String::new();
        let mut count = 0;
        for line in list.lines() {
            if count >= 32 || !name(line) {
                return Err(BAD);
            }
            let pkg = self.import(&format!("{base}/{line}.ypkg"))?;
            if pkg.manifest().name != line {
                return Err(BAD);
            }
            writeln!(index, "{} {}", pkg.id, pkg.spec).map_err(|_| IO)?;
            count += 1;
        }
        fs::write_atomic(&format!("{}/index", self.root), index).map_err(|_| IO)?;
        fs::write_atomic(&format!("{}/repo", self.root), base).map_err(|_| IO)?;
        Ok(format!("Verified {count} repository packages"))
    }
    fn store(&mut self, action: &str) -> R<String> {
        let mut buf = String::from("saved\nworkbench-v1\ndn-v1\nbash-v1\nterminal-v1\n");
        for (tag, list) in [("active", &self.active), ("previous", &self.previous)] {
            for i in list {
                writeln!(
                    buf,
                    "{tag} {} {} {} {}",
                    i.grant, i.scope, i.pkg.id, i.pkg.spec
                )
                .map_err(|_| IO)?;
            }
        }
        self.history.push(format!(
            "{} {action}",
            yarixos_rt::sys::clock_wall().unwrap_or(0)
        ));
        for line in self.history.iter().rev().take(32).rev() {
            writeln!(buf, "log {line}").map_err(|_| IO)?;
        }
        if buf.len() > 65536 {
            return Err("catalog capacity exceeded");
        }
        fs::write_atomic(&format!("{}/state", self.root), buf).map_err(|_| IO)?;
        Ok(format!("Committed {action}"))
    }
    fn resolve(&mut self, first: Package) -> R<()> {
        let mut queue = alloc::vec![first];
        while let Some(pkg) = queue.pop() {
            let m = pkg.manifest();
            if let Some(old) = get(&self.active, m.name) {
                if old.pkg.manifest().version >= m.version {
                    if old.pkg.id == pkg.id && old.pkg.spec == pkg.spec {
                        continue;
                    }
                    return Err("downgrade or conflicting version");
                }
            }
            pkg.check()?;
            let old = get(&self.active, m.name);
            let grant = old.map_or(m.rights & !(NET | WORKERS), |p| p.grant & m.rights);
            let scope = old.map_or_else(|| String::from("-"), |p| p.scope.clone());
            self.active.retain(|p| p.pkg.manifest().name != m.name);
            for (n, min) in m.deps() {
                if get(&self.active, n).is_none_or(|p| p.pkg.manifest().version < min) {
                    queue.push(
                        candidate(&self.available, n)
                            .filter(|p| p.manifest().version >= min)
                            .ok_or("missing dependency")?
                            .clone(),
                    )
                }
            }
            self.active.push(Installed { pkg, grant, scope });
            if self.active.len() > 48 {
                return Err("package limit reached");
            }
        }
        Ok(())
    }
    fn validate(&self) -> R<()> {
        let mut done = Vec::new();
        while done.len() < self.active.len() {
            let before = done.len();
            for i in &self.active {
                let m = i.pkg.manifest();
                if !done.contains(&m.name)
                    && m.deps().all(|(n, v)| {
                        done.contains(&n)
                            && get(&self.active, n).is_some_and(|j| j.pkg.manifest().version >= v)
                    })
                {
                    done.push(m.name)
                }
            }
            if before == done.len() {
                return Err("required dependency missing or cyclic");
            }
        }
        Ok(())
    }
    fn launch(&self, n: &str, args: &[&str], gui: bool) -> R<i32> {
        self.validate()?;
        let item = get(&self.active, n).ok_or("not installed")?;
        let m = item.pkg.manifest();
        if m.library {return Err("libraries cannot be launched")}
        let hash = item.pkg.check()?;
        if item.pkg.tool().is_some() {
            if gui { return Err("Run this system tool in Terminal"); }
            return workbench(&item.pkg, args);
        }
        let linux = m.linux || item.pkg.path.starts_with("/linux/");
        let g = item.grant;
        if gui && g & GUI == 0 {
            return Err("Use ypkg run in Terminal for command line programs");
        }
        let dir = if item.scope == "-" {
            let d = format!("{}/apps/{n}", self.root);
            private(&d, self.uid)?;
            d
        } else {
            item.scope.clone()
        };
        let mut flags = sb::ENABLE | (m.mib as u32) << 8 | (m.seconds as u32) << 16;
        for (cap, flag) in [
            (GUI, sb::GUI),
            (NET, sb::NETWORK),
            (WORKERS, sb::THREADS),
            (READ, sb::DATA),
            (WRITE, sb::WRITE),
        ] {
            if g & cap != 0 {
                flags |= flag
            }
        }
        let mut cmd = Command::new(&item.pkg.path)
            .name(n)
            .argv0(n)
            .args(args.iter().copied())
            .confined(flags, &dir, m.percent, hash.as_ref())
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("YARIX_APP_DIR", &dir);
        if linux {
            cmd = cmd.linux();
        }
        let mut streams=0;
        if !gui {
            for i in 0..2 {
                if let Some(h) = process::take_startup_handle(i) {
                    streams+=1;
                    cmd = cmd.handle(h)
                }
            }
            if let Some(h) = process::take_stderr() {
                cmd = if linux { cmd.handle(h) } else { cmd.stderr(h) }
            }
        }
        if !linux {cmd=self.bind(n,cmd,streams)?;}
        let child = cmd.spawn().map_err(|_| "confined launch failed")?;
        if gui {
            return Ok(0);
        }
        child.wait().map(|v| v as i32).map_err(|_| "wait failed")
    }
}
// Screen signals its attaching client with SIGHUP on detach. LinuxRun
// reports that signal as -1. Recognize only an exact named session with
// a live server and its private marker back in detached mode.
fn screen_detached(args: &[&str]) -> bool {
    let name = match args {
        ["-r", name] | ["-ln", "-r", name] => *name,
        _ => return false,
    };
    let Ok(uid) = fs::raw::identity(identity::UID, 0, 0) else { return false };
    let path = format!("/data/screen-{uid}");
    let Ok(entries) = fs::read_dir(&path) else { return false };
    entries.flatten().any(|entry| {
        let Some((pid, session)) = entry.name.split_once('.') else { return false };
        let Ok(pid) = pid.parse::<u64>() else { return false };
        // PC LinuxRun getpid returns the scheduler ID. Native process
        // numbers exclude the five reserved scheduler slots.
        #[cfg(target_arch = "x86_64")]
        let Some(pid) = pid.checked_sub(5) else { return false };
        session == name && pid > 0 &&
            fs::metadata(&format!("{path}/{}", entry.name)).is_ok_and(|m|
                m.is_file() && m.uid == uid as u32 && m.mode & 0o777 == 0o600) &&
            fs::raw::identity(identity::SIGNAL, pid, 0).is_ok()
    })
}

// Only these immutable base-image programs run like ordinary shell commands.
// Neither a cached manifest nor its package name can select this launch path.
fn workbench(pkg: &Package, args: &[&str]) -> R<i32> {
    let mut cmd = Command::new("/linux/bin/env").linux()
        .arg("LD_LIBRARY_PATH=/linux/workbench/lib:/linux/lib")
        .arg("LOCPATH=/linux/workbench/locale")
        .arg("LANG=C.UTF-8")
        .arg("PATH=/linux/workbench/libexec:/linux/bin");
    if matches!(pkg.path.as_str(), "/linux/workbench/libexec/screen" | "/linux/workbench/libexec/bash") {
        let uid = fs::raw::identity(identity::UID, 0, 0).map_err(|_| IO)? as u32;
        let path = format!("/data/screen-{uid}");
        if private(&path, uid).is_ok() {
            cmd = cmd.arg(&format!("SCREENDIR={path}"));
        }
    }
    cmd = match pkg.path.as_str() {
        "/linux/workbench/libexec/vim" | "/linux/workbench/libexec/htop"
        | "/linux/workbench/libexec/tmux" | "/linux/workbench/libexec/screen" => cmd
            .arg("LD_PRELOAD=/linux/workbench/lib/libterm.so:/linux/lib/libyarix-desktop.so")
            .arg("TERMINFO=/linux/workbench/share")
            .arg("TERM=xterm-256color")
            .arg("SHELL=/linux/workbench/libexec/bash")
            .arg("TMPDIR=/data").arg("TMUX_TMPDIR=/data")
            .arg(&pkg.path),
        "/linux/workbench/libexec/bash" => cmd
            .arg("LD_PRELOAD=/linux/workbench/lib/libterm.so:/linux/lib/libyarix-desktop.so")
            .arg("TERMINFO=/linux/workbench/share")
            .arg("SHELL=/linux/workbench/libexec/bash")
            .arg("TMPDIR=/data")
            .arg(&pkg.path),
        "/linux/bin/dn" => Command::new(&pkg.path).linux(),
        "/linux/workbench/libexec/git" => cmd
            // libcurl uses select for its resolver thread. Reuse MC's poll adapter.
            .arg("LD_PRELOAD=/linux/workbench/lib/libterm.so:/linux/lib/libyarix-desktop.so")
            .arg("GIT_EXEC_PATH=/linux/workbench/libexec")
            .arg("GIT_TEMPLATE_DIR=/linux/workbench/templates")
            .arg("GIT_PAGER=cat").arg("GIT_ALLOW_PROTOCOL=file:https")
            .arg(&pkg.path)
            .args(["-c", "http.sslCAInfo=/linux/workbench/share/ca.pem",
                   "-c", "pack.threads=1", "-c", "index.threads=1",
                   "-c", "gc.auto=0", "-c", "maintenance.auto=false"]),
        "/linux/workbench/libexec/mc" => cmd
            .arg("LD_PRELOAD=/linux/workbench/lib/libterm.so:/linux/lib/libyarix-desktop.so")
            .arg("TERMINFO=/linux/workbench/share")
            .arg("MC_DATADIR=/linux/workbench/share")
            .arg("MC_KEYMAP=/linux/workbench/share/mc.default.keymap")
            .arg("TMPDIR=/data").arg(&pkg.path).args(["-u", "-a"]),
        _ => return Err(BAD),
    };
    cmd = cmd.args(args.iter().copied());
    let mut stderr = process::take_stderr();
    let control = yarixos_rt::tty::Control::from_startup();
    for index in 0..2 {
        let Some(stream) = process::take_startup_handle(index) else { break };
        if index == 1 && stderr.is_none() {
            stderr = stream.duplicate(yarixos_rt::abi::rights::SAME).ok();
        }
        cmd = cmd.handle(stream);
    }
    if let Some(err) = stderr {
        cmd = cmd.handle(err);
        if let Some(tty) = control {
            if pkg.path == "/linux/workbench/libexec/bash" && (args.is_empty() || args == ["-i"]) {
                return interactive_bash(cmd, tty);
            }
            cmd = cmd.handle(tty.into_handle());
        }
    }
    let status = cmd.spawn().and_then(|child| child.wait())
        .map_err(|_| "system command failed")? as i32;
    if status == -1 && pkg.path == "/linux/workbench/libexec/screen" && screen_detached(args) {
        return Ok(0);
    }
    Ok(status)
}
// Keep the shell alive on Ctrl-C. Forward window changes to LinuxRun
// and target only a foreground group separate from Bash and its launcher.
fn interactive_bash(cmd: Command, mut tty: yarixos_rt::tty::Control) -> R<i32> {
    use yarixos_rt::{
        abi::signals,
        handle::{AsHandle, wait_item, wait_many},
        tty::{Control, Notice},
    };
    let (resize, endpoint) = Control::pair().map_err(|_| "terminal unavailable")?;
    let child = cmd.handle(endpoint).spawn().map_err(|_| "cannot start bash")?;
    let handle = child.as_handle().raw() as u64;
    let _ = tty.send(Notice::CatchInterrupt(true));
    let _ = tty.catch_suspend();
    loop {
        let mut items = [wait_item(&child, signals::TERMINATED), wait_item(&tty, Control::SIGNALS)];
        wait_many(&mut items, None).map_err(|_| "terminal wait failed")?;
        if items[0].observed != 0 {
            return child.wait().map(|code| code as i32).map_err(|_| "bash wait failed");
        }
        loop {
            let mut suspend = false;
            let notice = tty.try_recv_job(&mut suspend);
            match (notice, suspend) {
                (Ok(Some(Notice::WinSize(size))), _) => { let _ = resize.send(Notice::WinSize(size)); }
                (Ok(Some(Notice::Interrupt)), _) | (Ok(None), true) => {
                    if let Ok(group) = fs::raw::identity(identity::TTY_GROUP, handle, 0)
                        && group != 0
                        && let Ok(shell) = fs::raw::identity(identity::CHILD_PGID, handle, 0)
                        && group != shell
                        && let Ok(own) = fs::raw::identity(identity::GETPGID, 0, 0)
                        && group != own
                    {
                        let _ = fs::raw::identity(identity::SIGNAL, (1 << 63) | group, if suspend { 19 } else { 2 });
                    }
                }
                (Ok(Some(_)), _) => (),
                (Ok(None), false) => break,
                (Err(_), _) => {
                    let _ = child.kill();
                    return Ok(129);
                }
            }
        }
    }
}

fn rights(bits: u8) -> String {
    let mut list = Vec::new();
    for (b, label) in [
        (GUI, "gui"),
        (NET, "net"),
        (READ, "read"),
        (WRITE, "write"),
        (WORKERS, "threads"),
    ] {
        if bits & b != 0 {
            list.push(label)
        }
    }
    if list.is_empty() {
        return String::from("none");
    }
    list.join(",")
}
fn describe(db: &Db, n: &str) -> R<String> {
    let installed = get(&db.active, n);
    let p = installed
        .map(|i| &i.pkg)
        .or_else(|| candidate(&db.available, n))
        .ok_or("unknown package")?;
    let m = p.manifest();
    if let Some(title) = p.tool() {
        let state = if installed.is_some() { "installed" } else { "available" };
        return Ok(format!("{title}   {state}\nSystem command: {n} (LinuxRun)\nRuns with your account permissions in the current directory, without a package sandbox."));
    }
    let mut s = format!(
        "{} v{}   {}\nRequests {}   Dependencies {}\nAllocation and resident limit {} MiB   CPU {}%   {}",
        n,
        m.version,
        if installed.is_some() {
            "installed"
        } else {
            "available"
        },
        rights(m.rights),
        m.dependencies,
        m.mib,
        m.percent,
        if m.seconds == 0 {
            String::from("no time limit")
        } else {
            format!("{} s", m.seconds)
        }
    );
    if m.linux || p.path.starts_with("/linux/") {
        s.push_str("\nLinuxRun CLI (read-only)");
    }
    if let Some(i) = installed {
        let _ = write!(
            s,
            "\nGranted {}   Directory {}",
            rights(i.grant),
            if i.scope == "-" { "private" } else { &i.scope }
        );
    }
    Ok(s)
}
fn action(args: &[&str]) -> R<String> {
    if args == ["unlock"] {
        let (dir, _) = home()?;
        let path = format!("{dir}/lock");
        let pid = text(&path)?.parse::<u64>().map_err(|_| "no valid lock")?;
        if yarixos_rt::sysinfo::processes()
            .map_err(|_| IO)?
            .iter()
            .any(|p| p.pid == pid && yarixos_rt::sysinfo::name_str(&p.name) == "ypkg")
        {
            return Err("transaction in progress");
        }
        fs::remove_file(&path).map_err(|_| IO)?;
        return Ok("Unlocked".into());
    }
    if let ["verify", path] = args
        && (path.starts_with('/') || path.starts_with("https://"))
    {
        let b = source(path, MAX)?;
        return Ok(format!("Verified {}", inspect(&b)?.0));
    }
    let mutate = matches!(
        args.first(),
        Some(&("install" | "remove" | "upgrade" | "rollback" | "permit" | "scope" | "update"))
    );
    let _lock = if mutate { Some(lock()?) } else { None };
    let mut db = Db::load()?;
    let before = db.active.clone();
    let mut event = args.join(" ");
    if event.len() > 512 || event.chars().any(|c| c.is_control()) {
        return Err("invalid arguments");
    }
    match args {
        ["search"] | ["search", _] => {
            let mut out = String::new();
            for p in &db.available {
                if p.manifest()
                    .name
                    .contains(args.get(1).copied().unwrap_or(""))
                {
                    let _ = writeln!(out, "{}", p.spec);
                }
            }
            return Ok(out);
        }
        ["list"] => {
            let mut out = String::new();
            for i in &db.active {
                let m = i.pkg.manifest();
                if let Some(title) = i.pkg.tool() { let _=writeln!(out,"{} {title} system command",m.name); }
                else if m.library {let _=writeln!(out,"{} v{} library",m.name,m.version);}
                else {let _ = writeln!(out, "{} v{} sandbox {}", m.name, m.version, rights(i.grant));}
            }
            return Ok(out);
        }
        ["history"] => return Ok(db.history.join("\n")),
        ["libs", n] => return db.linked(n),
        ["why", n] => return db.consumers(n),
        ["info", n] => return describe(&db, n),
        ["verify"] | ["verify", _] => {
            db.validate()?;
            db.check_libraries(&[])?;
            if let Some(n) = args.get(1) {
                get(&db.active, n).ok_or("not installed")?.pkg.check()?;
            } else {
                for i in &db.active {
                    i.pkg.check()?;
                }
            }
            return Ok("Verified".into());
        }
        ["update", base] => return db.refresh(base),
        ["update"] => {
            let repo = text(&format!("{}/repo", db.root))?;
            if repo.is_empty() {
                return Ok("Using system image catalog".into());
            }
            return db.refresh(&repo);
        }
        ["install", n] => {
            let p = if n.starts_with('/') || n.starts_with("https://") {
                db.import(n)?
            } else {
                candidate(&db.available, n)
                    .ok_or("unknown package")?
                    .clone()
            };
            event = format!("install {}", p.spec);
            db.resolve(p)?;
        }
        ["upgrade"] | ["upgrade", _] => {
            if let Some(n) = args.get(1) {
                get(&before, n).ok_or("not installed")?;
            }
            for i in &before {
                let m = i.pkg.manifest();
                if args.get(1).is_none_or(|n| *n == m.name)
                    && let Some(next) = candidate(&db.available, m.name)
                        .filter(|p| p.manifest().version > m.version)
                        .cloned()
                {
                    db.resolve(next)?;
                }
            }
        }
        ["remove", n] => {
            if get(&db.active, n).is_none() {
                return Err("not installed");
            }
            db.active.retain(|i| i.pkg.manifest().name != *n);
        }
        ["rollback"] if db.saved => {
            db.active = core::mem::take(&mut db.previous);
            for item in &mut db.active {
                item.pkg.check()?;
                if let Some(old) = get(&before, item.pkg.manifest().name) {
                    item.grant &= old.grant;
                    item.scope = old.scope.clone();
                } else {
                    item.grant &= !(NET | WORKERS);
                    item.scope = "-".into();
                }
            }
        }
        ["rollback"] => return Err("no prior transaction"),
        ["permit", n, cap, value] => {
            let item = db
                .active
                .iter_mut()
                .find(|i| i.pkg.manifest().name == *n)
                .ok_or("not installed")?;
            let bit = match *cap {
                "read" => READ,
                "write" => WRITE,
                "net" => NET,
                "gui" => GUI,
                "threads" => WORKERS,
                _ => return Err("unknown capability"),
            };
            if item.pkg.manifest().rights & bit == 0 {
                return Err("permission not requested by manifest");
            }
            match *value {
                "on" => {
                    item.grant |= bit;
                    if bit == WRITE {
                        item.grant |= READ
                    }
                }
                "off" => {
                    item.grant &= !bit;
                    if bit == READ {
                        item.grant &= !WRITE
                    }
                }
                _ => return Err("use on or off"),
            }
            return db.store(&event);
        }
        ["scope", n, scope] => {
            let item = db
                .active
                .iter_mut()
                .find(|i| i.pkg.manifest().name == *n)
                .ok_or("not installed")?;
            if item.pkg.manifest().rights & READ == 0 {
                return Err("no data permission requested");
            }
            if *scope != "private"
                && (!scope_ok(scope) || !fs::metadata(scope).is_ok_and(|m| m.is_dir()))
            {
                return Err("select an existing directory below /data");
            }
            item.scope = if *scope == "private" {
                "-".into()
            } else {
                scope.to_string()
            };
            return db.store(&event);
        }
        _ => {
            return Err(
                "usage: ypkg search|list|info|libs|why|install|remove|update|upgrade|rollback|verify|permit|scope|history|run|center",
            );
        }
    }
    db.validate()?;
    db.check_libraries(if args==["rollback"]{&[]}else{&before})?;
    for item in &db.active {db.libraries(item.pkg.manifest().name)?;}
    if before.len() == db.active.len()
        && before.iter().all(|i| {
            get(&db.active, i.pkg.manifest().name)
                .is_some_and(|p| p.pkg.id == i.pkg.id && p.pkg.spec == i.pkg.spec)
        })
    {
        return Ok("Already current".into());
    }
    if matches!(db.uid, 0 | 1000)
        && before.iter().any(|old| {
            get(&db.active, old.pkg.manifest().name)
                .is_some_and(|i| i.pkg.id != old.pkg.id || i.pkg.spec != old.pkg.spec)
        })
    {
        fs::raw::snapshot("auto").map_err(|_| "cannot create pre-update snapshot")?;
    }
    db.previous = before;
    db.store(&event)
}
fn main() -> i32 {
    let mut argv = process::args();
    let invoked = argv.next().unwrap_or_default().rsplit('/').next();
    let mut args = Vec::new();
    if let Some(tool @ ("git" | "mc" | "dn" | "bash" | "vim" | "htop" | "tmux" | "screen")) = invoked {
        args.extend(["run", tool]);
    }
    args.extend(argv);
    if args.as_slice() == ["center"] {
        return center::open();
    }
    if let ["run", n, rest @ ..] = args.as_slice() {
        return Db::load()
            .and_then(|db| db.launch(n, rest, false))
            .unwrap_or_else(|e| {
                yarixos_rt::println!("ypkg: {e}");
                1
            });
    }
    let mut io = cli::Io::take();
    match action(&args) {
        Ok(s) => {
            let _ = writeln!(io.out, "{s}");
            0
        }
        Err(e) => {
            let _ = writeln!(io.out, "ypkg: {e}");
            1
        }
    }
}
