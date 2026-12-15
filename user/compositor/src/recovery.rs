//! Persist only allowlisted, argument-free, unprivileged launcher entries.
use super::*;
use yarixos_rt::fs;

const APPS: &[&str] = &[
    "/bin/editor",
    "/bin/files",
    "/bin/counter",
    "/bin/widgets",
    "/bin/about",
    "/bin/settings",
    "app:com.yarixos.calendar",
];
const MIB: u64 = 1024 * 1024;

#[derive(Default)]
pub struct Recovery {
    pub saved: Option<u32>,
    pub pressure: u8,
    reserve: Vec<u8>,
    // Low byte holds presence bits, followed by two bits per app and the active desk.
    pending: u32,
    pub crashes: alloc::collections::VecDeque<(String, u64)>,
}

fn level(free: u64, total: u64, previous: u8) -> u8 {
    let critical = (total / 50).clamp(10 * MIB, 32 * MIB);
    let low = (total / 16).clamp(16 * MIB, 96 * MIB);
    if free < critical || (previous == 2 && free < critical + 2 * MIB) {
        2
    } else if free < low || (previous > 0 && free < low + 4 * MIB) {
        1
    } else {
        0
    }
}

impl Recovery {
    // A shell launch can bypass the desktop queue. Recheck before
    // mapping buffers: one refresh interval can cover several launches.
    pub fn admit(&mut self, pid: u64, root: Option<&Handle>) -> bool {
        self.check();
        if self.pressure != 2 {
            return true;
        }
        root.and_then(|r| process::Process::open(r, pid, yarixos_rt::abi::rights::SAME).ok())
            .and_then(|p| p.info().ok())
            .is_some_and(|info| sysinfo::name_str(&info.name) == "appguard")
    }

    pub fn check(&mut self) {
        let Ok(s) = sysinfo::system() else { return };
        let next = level(s.free_ram, s.total_ram, self.pressure);
        if next == 0
            && self.reserve.is_empty()
            && self.reserve.try_reserve_exact(MIB as usize).is_ok()
        {
            self.reserve.resize(MIB as usize, 1);
        }
        if next == self.pressure {
            return;
        }
        let old = self.pressure;
        self.pressure = next;
        println!(
            "compositor: memory pressure={} free={} KiB",
            next,
            s.free_ram / 1024
        );
        if next != 0 {
            self.reserve = Vec::new();
        }
        // Do not start a second helper while already under pressure.
        if old == 0 && next != 0 && s.free_ram >= 7 * MIB {
            let _ = yarixos_rt::thread::spawn(move || {
                let detail = if next == 2 {
                    "New launches paused. Close unused apps."
                } else {
                    "Save work and close unused apps."
                };
                let _ = Command::new("/bin/appguard")
                    .args(["memory", "Low memory.", detail])
                    .spawn();
            });
        }
    }
}

pub struct Snapshot {
    uid: u32,
    previous: Option<u32>,
    mask: u32,
    stable: bool,
}
impl Compositor {
    pub fn snapshot(&self) -> Snapshot {
        let mut mask = u32::from(self.eng.workspace()) << 24;
        for client in &self.clients {
            if let Some(i) = APPS
                .iter()
                .position(|a| Some(*a) == client.watch.command.as_deref())
            {
                if mask & (1 << i) == 0 && let Some(desk) = self.eng.client_workspace(client.id) {
                    mask |= 1 << i;
                    mask |= u32::from(desk) << (8 + 2*i);
                }
            }
        }
        Snapshot {
            uid: auth_uid(),
            previous: self.recovery.saved,
            mask,
            stable: self.launch_worker.is_none()
                && self.launch_queue.is_empty()
                && !self
                    .pending_apps
                    .iter()
                    .any(|(_, cmd)| APPS.contains(&cmd.as_str())),
        }
    }

    pub fn restore_placement(&mut self, id: yarixos_wm::ClientId, command: &str) {
        let Some(i) = APPS.iter().position(|a| *a == command) else { return };
        if self.recovery.pending & (1 << i) != 0 {
            self.recovery.pending &= !(1 << i);
            let desk = ((self.recovery.pending >> (8 + 2*i)) & 3) as u8;
            self.eng.place_client(id, desk);
            println!("compositor: restored {command} on workspace {}", desk + 1);
        }
    }

    pub fn restored(&mut self, mask: u32) {
        if self.recovery.saved.is_none() && self.recovery.pressure == 0 {
            if mask != 0 && self.clients.is_empty() && self.eng.workspace() == 0 {
                self.eng.show_workspace(((mask >> 24) & 3) as u8);
            }
            self.recovery.pending = mask & !255;
            for (i, &cmd) in APPS.iter().enumerate() {
                if mask & (1 << i) != 0
                    && !self
                        .clients
                        .iter()
                        .any(|c| c.watch.command.as_deref() == Some(cmd))
                    && !self.eng.apps().iter().all(|app| app.command != cmd)
                {
                    self.recovery.pending |= 1 << i;
                    println!("compositor: restoring {cmd}");
                    self.queue_launch(Some(String::from(cmd)), move || {
                        launch(
                            if cmd == "/bin/editor" {
                                "/bin/editor --recover"
                            } else {
                                cmd
                            },
                            Vec::new(),
                        )
                    });
                }
            }
        }
        self.recovery.saved = Some(mask);
    }
}

impl Snapshot {
    // Runs on the desktop directory worker. Never interpret a stored string as a command.
    pub fn sync(self) -> u32 {
        let path = alloc::format!("/data/AppSettings/session-{}.txt", self.uid);
        let Some(previous) = self.previous else {
            if yarixos_rt::sysinfo::cmdline().is_ok_and(|v| {
                v.split_whitespace()
                    .any(|s| matches!(s, "no-restore" | "data-ro" | "safe"))
            }) {
                return 0;
            }
            if !fs::metadata(&path).is_ok_and(|m| m.len() < 32) {
                return 0;
            }
            return fs::read_to_string(&path)
                .ok()
                .and_then(|s| {
                    if let Some(old) = s.strip_prefix("session1 ") {
                        return Some(old.trim().parse::<u32>().ok()? & 127);
                    }
                    let value = s.strip_prefix("session2 ")?.trim().parse::<u32>().ok()?;
                    (value & !0x033f_ff7f == 0).then_some(value)
                })
                .unwrap_or(0);
        };
        if previous == self.mask || !self.stable {
            return previous;
        }
        match fs::write_atomic(&path, alloc::format!("session2 {}\n", self.mask)) {
            Ok(()) => {
                println!("compositor: session saved mask={}", self.mask);
                self.mask
            }
            Err(e) => {
                println!("compositor: session save failed {e:?}");
                previous
            }
        }
    }
}
