//! Sample only at desktop refresh. No heartbeat traffic to idle applications.
use super::*;
use alloc::format;
use yarixos_rt::{abi, fs, thread};

#[derive(Default)]
pub struct Watch {
    pub process: Option<process::Process>,
    pub command: Option<String>,
    pending: Option<(u64, u64)>,
    previous: Option<u64>,
    increases: u8,
    sample_at: u64,
}

impl Watch {
    pub fn arm(&mut self, ch: &yarixos_rt::channel::Channel, now: u64) {
        if self.pending.is_none()
            && self.process.is_some()
            && let Ok(Some(token)) = ch.pending_token()
        {
            self.pending = Some((token, now));
        }
    }

    fn sample(&mut self, now: u64) {
        if now < self.sample_at {
            return;
        }
        self.sample_at = now + 10000;
        if let Some(info) = self.process.as_ref().and_then(|p| p.info().ok()) {
            let bytes = info.private_bytes;
            if self
                .previous
                .replace(bytes)
                .is_some_and(|old| bytes.saturating_sub(old) >= 1048576)
            {
                self.increases += 1;
                if self.increases == 4 {
                    println!(
                        "compositor: sustained memory growth pid={} private={} handles={} (possible leak)",
                        info.pid, bytes, info.handles
                    );
                    self.increases = 0;
                }
            } else {
                self.increases = 0;
            }
        }
    }
}

pub struct Prompt {
    pub worker: JoinHandle<i64>,
    target: Target,
}
enum Target {
    Stall(yarixos_wm::ClientId, u64, u64),
    Crash(Option<String>),
}

fn name(info: &abi::ProcInfo) -> String {
    let end = info
        .name
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(info.name.len());
    String::from_utf8_lossy(&info.name[..end])
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn dialog(mode: &str, name: &str, detail: &str) -> i64 {
    Command::new("/bin/appguard")
        .args([mode, name, detail])
        .spawn()
        .and_then(|p| p.wait())
        .unwrap_or_else(|e| {
            println!("appguard: {e:?}");
            0
        })
}

impl Compositor {
    pub fn check_clients(&mut self, now: u64) {
        for c in &mut self.clients {
            let w = &mut c.watch;
            w.sample(now);
            let Some((token, start)) = w.pending else {
                continue;
            };
            if now.saturating_sub(start) < 5000 {
                continue;
            }
            match c.ch.pending_token() {
                Ok(Some(current)) if current != token => w.pending = Some((current, now)),
                Ok(Some(_)) => {
                    if self.prompt.is_some() {
                        continue;
                    }
                    w.pending = None;
                    let Some(info) = w.process.as_ref().and_then(|p| p.info().ok()) else {
                        continue;
                    };
                    let app = name(&info);
                    if app.ends_with("appguard") {
                        continue;
                    }
                    println!("compositor: stalled pid={} app={}", c.pid, app);
                    if let Ok(worker) =
                        thread::spawn(move || dialog("stalled", &app, "is not responding."))
                    {
                        self.prompt = Some(Prompt {
                            worker,
                            target: Target::Stall(c.id, c.pid, token),
                        });
                    }
                }
                _ => w.pending = None,
            }
        }
        let mut i = 0;
        while i < self.pending_apps.len() {
            if matches!(self.pending_apps[i].0.try_wait(), Ok(None)) {
                i += 1;
                continue;
            }
            let (p, cmd) = self.pending_apps.swap_remove(i);
            self.report(p, Some(cmd), now);
        }
        let mut i = 0;
        while i < self.departed.len() {
            let (p, _, until) = &self.departed[i];
            if now < *until && matches!(p.try_wait(), Ok(None)) {
                i += 1;
                continue;
            }
            let (p, cmd, _) = self.departed.swap_remove(i);
            self.report(p, cmd, now);
        }
    }

    pub fn report(&mut self, p: process::Process, cmd: Option<String>, now: u64) {
        let Ok(Some(code)) = p.try_wait() else { return };
        let reason = match code {
            abi::EXIT_FAULT => "faulted",
            abi::EXIT_PANIC => "panicked",
            _ => return,
        };
        let Ok(info) = p.info() else { return };
        let app = name(&info);
        let pid = info.pid;
        let report = format!(
            "app={app} pid={pid} reason={reason} exit={code} observed_ms={now} start_ns={} cpu_ns={}\n",
            info.start_ns, info.cpu_ns
        );
        println!("compositor: crash {}", report);
        let mut cmd = cmd;
        if let Some(key) = cmd.as_ref() {
            let history = &mut self.recovery.crashes;
            history.retain(|(_, t)| now.saturating_sub(*t) < 60_000);
            if history.iter().filter(|(k, _)| k == key).count() >= 2 {
                println!("compositor: restart paused after repeated crashes pid={pid}");
                cmd = None;
            } else {
                if history.len() == 32 { history.pop_front(); }
                history.push_back((key.clone(), now));
            }
        }
        let show = self.prompt.is_none() && !app.ends_with("appguard");
        let mode = if cmd.is_some() { "restart" } else { "close" };
        match thread::spawn(move || {
            let path = format!("/data/log/crash-{}.txt", pid % 16);
            if let Err(e) = fs::write_atomic(&path, report.as_bytes()) {
                println!("compositor: crash report {path}: {e:?}");
            }
            if show {
                dialog(mode, &app, &format!("{reason} (PID {pid})."))
            } else {
                0
            }
        }) {
            Ok(worker) if show => {
                self.prompt = Some(Prompt {
                    worker,
                    target: Target::Crash(cmd),
                })
            }
            Err(e) => println!("compositor: report worker: {e:?}"),
            _ => {}
        }
    }

    pub fn finish_prompt(&mut self) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        match (prompt.worker.join(), prompt.target) {
            (Ok(70), Target::Stall(id, pid, token)) => {
                if let Some(c) = self.clients.iter().find(|c| c.id == id && c.pid == pid)
                    && c.ch.pending_token() == Ok(Some(token))
                    && let Some(p) = &c.watch.process
                {
                    println!("compositor: force close pid={pid} result={:?}", p.kill());
                }
            }
            (Ok(71), Target::Crash(Some(cmd))) => {
                let caps = self.grant(&cmd);
                self.queue_launch(Some(cmd.clone()), move || {
                    launch(if cmd == "/bin/editor" { "/bin/editor --recover" } else { &cmd }, caps)
                });
            }
            _ => {}
        }
    }
}
