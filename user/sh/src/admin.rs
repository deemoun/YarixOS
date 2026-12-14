use crate::Shell;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use yarixos_rt::{abi::identity::*, fs, sysinfo, time::Duration};
impl Shell {
    pub fn admin(&mut self, cmd: &str, args: &[&str]) {
        match cmd {
            "coredump" => {
                let [path] = args else {
                    return err!(self, "usage: coredump NEWFILE\n");
                };
                let mut buf = [0u8; 532];
                let Ok(len) = fs::raw::identity(CORE, buf.as_mut_ptr() as _, buf.len() as _) else {
                    return err!(self, "no accessible fault record\n");
                };
                let Ok(mask) = fs::raw::identity(MASK, 0o077, 0) else {
                    return err!(self, "cannot set private mode\n");
                };
                let file = fs::File::create_new(&self.abs(path));
                let _ = fs::raw::identity(MASK, mask, 0);
                match file.and_then(|f| {
                    f.write_all(&buf[..len as usize])?;
                    f.sync_all()
                }) {
                    Ok(()) => out!(self, "saved register core to {}\n", path),
                    Err(e) => err!(self, "coredump: {}\n", e),
                }
            }
            "ulimit" => {
                let n = match args {
                    [] | ["-n"] => KEEP,
                    ["-n", v] => v.parse().unwrap_or(0),
                    _ => 0,
                };
                match fs::raw::identity(NOFILE, n, 0) {
                    Ok(old) if n == KEEP => out!(self, "{}\n", old),
                    Ok(_) => {}
                    Err(_) => err!(self, "ulimit: use -n to lower the handle limit (minimum 4)\n"),
                }
            }
            "crashes" => {
                let Ok((_, data)) = sysinfo::event_log() else {
                    return err!(self, "event log unavailable\n");
                };
                for line in String::from_utf8_lossy(&data).lines().filter(|s| {
                    ["killed:", "fault", "panic", "exception", "crash"]
                        .iter()
                        .any(|v| s.contains(v))
                }) {
                    out!(self, "{}\n", line)
                }
            }
            "pgrep" | "killall" => {
                let [name] = args else {
                    return err!(self, "{}: specify an exact process name\n", cmd);
                };
                let me = fs::raw::identity(PID, 0, 0).unwrap_or(0);
                let mut count = 0;
                for p in sysinfo::processes().unwrap_or_default() {
                    if sysinfo::name_str(&p.name) != *name || p.pid == me {
                        continue;
                    }
                    if cmd == "pgrep" {
                        out!(self, "{}\n", p.pid)
                    } else if p.pid > 1 {
                        self.kill(Some(&p.pid.to_string()))
                    } else {
                        continue;
                    }
                    count += 1;
                }
                if count == 0 {
                    self.builtin_status = Some(1)
                }
            }
            "pstree" => {
                let mut rows = sysinfo::processes().unwrap_or_default();
                rows.sort_by_key(|p| p.pid);
                let mut pending = Vec::new();
                while !rows.is_empty() {
                    let (pid, depth) = pending.pop().unwrap_or_else(|| {
                        (
                            rows.iter()
                                .find(|r| !rows.iter().any(|p| p.pid == r.parent))
                                .unwrap_or(&rows[0])
                                .pid,
                            0usize,
                        )
                    });
                    let Some(i) = rows.iter().position(|p| p.pid == pid) else {
                        continue;
                    };
                    let p = rows.remove(i);
                    out!(
                        self,
                        "{}{} ({})\n",
                        "  ".repeat(depth.min(24)),
                        sysinfo::name_str(&p.name),
                        pid
                    );
                    pending.extend(
                        rows.iter()
                            .rev()
                            .filter(|c| c.parent == pid)
                            .map(|c| (c.pid, depth + 1)),
                    );
                }
            }
            "top" | "ytop" => {
                let frames = match args {
                    [] => 1,
                    ["-n", v] => v.parse::<usize>().unwrap_or(0),
                    _ => 0,
                };
                if frames == 0 {
                    return err!(self, "usage: {} [-n samples]\n", cmd);
                }
                let mut prev = sysinfo::processes().unwrap_or_default();
                for frame in 0..frames {
                    let Ok(start) = sysinfo::system() else { return };
                    if !self.sleep_for(Duration::from_millis(if frame == 0 { 150 } else { 1000 })) {
                        break;
                    }
                    let Ok(end) = sysinfo::system() else { return };
                    let elapsed = end.uptime_ns.saturating_sub(start.uptime_ns).max(1);
                    let mut rows = sysinfo::processes().unwrap_or_default();
                    let percent = |p: &yarixos_rt::abi::ProcInfo| {
                        prev.iter()
                            .find(|v| v.pid == p.pid)
                            .map_or(0, |v| p.cpu_ns.saturating_sub(v.cpu_ns).saturating_mul(100) / elapsed)
                    };
                    rows.sort_by_key(|p| core::cmp::Reverse(percent(p)));
                    out!(
                        self,
                        "{} tasks   {} CPUs   Memory {} / {} MiB\n  PID  PPID  CPU%    PSS KiB  NAME\n",
                        rows.len(),
                        end.cpu_count,
                        end.total_ram.saturating_sub(end.free_ram) >> 20,
                        end.total_ram >> 20
                    );
                    for p in &rows {
                        let pct = percent(p);
                        let bar = if cmd == "ytop" {
                            format!(" [{}]", "#".repeat((pct / 5).min(20) as usize))
                        } else {
                            String::new()
                        };
                        out!(
                            self,
                            "{:>5} {:>5} {:>5} {:>10}  {}{}\n",
                            p.pid,
                            p.parent,
                            pct,
                            p.pss_bytes / 1024,
                            sysinfo::name_str(&p.name),
                            bar
                        );
                    }
                    self.flush_out();
                    prev = rows;
                }
            }
            _ => {
                let mut fields: Vec<_> = args.iter().map(|s| s.to_string()).collect();
                if matches!(cmd, "getfacl" | "setfacl" | "getfattr" | "setfattr") {
                    if let Some(path) = fields.last_mut() {
                        *path = self.abs(path)
                    }
                }
                if fields.iter().any(|s| s.contains(char::is_whitespace)) {
                    return err!(self, "{}: whitespace is unsupported\n", cmd);
                }
                match fs::raw::snapshot(&format!("accounts {cmd} {}", fields.join(" "))) {
                    Ok(v) => out!(self, "{}", String::from_utf8_lossy(&v)),
                    Err(e) => err!(self, "{}: {}\n", cmd, crate::files::msg(e)),
                }
            }
        }
    }
}
