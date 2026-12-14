//! A per-open snapshot. Readers may seek and enumerate without holding scheduler locks.
use super::{Error, KResult, Node};
use alloc::{
    format,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use yarixos_abi::{
    DirEntry, ProcInfo,
    fs::{KIND_DIR, KIND_FILE},
};
#[derive(Clone)]
pub struct Tree {
    data: Option<String>,
    children: Vec<(String, Self)>,
}
impl Tree {
    fn dir() -> Self {
        Self {
            data: None,
            children: Vec::new(),
        }
    }
    fn file(&mut self, name: &str, data: String) {
        self.children.push((
            name.into(),
            Self {
                data: Some(data),
                children: Vec::new(),
            },
        ))
    }
    pub fn new(system: bool, cpus: u32, total: u64, free: u64, ns: u64) -> Self {
        let mut tree = Self::dir();
        if system {
            let mut cpu = Self::dir();
            cpu.file("online", format!("0-{}\n", cpus.saturating_sub(1)));
            cpu.file(
                "architecture",
                format!(
                    "{}\n",
                    if cfg!(target_arch = "aarch64") {
                        "aarch64"
                    } else {
                        "x86_64"
                    }
                ),
            );
            let mut devices = Self::dir();
            devices.children.push(("cpu".into(), cpu));
            let mut inventory = String::new();
            let mut add = |device: &yarixos_abi::hardware::Device| {
                use core::fmt::Write;
                let name = core::str::from_utf8(device.name.split(|v| *v == 0).next().unwrap_or(&[])).unwrap_or("?");
                let _ = writeln!(
                    inventory,
                    "{} {:08x} {} {} {}",
                    device.category, device.ids, device.first, device.second, name
                );
            };
            #[cfg(target_arch = "aarch64")]
            let _ = crate::drivers::inventory::visit(|node| {
                add(&node.device);
                Ok(())
            });
            #[cfg(target_arch = "x86_64")]
            {
                for d in crate::pci::devices() {
                    add(d);
                }
                if let Some(d) = crate::disk::device() {
                    add(&d.device);
                }
                for d in crate::removable::inventory() {
                    add(&d.device);
                }
                for d in crate::xhci::inputs() {
                    add(&d.device);
                }
            }
            devices.file("inventory", inventory);
            tree.children.push(("devices".into(), devices));
        } else {
            tree.file("uptime", format!("{}.{:02}\n", ns / 1000000000, ns / 10000000 % 100));
            tree.file(
                "meminfo",
                format!("MemTotal: {} kB\nMemFree: {} kB\n", total / 1024, free / 1024),
            );
            tree.file(
                "cpuinfo",
                format!(
                    "processors: {cpus}\narchitecture: {}\n",
                    if cfg!(target_arch = "aarch64") {
                        "aarch64"
                    } else {
                        "x86_64"
                    }
                ),
            );
        }
        tree
    }
    pub fn process(&mut self, p: &ProcInfo, me: bool, policy: &crate::sandbox::Policy, libraries: (bool,usize)) {
        let (provider, count) = libraries;
        let fixed = if provider { "1 fixed + " } else { "" };
        let (flags, charged, denied) = policy.usage();
        let scope = policy.scope();
        let percent = policy.percent();
        let name = core::str::from_utf8(p.name.split(|c| *c == 0).next().unwrap_or(&[])).unwrap_or("?");
        for entry in [Some(p.pid.to_string()), me.then(|| String::from("self"))]
            .into_iter()
            .flatten()
        {
            let mut d = Self::dir();
            d.file(
                "status",
                format!(
                    "Name:\t{name}\nPid:\t{}\nPPid:\t{}\nState:\t{}\nThreads:\t{}\nVmRSS:\t{} kB\nCPU_ns:\t{}\nSandbox:\t{flags:#x}\nSandboxBytes:\t{charged}\nSandboxDenied:\t{denied}\nSandboxScope:\t{scope}\nSandboxCPU:\t{percent}\nLibraries:\t{fixed}{count} dynamic\n",
                    p.pid,
                    p.parent,
                    p.state,
                    p.threads,
                    p.mem_bytes / 1024,
                    p.cpu_ns
                ),
            );
            d.file("comm", format!("{name}\n"));
            self.children.push((entry, d));
        }
    }
}
impl Node for Tree {
    fn kind(&self) -> u32 {
        if self.data.is_some() { KIND_FILE } else { KIND_DIR }
    }
    fn size(&self) -> u64 {
        self.data.as_ref().map_or(self.children.len(), String::len) as u64
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Node>> {
        self.children
            .iter()
            .find(|v| v.0 == name)
            .map(|v| Arc::new(v.1.clone()) as Arc<dyn Node>)
            .ok_or(Error::NOT_FOUND)
    }
    fn read_at(&self, off: u64, out: &mut [u8]) -> KResult<usize> {
        let src = self
            .data
            .as_ref()
            .ok_or(Error::IS_DIR)?
            .as_bytes()
            .get(off as usize..)
            .unwrap_or_default();
        let n = src.len().min(out.len());
        out[..n].copy_from_slice(&src[..n]);
        Ok(n)
    }
    fn readdir(&self, cookie: u64, out: &mut [DirEntry]) -> KResult<(usize, u64)> {
        if self.data.is_some() {
            return Err(Error::NOT_DIR);
        }
        let mut count = 0;
        for ((name, node), entry) in self.children.iter().skip(cookie as usize).zip(out) {
            *entry = DirEntry::empty();
            let n = name.len().min(entry.name.len());
            entry.name[..n].copy_from_slice(&name.as_bytes()[..n]);
            entry.name_len = n as _;
            entry.kind = node.kind();
            entry.size = node.size();
            count += 1;
        }
        Ok((count, cookie + count as u64))
    }
}
#[cfg(target_arch = "aarch64")]
pub struct Mount(pub bool);
#[cfg(target_arch = "aarch64")]
impl super::FileSystem for Mount {
    fn name(&self) -> &str {
        if self.0 { "sysfs" } else { "procfs" }
    }
    fn read_only(&self) -> bool {
        true
    }
    fn root(&self) -> Arc<dyn Node> {
        let f = crate::mm::frame::stats();
        let mut tree = Tree::new(
            self.0,
            crate::percpu::online_count() as _,
            (f.managed_pages * crate::mm::PAGE_SIZE) as _,
            (f.free_pages * crate::mm::PAGE_SIZE) as _,
            crate::time::now_ns(),
        );
        if !self.0 {
            let me = crate::proc::current_thread().map(|t| t.process.pid());
            for p in crate::proc::all_processes() {
                tree.process(&p.info(), me == Some(p.pid()), &p.sandbox, p.vm.libraries())
            }
        }
        Arc::new(tree)
    }
}
