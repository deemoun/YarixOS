//! Optional services run as ordinary sandboxed children. Init owns every handle.
//! Monotonic deadlines and channel notifications share the existing wait set.
use super::*;
use alloc::{collections::VecDeque, format, string::String};
use core::fmt::Write;
use yarixos_rt::{
    Error,
    abi::{WaitItem, sandbox::*},
    channel::Channel,
    fs, service,
    services::CONFIG,
};

const SEC: u64 = 1_000_000_000;
const STATE: &str = "/data/.services/policy";
const LOW: u64 = 16 << 20;
type R<T> = Result<T, &'static str>;
fn now() -> u64 {
    Instant::now().as_nanos()
}
fn cap(s: &str) -> Option<u32> {
    Some(match s {
        "read" => DATA,
        "write" => DATA | WRITE,
        "threads" => THREADS,
        "net" => NETWORK,
        "none" => 0,
        _ => return None,
    })
}
fn caps(bits: u32) -> String {
    let mut v = Vec::new();
    if bits & WRITE != 0 {
        v.push("write")
    } else if bits & DATA != 0 {
        v.push("read")
    }
    if bits & NETWORK != 0 {
        v.push("net")
    }
    if bits & THREADS != 0 {
        v.push("threads")
    }
    if v.is_empty() {
        "none".into()
    } else {
        v.join(",")
    }
}
struct Job {
    name: &'static str,
    parent: Option<usize>,
    restart: &'static str,
    interval: u64,
    timeout: u64,
    mib: u8,
    cpu: u8,
    ceiling: u32,
    grants: u32,
    command: Vec<&'static str>,
    enabled: bool,
    wanted: bool,
    state: &'static str,
    proc: Option<Process>,
    channel: Option<Channel>,
    due: u64,
    started: u64,
    sample: u64,
    rss: u64,
    peak: u64,
    rises: u8,
    retries: u8,
    runs: u64,
    last: String,
    stopping: Option<&'static str>,
}
impl Job {
    fn parse(row: &'static str, jobs: &[Self]) -> Option<Self> {
        let mut f = row.split_whitespace();
        let name = f.next()?;
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || jobs.iter().any(|j| j.name == name)
        {
            return None;
        }
        // Requiring dependencies to appear first makes cycles impossible.
        let parent = match f.next()? {
            "-" => None,
            s => Some(jobs.iter().position(|j| j.name == s && j.interval == 0)?),
        };
        let restart = f.next()?;
        if !matches!(restart, "failure" | "always" | "never") {
            return None;
        }
        let seconds = |s: &str| s.parse::<u32>().ok().map(|v| v as u64 * SEC);
        let interval = seconds(f.next()?)?;
        let timeout = seconds(f.next()?)?;
        let mib = f.next()?.parse().ok()?;
        let cpu = f.next()?.parse().ok()?;
        if mib == 0 || !(1..=100).contains(&cpu) {
            return None;
        }
        let ceiling = f.next()?.split(',').try_fold(0, |v, k| Some(v | cap(k)?))?;
        let command: Vec<_> = f.collect();
        if !command.first()?.starts_with("/bin/") || command[0].contains("..") {
            return None;
        }
        Some(Self {
            name,
            parent,
            restart,
            interval,
            timeout,
            mib,
            cpu,
            ceiling,
            command,
            grants: 0,
            enabled: false,
            wanted: false,
            state: "stopped",
            proc: None,
            channel: None,
            due: u64::MAX,
            started: 0,
            sample: u64::MAX,
            rss: 0,
            peak: 0,
            rises: 0,
            retries: 0,
            runs: 0,
            last: "-".into(),
            stopping: None,
        })
    }
    fn stop(&mut self, reason: &'static str) {
        if let Some(p) = &self.proc {
            if self.stopping.is_none()
                && matches!(reason, "stop" | "restart")
                && self
                    .channel
                    .as_ref()
                    .is_some_and(|c| c.write(b"stop", &mut Vec::new()).is_ok())
            {
                self.stopping = Some(reason);
                self.state = "stopping";
                self.sample = u64::MAX;
                self.due = now() + SEC;
                self.channel = None;
                return;
            }
            {
                let _ = p.kill();
                self.stopping = Some(reason);
                self.state = "stopping";
            }
        } else {
            self.state = "stopped"
        }
        self.due = u64::MAX;
        self.sample = u64::MAX;
        self.channel = None;
    }
    fn launch(&mut self, t: u64) -> R<()> {
        let scope = format!("/data/.services/{}", self.name);
        if self.grants & DATA != 0 {
            fs::create_dir_all(&scope).map_err(|_| "storage unavailable")?;
            fs::chmod(&scope, 0o700).map_err(|_| "cannot secure storage")?;
        }
        let bits = ENABLE | self.grants | ((self.mib as u32) << 8);
        let (server, child) = Channel::create().map_err(|_| "no channel")?;
        if self.name == "report"
            && let Ok(info) = sysinfo::system()
        {
            server
                .write(
                    format!("free_kib={}\n", info.free_ram / 1024).as_bytes(),
                    &mut Vec::new(),
                )
                .map_err(|_| "report unavailable")?;
        }
        let proc = Command::new(self.command[0])
            .args(self.command[1..].iter().copied())
            .name(self.name)
            .confined(bits, &scope, self.cpu, None)
            .env("YARIX_SERVICE_DIR", &scope)
            .handle(child.into_handle())
            .spawn()
            .map_err(|_| "launch failed")?;
        self.proc = Some(proc);
        self.channel = Some(server);
        self.runs += 1;
        self.state = if self.timeout == 0 || self.interval != 0 {
            "running"
        } else {
            "starting"
        };
        self.started = t;
        self.rss = 0;
        self.rises = 0;
        self.sample = t + 5 * SEC;
        self.due = if self.timeout == 0 {
            u64::MAX
        } else {
            t + self.timeout
        };
        Ok(())
    }
    fn finished(&mut self, t: u64, bad: bool) {
        self.proc = None;
        self.channel = None;
        self.sample = u64::MAX;
        self.due = u64::MAX;
        let reason = self.stopping.take();
        if reason == Some("watchdog") {
            self.last = "watchdog timeout".into()
        }
        if !self.wanted {
            self.state = "stopped";
            return;
        }
        if matches!(
            reason,
            Some("restart" | "dependency" | "permission" | "pressure")
        ) {
            self.due = if reason == Some("pressure") {
                t + 10 * SEC
            } else {
                t
            };
            self.state = "waiting";
            return;
        }
        let failed = bad || reason == Some("watchdog");
        if self.restart == "always" || failed && self.restart == "failure" {
            if t.saturating_sub(self.started) >= 60 * SEC {
                self.retries = 0;
            }
            if self.retries < 3 {
                self.due = t + (SEC << self.retries);
                self.retries += 1;
                self.state = "backoff";
                return;
            }
            self.state = "failed";
            self.wanted = false;
            return;
        }
        if self.interval != 0 {
            self.state = "scheduled";
            self.due = t + self.interval;
        } else {
            self.state = if failed { "failed" } else { "done" };
            self.wanted = false;
        }
    }
}
pub struct Supervisor {
    listener: service::Listener,
    clients: Vec<(Channel, u64)>,
    jobs: Vec<Job>,
    log: VecDeque<String>,
}
impl Supervisor {
    pub fn new() -> Option<Self> {
        let mut jobs = Vec::new();
        for row in CONFIG
            .lines()
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            if jobs.len() >= 8 {
                return None;
            }
            jobs.push(Job::parse(row, &jobs)?);
        }
        let mut s = Self {
            listener: service::register("services").ok()?,
            jobs,
            clients: Vec::new(),
            log: VecDeque::new(),
        };
        if fs::metadata(STATE).is_ok_and(|m| m.len() <= 4096)
            && let Ok(text) = fs::read_to_string(STATE)
        {
            for line in text.lines() {
                let mut it = line.split_whitespace();
                if let (Some(name), Some(on), Some(bits)) = (it.next(), it.next(), it.next())
                    && let Some(j) = s
                        .jobs
                        .iter_mut()
                        .find(|j| j.name == name && !name.ends_with("-test"))
                    && let Ok(bits) = bits.parse::<u32>()
                    && bits & !j.ceiling == 0
                    && (bits & WRITE == 0 || bits & DATA != 0)
                {
                    j.enabled = on == "1";
                    j.grants = bits;
                }
            }
        }
        for i in 0..s.jobs.len() {
            if s.jobs[i].enabled {
                s.start(i)
            }
        }
        s.tick();
        Some(s)
    }
    fn save(&self) -> R<()> {
        let mut text = String::new();
        for j in &self.jobs {
            let _ = writeln!(text, "{} {} {}", j.name, j.enabled as u8, j.grants);
        }
        fs::write_atomic(STATE, text).map_err(|_| "cannot save policy")
    }
    fn start(&mut self, i: usize) {
        if let Some(p) = self.jobs[i].parent {
            self.start(p)
        }
        let j = &mut self.jobs[i];
        if !j.wanted {
            j.wanted = true;
            j.retries = 0;
            if j.proc.is_some() {
                j.stopping = Some("restart");
                return;
            }
            j.due = 0;
            j.state = "waiting";
        }
    }
    pub fn note(&mut self, line: String) {
        if self.log.len() == 48 {
            self.log.pop_front();
        }
        self.log.push_back(format!("{}s {line}", now() / SEC));
    }
    fn tick(&mut self) {
        let t = now();
        for i in 0..self.jobs.len() {
            let ready = self.jobs[i]
                .parent
                .is_none_or(|p| self.jobs[p].state == "running");
            let j = &mut self.jobs[i];
            let old = j.state;
            if let Some(p) = &j.proc {
                if let Ok(Some(code)) = p.try_wait() {
                    j.last = format!(
                        "exit {code}{}",
                        match code {
                            152 => " CPU limit",
                            153 => " memory limit",
                            _ => "",
                        }
                    );
                    j.finished(t, code != 0);
                } else if j.stopping.is_some() {
                    if t >= j.due {
                        let _ = p.kill();
                        j.due = u64::MAX;
                    }
                } else if !ready {
                    j.stop("dependency")
                } else {
                    if let Some(c) = &j.channel {
                        let mut data = Vec::new();
                        for _ in 0..4 {
                            match c.read(&mut data, &mut Vec::new()) {
                                Ok(()) if data == b"alive" && j.interval == 0 => {
                                    j.state = "running";
                                    if j.timeout != 0 {
                                        j.due = t + j.timeout;
                                    }
                                }
                                Ok(()) => {}
                                Err(Error::SHOULD_WAIT) => break,
                                Err(_) => {
                                    j.channel = None;
                                    break;
                                }
                            }
                        }
                    }
                    if t >= j.sample {
                        j.sample = t + 5 * SEC;
                        if sysinfo::system().is_ok_and(|s| s.free_ram < LOW / 2) {
                            j.stop("pressure");
                            self.note(format!("{} paused for low memory", self.jobs[i].name));
                            continue;
                        }
                        if let Ok(v) = p.info() {
                            let rss = v.mem_bytes;
                            j.peak = j.peak.max(rss);
                            j.rises = if j.rss != 0 && rss >= j.rss + (1 << 20) {
                                j.rises.saturating_add(1)
                            } else {
                                0
                            };
                            j.rss = rss;
                        }
                    }
                    if t >= j.due {
                        j.stop("watchdog")
                    }
                }
            }
            if j.proc.is_none() && j.wanted && j.due <= t {
                if !ready {
                    j.state = "waiting";
                } else if sysinfo::system().is_ok_and(|s| s.free_ram < LOW) {
                    j.state = "low-memory";
                    j.due = t + 10 * SEC;
                } else if let Err(e) = j.launch(t) {
                    j.last = e.into();
                    j.started = t;
                    j.finished(t, true);
                }
            }
            if old != j.state {
                let msg = format!("{} {} ({})", j.name, j.state, j.last);
                self.note(msg);
            }
        }
    }
    fn command(&mut self, text: &str) -> R<String> {
        let args: Vec<_> = text.split_whitespace().collect();
        if args == ["log"] {
            return Ok(self.log.iter().cloned().collect::<Vec<_>>().join("\n"));
        }
        if args == ["list"] || matches!(&args[..], ["status", _]) {
            let mut out = String::new();
            for j in &self.jobs {
                if args.get(1).is_some_and(|n| *n != j.name) {
                    continue;
                }
                let pid = j.proc.as_ref().map_or(0, Process::pid);
                let _ = writeln!(
                    out,
                    "{}  {}  pid={}  boot={}  grants={}  runs={}  {}",
                    j.name,
                    j.state,
                    pid,
                    j.enabled,
                    caps(j.grants),
                    j.runs,
                    j.last
                );
                if args.len() == 2 {
                    let _ = writeln!(
                        out,
                        "After {}   Restart {}   Timer {}s   Watchdog {}s\nAllowed {}   CPU {}%   RAM {} MiB\nRSS {} KiB   Peak {} KiB   Retries {}{}",
                        j.parent.map_or("-", |p| self.jobs[p].name),
                        j.restart,
                        j.interval / SEC,
                        j.timeout / SEC,
                        caps(j.ceiling),
                        j.cpu,
                        j.mib,
                        j.rss / 1024,
                        j.peak / 1024,
                        j.retries,
                        if j.rises >= 3 {
                            "   sustained growth"
                        } else {
                            ""
                        }
                    );
                }
            }
            if out.is_empty() {
                return Err("unknown service");
            }
            return Ok(out);
        }
        let name = *args.get(1).ok_or("missing service")?;
        let i = self
            .jobs
            .iter()
            .position(|j| j.name == name)
            .ok_or("unknown service")?;
        match &args[..] {
            ["start", _] => self.start(i),
            ["restart", _] => {
                self.jobs[i].stop("restart");
                self.jobs[i].wanted = false;
                self.start(i);
            }
            ["stop", _] => {
                if self.jobs.iter().any(|j| j.wanted && j.parent == Some(i)) {
                    return Err("stop dependent first");
                }
                let j = &mut self.jobs[i];
                j.wanted = false;
                j.stop("stop");
            }
            ["enable" | "disable", _] if !name.ends_with("-test") => {
                let old = self.jobs[i].enabled;
                self.jobs[i].enabled = args[0] == "enable";
                if let Err(e) = self.save() {
                    self.jobs[i].enabled = old;
                    return Err(e);
                }
            }
            ["permit", _, right, value @ ("on" | "off")] => {
                let bits = cap(right).filter(|b| *b != 0).ok_or("invalid permission")?;
                let j = &mut self.jobs[i];
                let old = j.grants;
                if bits & !j.ceiling != 0 {
                    return Err("outside manifest");
                }
                if *value == "on" {
                    j.grants |= bits
                } else {
                    j.grants &= !match *right {
                        "read" => DATA | WRITE,
                        "write" => WRITE,
                        _ => bits,
                    }
                }
                if old == j.grants {
                    return Ok(format!("{} unchanged", name));
                }
                if let Err(e) = self.save() {
                    self.jobs[i].grants = old;
                    return Err(e);
                }
                if self.jobs[i].proc.is_some() {
                    self.jobs[i].stop("permission")
                }
            }
            _ => return Err("invalid service operation"),
        }
        self.note(text.into());
        self.tick();
        Ok(format!("{} {}", name, self.jobs[i].state))
    }
    pub fn watch(&self, items: &mut Vec<WaitItem>) -> Option<Instant> {
        items.push(wait_item(&self.listener, signals::READABLE));
        let mut deadline = u64::MAX;
        for (c, d) in &self.clients {
            items.push(wait_item(c, signals::READABLE | signals::PEER_CLOSED));
            deadline = deadline.min(*d);
        }
        for j in &self.jobs {
            if let Some(p) = &j.proc {
                items.push(wait_item(p, signals::TERMINATED));
            }
            if let Some(c) = &j.channel {
                items.push(wait_item(c, signals::READABLE | signals::PEER_CLOSED));
            }
            if j.proc.is_some()
                || j.wanted && j.parent.is_none_or(|p| self.jobs[p].state == "running")
            {
                deadline = deadline.min(j.due).min(j.sample);
            }
        }
        (deadline != u64::MAX).then(|| Instant::from_nanos(deadline))
    }
    pub fn poll(&mut self) {
        self.tick();
        for _ in 0..4 {
            let Ok((ch, _)) = self.listener.try_accept() else {
                break;
            };
            if self.clients.len() < 4 {
                self.clients.push((ch, now() + SEC));
            }
        }
        for i in (0..self.clients.len()).rev() {
            let mut data = Vec::new();
            match self.clients[i].0.read(&mut data, &mut Vec::new()) {
                Err(Error::SHOULD_WAIT) if self.clients[i].1 > now() => continue,
                Ok(()) if data.len() <= 128 => {
                    let result = self
                        .command(core::str::from_utf8(&data).unwrap_or(""))
                        .unwrap_or_else(|e| format!("! {e}"));
                    let _ = self.clients[i].0.write(result.as_bytes(), &mut Vec::new());
                }
                _ => {}
            }
            self.clients.swap_remove(i);
        }
    }
}
