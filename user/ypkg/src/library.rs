//! Library capabilities are a subset of the signed manifest graph.
use super::*;
use alloc::collections::BTreeSet;
use yarixos_rt::{abi::dso::Image, vmo::Vmo};
const MACHINE: u8 = if cfg!(target_arch = "aarch64") {
    183
} else {
    62
};

impl Package {
    fn snapshot(&self) -> R<Vec<u8>> {
        let data = bytes(&self.path, MAX)?;
        if inspect(&data)?.0 != self.spec || hex(&Sha256::digest(&data)) != self.id {
            return Err("modified library");
        }
        Ok(data)
    }
}
fn image(data: &[u8]) -> R<Image<'_>> {
    Image::parse(data.get(HEADER..).ok_or(BAD)?, MACHINE).ok_or("invalid library")
}
fn exports(view: &Image<'_>) -> BTreeSet<String> {
    view.exports().map(|(name, _)| name.into()).collect()
}

impl Db {
    fn check_imports(&self, pkg: &Package) -> R<()> {
        let data = pkg.snapshot()?;
        let elf = &data[HEADER..];
        let mut scratch = [0; 4096];
        let imports = yarix_update::imports::startup(
            elf,
            |pos, buf| {
                let Some(src) = elf.get(pos..).and_then(|s| s.get(..buf.len())) else {
                    return false;
                };
                buf.copy_from_slice(src);
                true
            },
            &mut scratch,
        )
        .map_err(|_| "invalid startup imports")?;
        for row in imports.lines() {
            let (soname, required) = row.split_once(' ').ok_or(BAD)?;
            let id = soname
                .strip_prefix("lib")
                .and_then(|s| s.split_once(".so."))
                .ok_or(BAD)?
                .0;
            if !pkg.manifest().deps().any(|(name, _)| name == id) {
                return Err("undeclared startup library");
            }
            let dep = get(&self.active, id)
                .filter(|i| i.pkg.manifest().library)
                .ok_or("missing startup library")?;
            let raw = dep.pkg.snapshot()?;
            let view = image(&raw)?;
            let names = exports(&view);
            if view.soname != Some(soname)
                || required.split_whitespace().any(|s| !names.contains(s))
            {
                return Err("incompatible startup library");
            }
        }
        Ok(())
    }
    pub(super) fn check_libraries(&self, before: &[Installed]) -> R<()> {
        for item in &self.active {
            let m = item.pkg.manifest();
            let old = get(before, m.name);
            if old.is_some_and(|p| p.pkg.manifest().library != m.library) {
                return Err("package kind changed");
            }
            if !m.library {
                if !m.linux && item.pkg.id != "base" && old.is_none_or(|o| o.pkg.id != item.pkg.id)
                {
                    self.check_imports(&item.pkg)?;
                }
                continue;
            }
            let data = item.pkg.snapshot()?;
            let view = image(&data)?;
            let mut names = exports(&view);
            if let Some(old) = old.filter(|o| o.pkg.id != item.pkg.id) {
                let previous = old.pkg.snapshot()?;
                let prev = image(&previous)?;
                if prev.soname != view.soname || !exports(&prev).is_subset(&names) {
                    return Err("incompatible library upgrade");
                }
            }
            for need in view.needed() {
                let id = need
                    .strip_prefix("lib")
                    .and_then(|s| s.split_once(".so."))
                    .ok_or(BAD)?
                    .0;
                if !m.deps().any(|(name, _)| name == id) {
                    return Err("undeclared library dependency");
                }
                let dep = get(&self.active, id)
                    .filter(|p| p.pkg.manifest().library)
                    .ok_or("missing library")?;
                let raw = dep.pkg.snapshot()?;
                let provider = image(&raw)?;
                if provider.soname != Some(need) {
                    return Err("library ABI mismatch");
                }
                names.extend(exports(&provider));
            }
            for r in view.relocations() {
                if r.ok_or(BAD)?.name.is_some_and(|n| !names.contains(n)) {
                    return Err("unresolved library symbol");
                }
            }
        }
        Ok(())
    }
    pub(super) fn libraries<'a>(&'a self, n: &str) -> R<Vec<&'a Package>> {
        let mut nodes = alloc::vec![get(&self.active, n).ok_or("not installed")?];
        let mut result = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            let pkg = &nodes[i].pkg;
            if pkg.manifest().library {
                result.push(pkg)
            }
            for (id, _) in pkg.manifest().deps() {
                if !nodes.iter().any(|p| p.pkg.manifest().name == id) {
                    nodes.push(get(&self.active, id).ok_or(BAD)?)
                }
            }
            i += 1;
        }
        if result.len() > 12 {
            return Err("too many libraries");
        }
        Ok(result)
    }
    /// Walk reverse dependencies once, including indirect users.
    pub(super) fn consumers(&self, n: &str) -> R<String> {
        let mut queue = alloc::vec![get(&self.active, n).ok_or("not installed")?];
        let mut out = String::new();
        let mut i = 0;
        while i < queue.len() {
            let target = queue[i].pkg.manifest().name;
            for item in &self.active {
                let m = item.pkg.manifest();
                if queue.iter().any(|p| p.pkg.manifest().name == m.name) { continue; }
                if let Some((_, min)) = m.deps().find(|(id, _)| *id == target) {
                    let _ = writeln!(out, "{} requires {}@{}", m.name, target, min);
                    queue.push(item);
                }
            }
            i += 1;
        }
        if out.is_empty() { out.push_str("No installed dependents"); }
        Ok(out)
    }

    pub(super) fn linked(&self, n: &str) -> R<String> {
        let mut out = String::new();
        for pkg in self.libraries(n)? {
            let data = pkg.snapshot()?;
            let v = image(&data)?;
            let _ = writeln!(
                out,
                "{} => {} v{} ({} bytes)",
                v.soname.ok_or(BAD)?,
                pkg.manifest().name,
                pkg.manifest().version,
                data.len() - HEADER
            );
        }
        Ok(out)
    }
    pub(super) fn bind<'a>(&self, n: &str, mut cmd: Command<'a>, start: usize) -> R<Command<'a>> {
        let mut total = 0;
        for (index, pkg) in self.libraries(n)?.into_iter().enumerate() {
            let data = pkg.snapshot()?;
            let bytes = &data[HEADER..];
            let v = image(&data)?;
            total += v.rw + v.mem.next_multiple_of(4096);
            if total > get(&self.active, n).ok_or(BAD)?.pkg.manifest().mib as usize * (1 << 20) {
                return Err("library set exceeds sandbox budget");
            }
            let handle = Vmo::library(bytes)
                .map_err(|_| "library snapshot failed")?
                .into_handle();
            cmd = cmd
                .startup_number(&format!("lib{}", index + start), bytes.len())
                .handle(handle);
        }
        Ok(cmd)
    }
}
