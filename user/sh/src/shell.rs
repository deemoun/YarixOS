//! The shell's state, its entry point (mode selection) and the process builtins (`ps`,
//! `threads`, `mem`, `jobs`, `kill`, `poweroff`, `reboot`).

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use sh::syntax::{self, Function};
use yarixos_rt::abi::{obj, state};
use yarixos_rt::io::Stream;
use yarixos_rt::process::{self, Process};
use yarixos_rt::tty::Control;
use yarixos_rt::{Error, Handle, fs, sysinfo};

use crate::exec::Flow;
use crate::input::In;
use crate::out::{Out, Sink};
use crate::vars::{Var, Vars};
use crate::{files, term};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Prompt and line editor.
    Interactive,
    /// `-c` or a script.
    Script,
    /// `--builtin`: one builtin as a pipeline stage or background job.
    Stage,
}

/// A background job: the processes of one pipeline.
pub struct Job {
    /// The last command's pid (what `kill`, `wait` and the messages use).
    pub pid: u64,
    pub name: String,
    pub procs: Vec<yarixos_rt::session::Child>,
}

impl Job {
    fn stopped(&self) -> bool {
        use yarixos_rt::{handle::AsHandle, abi::signals};
        self.procs.iter().any(|p| p.process().as_handle().signals()
            .is_ok_and(|bits| bits & signals::STOPPED != 0))
    }

    pub fn signal(&self, number: u64) {
        use yarixos_rt::abi::identity::{GETPGID, SIGNAL};
        let own = fs::raw::identity(GETPGID, 0, 0).ok();
        let mut sent = None;
        for child in &self.procs {
            let pid = child.process().pid();
            // Interactive pipelines share a group. Script children may
            // share the shell's own group and must be signalled individually.
            if let (Some(shell), Ok(group)) = (own, fs::raw::identity(GETPGID, pid, 0))
                && group != shell && group != 0
            {
                if sent != Some(group) {
                    let _ = fs::raw::identity(SIGNAL, (1 << 63) | group, number);
                    sent = Some(group);
                }
            } else {
                let _ = fs::raw::identity(SIGNAL, pid, number);
            }
        }
    }
}

pub type Funcs = Rc<BTreeMap<String, Rc<Function>>>;

/// Deepest nesting of function calls, command substitutions and `.` (each also needs room
/// on the stack: see [`STACK_MAX`]).
pub const NEST_MAX: u32 = 200;
/// Stack the shell lets nesting use (of the 1 MiB main stack): past it, the same error as
/// [`NEST_MAX`] (debug builds have large frames).
pub const STACK_MAX: usize = 640 * 1024;
/// Largest script file.
pub const SCRIPT_MAX: usize = syntax::TEXT_MAX;

pub struct Shell {
    /// The shell's own input, and bytes read from it but not consumed yet.
    pub input: Stream,
    pub pending: Vec<u8>,
    /// Redirected inputs of the commands running in the shell, innermost last.
    pub inputs: Vec<In>,
    /// The output of what runs in the shell (stream 1)...
    pub out: Out,
    /// ...and its error stream (2): `None` while it is the output (see [`crate::out`]).
    pub err: Option<Out>,
    /// Command substitutions being collected, innermost last.
    pub sinks: Vec<Sink>,
    pub root: Option<Handle>,
    services: Option<Handle>,
    pub jobs: Vec<Job>,
    // Keep exit statuses after notifying the prompt, without retaining handles.
    pub completed: Vec<(u64, i32)>,
    /// `$!`.
    pub last_job: Option<u64>,
    pub term: term::Term,
    pub mode: Mode,
    pub vars: Vars,
    pub funcs: Funcs,
    /// `$?`.
    pub status: i32,
    /// `$0` then the positional parameters `$1`...: this shell's own (never inherited).
    pub params: Vec<String>,
    /// The running builtin printed an error (its status is 1)...
    pub failed: bool,
    /// ...unless it set its status itself.
    pub builtin_status: Option<i32>,
    /// Ctrl-C (or the terminal hanging up): everything running is abandoned up to the prompt
    /// (a script ends).
    pub interrupted: bool,
    /// A `^C` waits for the shell's own output to be the output again.
    pub caret: bool,
    /// `$TMPDIR`'s default directory was created (on its first read).
    pub tmp_made: bool,
    /// The defaults (`PWD`, `HOME`, `SHELL`, `USER`, `TMPDIR`: bits in [`default_bit`] order)
    /// that `unset` removed: they then stay unset until assigned.
    pub gone: u8,
    /// The running builtin's output is redirected (no colours).
    pub redirected: bool,
    /// `set -e`, `set -x`, `set -u`, `set -o pipefail`.
    pub errexit: bool,
    pub xtrace: bool,
    pub nounset: bool,
    pub pipefail: bool,
    /// `$RANDOM`'s generator (0: not seeded yet), and the text of the last special variable
    /// read (`$RANDOM`, `$LINENO`).
    pub rng: u64,
    pub special: String,
    /// Inside a condition (`if`, `while`, `until`, `!`, the left of `&&`/`||`): `set -e`
    /// does not apply.
    pub quiet: u32,
    /// Loops around the running command (in this function or substitution).
    pub loops: u32,
    /// Function calls, substitutions and `.` files being run.
    pub depth: u32,
    /// `return` is allowed (in a function or a `.` file).
    pub returnable: u32,
    /// Per function call: the variables `local` (and prefix assignments) replaced.
    pub frames: Vec<Vec<(String, Option<Var>)>>,
    /// Per command substitution: the working directory before a `cd` in it.
    pub cwd_saves: Vec<Option<String>>,
    /// The status of the last command substitution (an assignment-only command's status).
    pub subst_status: Option<i32>,
    /// Errors say `<name>: line N:` (a script, multi-line `-c` text, a `.` file).
    pub name: Option<String>,
    pub line: u32,
    /// Counts commands, to look for Ctrl-C every so often.
    pub tick: u32,
    /// The stack pointer at start.
    pub stack_base: usize,
}

/// The bit of a variable that has a default in [`Shell::gone`] (0: none).
pub fn default_bit(name: &str) -> u8 {
    match name {
        "PWD" => 1,
        "HOME" => 2,
        "SHELL" => 4,
        "USER" => 8,
        "TMPDIR" => 16,
        "PATH" => 32,
        _ => 0,
    }
}

/// `$TMPDIR` unless set; also `mktemp`'s directory.
pub const TMPDIR: &str = "/data/tmp";

/// `$HOME` unless set: where the shell starts and `cd` without arguments goes.
pub fn home() -> &'static str {
    if fs::metadata("/data").is_ok_and(|m| m.is_dir()) {
        "/data"
    } else {
        "/"
    }
}

/// An address on the current stack.
#[inline(always)]
pub fn stack_here() -> usize {
    let x = 0u8;
    core::hint::black_box(&x) as *const u8 as usize
}

pub fn main() -> i32 {
    let stack_base = stack_here();
    let (Some(i), Some(o)) = (
        process::take_startup_handle(0),
        process::take_startup_handle(1),
    ) else {
        yarixos_rt::println!("sh: needs input and output handles");
        return 2;
    };
    let (Ok(input), Ok(out)) = (Stream::new(i), Stream::new(o)) else {
        return 2;
    };
    let root = process::take_startup_handle_of_type(obj::RESOURCE);
    let args: Vec<&str> = process::args().skip(1).collect();
    let services = yarixos_rt::initctl::take_startup();
    let ctl = Control::from_startup();
    let on_console = input
        .handle()
        .info()
        .is_ok_and(|i| i.obj_type == obj::CONSOLE);
    if args.is_empty() && ctl.is_none() && on_console {
        return crate::console::relay(input, out, root, services);
    }
    let mode = match args.first() {
        None => Mode::Interactive,
        Some(&"--direct-console") if on_console && args.len() == 1 => Mode::Interactive,
        Some(&"--builtin") => Mode::Stage,
        Some(_) => Mode::Script,
    };
    let mut sh = Shell {
        input,
        pending: Vec::new(),
        inputs: Vec::new(),
        out: {
            let mut o = Out::stream(out);
            o.own = true;
            o
        },
        // The error stream the parent declared (a pipeline stage's, inside `$(...)`, `2>f`),
        // else the output's.
        err: process::take_stderr()
            .and_then(|h| Stream::new(h).ok())
            .map(|s| {
                let mut o = Out::stream(s);
                o.own = true;
                o
            }),
        sinks: Vec::new(),
        root,
        services,
        jobs: Vec::new(),
        completed: Vec::new(),
        last_job: None,
        term: term::Term::new(ctl, mode, on_console),
        mode,
        vars: Vars::from_env(),
        funcs: Rc::new(BTreeMap::new()),
        status: 0,
        params: alloc::vec![String::from("sh")],
        failed: false,
        builtin_status: None,
        interrupted: false,
        caret: false,
        tmp_made: false,
        gone: 0,
        redirected: false,
        errexit: false,
        xtrace: false,
        nounset: false,
        pipefail: false,
        rng: 0,
        special: String::new(),
        quiet: 0,
        loops: 0,
        depth: 0,
        returnable: 0,
        frames: Vec::new(),
        cwd_saves: Vec::new(),
        subst_status: None,
        name: None,
        line: 0,
        tick: 0,
        stack_base,
    };
    let code = match (mode, args.as_slice()) {
        (Mode::Stage, [_, w @ ..]) if !w.is_empty() => sh.stage(w),
        // POSIX: after the commands, `$0` and then `$1`...
        (Mode::Script, ["-c", text, rest @ ..]) => {
            // Text of several lines (a script given as an argument): errors say where.
            if text.trim_end_matches('\n').contains('\n') {
                sh.name = Some(String::from(rest.first().copied().unwrap_or("sh")));
            }
            sh.script(text, rest)
        }
        (Mode::Script, [path, ..]) if !path.starts_with('-') => match read_script(path) {
            Ok(text) => {
                sh.name = Some(String::from(*path));
                sh.script(&text, &args)
            }
            Err((code, m)) => {
                eout!(sh, "sh: {}: {}\n", path, m);
                code
            }
        },
        (Mode::Interactive, _) => sh.interactive(),
        _ => {
            eout!(
                sh,
                "usage: sh [-c commands [name [args]] | script [args]]\n"
            );
            2
        }
    };
    sh.flush_out();
    code
}

/// A script file's text, or why not with the status it means: 127 not found, else 126 (cannot
/// execute: a directory, too large, unreadable, not text).
pub fn read_script(path: &str) -> Result<String, (i32, &'static str)> {
    read_checked(path, None)
}

fn read_checked(path: &str, owner: Option<u32>) -> Result<String, (i32, &'static str)> {
    // The shell's own `/dev/null` (no such file in the system): empty.
    if path == crate::exec::DEV_NULL {
        return Ok(String::new());
    }
    let cannot = |e: yarixos_rt::Error| {
        (
            if e == yarixos_rt::Error::NOT_FOUND {
                127
            } else {
                126
            },
            files::msg(e),
        )
    };
    let f = fs::File::open(path).map_err(cannot)?;
    let m = f.metadata().map_err(cannot)?;
    // Check the open handle, not a separate path lookup before execution.
    if let Some(uid) = owner
        && (!m.is_file() || m.uid != uid || m.mode & 0o022 != 0)
    {
        return Err((126, "unsafe startup file owner or permissions"));
    }
    if m.is_dir() {
        return Err((126, "is a directory"));
    }
    if m.size as usize > SCRIPT_MAX {
        return Err((126, "script larger than 1 MiB"));
    }
    let mut buf = alloc::vec![0u8; m.size as usize];
    let mut at = 0;
    while at < buf.len() {
        match f.read(&mut buf[at..]) {
            Ok(0) => break,
            Ok(n) => at += n,
            Err(e) => return Err(cannot(e)),
        }
    }
    buf.truncate(at);
    String::from_utf8(buf).map_err(|_| (126, "not text (UTF-8)"))
}

impl Shell {
    fn interactive(&mut self) -> i32 {
        let uid = fs::raw::identity(yarixos_rt::abi::identity::UID, 0, 0).ok();
        let dir = String::from(self.vars.get("HOME").unwrap_or_else(|| home()));
        for name in ["/etc/profile", ".profile", ".shrc"] {
            let (path, owner) = if name.starts_with('/') {
                (String::from(name), None)
            } else {
                let Some(id) = uid else { continue };
                if !dir.starts_with('/') { continue; }
                (fs::path::join(&dir, name), Some(id as u32))
            };
            match read_checked(&path, owner) {
                Ok(text) => {
                    if let Flow::Exit(code) = self.run_text(&text) {
                        return code;
                    }
                }
                Err((127, _)) => {}
                Err((_, why)) => eout!(self, "sh: {}: {}\n", path, why),
            }
        }
        // (A terminal window starts on a clean line.)
        let nl = if self.term.color { "" } else { "\n" };
        out!(self, "{}YarixOS shell. Type 'help'.\n", nl);
        loop {
            self.reap(true);
            let Some(text) = self.read_command() else {
                return 0;
            };
            if let Flow::Exit(code) = self.run_text(&text) {
                return code;
            }
        }
    }

    /// Runs `text` with `$0` = `params[0]` (else `sh`) and the positional parameters after it.
    fn script(&mut self, text: &str, params: &[&str]) -> i32 {
        if !params.is_empty() {
            self.params = params.iter().map(|a| String::from(*a)).collect();
        }
        match self.run_text(text) {
            Flow::Exit(code) => code,
            _ => self.status,
        }
    }

    /// `sh --builtin name args...`.
    fn stage(&mut self, w: &[&str]) -> i32 {
        let code = match self.builtin(w) {
            Flow::Exit(c) => c,
            _ => self.status,
        };
        self.flush_out();
        code
    }

    /// Process and system builtins; `false` if `cmd` is not one.
    pub fn proc_builtin(&mut self, cmd: &str, args: &[&str]) -> bool {
        match cmd {
            "svc" => self.services(args),
            "ps" => self.ps(),
            "threads" => self.threads(),
            "mem" => self.mem(),
            "fg" | "bg" => {
                self.reap(false);
                let index = match args {
                    [] => self.jobs.len().checked_sub(1),
                    [id] => self.jobs.iter().position(|j| Some(j.pid) == id.trim_start_matches('%').parse().ok()),
                    _ => None,
                };
                if let Some(i) = index {
                    let job = self.jobs.remove(i);
                    if job.stopped() { job.signal(18); }
                    if cmd == "bg" {
                        self.jobs.push(job);
                    } else {
                        let mut kids: Vec<_> = job.procs.into_iter().map(Some).collect();
                        let mut codes = alloc::vec![None; kids.len()];
                        self.wait_children(&mut kids, &mut codes);
                        self.builtin_status = codes.last().copied().flatten().map(crate::exec::status_of);
                    }
                } else {
                    err!(self, "no such job\n");
                }
            }
            "jobs" => {
                self.reap(false);
                let mut s = String::new();
                for j in &self.jobs {
                    s.push_str(&alloc::format!("{:>5} {} {}\n", j.pid, if j.stopped() { "Stopped" } else { "Running" }, j.name));
                }
                self.out.push(s.as_bytes());
            }
            "kill" => match args {
                ["-l"] => out!(self, "HUP INT KILL TERM STOP CONT\n"),
                [sig, pid] => {
                    use yarixos_rt::abi::identity::SIGNAL;
                    let n = match *sig {
                        "-0" => 0,
                        "-HUP" | "-1" => 1,
                        "-INT" | "-2" => 2,
                        "-KILL" | "-9" => 9,
                        "-TERM" | "-15" => 15,
                        "-CONT" | "-18" => 18,
                        "-STOP" | "-19" => 19,
                        _ => 99,
                    };
                    match pid.parse().ok().and_then(|v| fs::raw::identity(SIGNAL, v, n).ok()) {
                        Some(_) => {}
                        None => err!(self, "kill: invalid signal, permission denied or process missing\n"),
                    }
                }
                [pid] => self.kill(Some(pid)),
                _ => err!(self, "usage: kill [-SIGNAL] PID\n"),
            },
            "mic-test" => {
                if !args.is_empty() || self.root.is_none() {
                    err!(self, "mic-test requires a privileged shell and no arguments\n");
                    return true;
                }
                let mut pcm = alloc::vec![0u8; 19200];
                match yarixos_rt::sys::audio_capture(self.root.as_ref().unwrap().raw(), pcm.as_mut_slice().try_into().unwrap()) {
                    Ok(()) => {
                        let peak = pcm.chunks_exact(2).map(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs()).max().unwrap_or(0);
                        out!(self, "Mic capture complete: 4800 frames, peak {}\n", peak);
                    }
                    Err(e) => err!(self, "mic-test: {}\n", e),
                }
            }
            "poweroff" | "shutdown" | "reboot" => {
                if !args.is_empty() && !(cmd == "shutdown" && args == ["now"]) {
                    err!(self, "{}: unexpected arguments\n", cmd);
                    return true;
                }
                if self.root.is_none() {
                    err!(self, "{}: not permitted\n", cmd);
                    return true;
                }
                out!(self, "{}...\n", cmd);
                // Say it before the machine goes.
                self.flush_out();
                if let Some(r) = &self.root {
                    if let Err(e) = sysinfo::poweroff(r, cmd == "reboot") {
                        err!(self, "{}: {}\n", cmd, e);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn services(&mut self, args: &[&str]) {
        use yarixos_rt::initctl::Client;
        use yarixos_rt::time::{Duration, Instant};
        if args == ["crash"] {
            out!(self, "{}\n", yarixos_rt::services::crash_report());
            return;
        }
        let list=matches!(args, [] | ["list"] | ["status","all"]);
        if list || args==["log"] || args.get(1).is_some_and(|n|yarixos_rt::services::names().any(|name|name==*n)) {
            let command=if list {String::from("list")} else {args.join(" ")};
            match yarixos_rt::services::request(&command) {
                Ok(text)=>out!(self,"{}\n",text),
                Err(e)=>err!(self,"svc: {}\n",e),
            }
            if !list || (self.services.is_none() && args!=["status","all"]) {return;}
        }
        if let ["log", service @ ("sshd" | "init" | "compositor")] = args {
            match sysinfo::event_log() {
                Ok((_, log)) => {
                    for line in String::from_utf8_lossy(&log).lines().filter(|s| s.contains(service)) {
                        out!(self, "{}\n", line)
                    }
                }
                Err(e) => err!(self, "svc: {}\n", e),
            }
            return;
        }
        if matches!(args, ["status", "compositor"] | ["status", "all"]) {
            for p in sysinfo::processes().unwrap_or_default() {
                let name = sysinfo::name_str(&p.name);
                if name == "compositor"
                    || args[1] == "all" && matches!(name, "init" | "sshd" | "dbus-daemon" | "desktop-services")
                {
                    out!(
                        self,
                        "{}  {}  pid={}  memory={} KiB\n",
                        name,
                        state_name(p.state),
                        p.pid,
                        p.pss_bytes / 1024
                    );
                }
            }
            return;
        }
        let op = match args {
            ["reload", "sshd"] => "restart",
            [] | ["list"] | ["status"] | ["status", "sshd"] => "status",
            ["status", "init"] => "init",
            [op @ ("start" | "stop" | "restart"), "sshd"] => *op,
            _ => {
                err!(
                    self,
                    "usage: svc list | status NAME | start|stop|restart|enable|disable NAME | permit NAME CAP on|off | log | crash\n"
                );
                return;
            }
        };
        let Some(cap) = self.services.as_ref() else {
            err!(self, "svc: service control unavailable in this shell\n");
            return;
        };
        let result = Client::connect(cap).and_then(|client| {
            let state = client.next(Some(Instant::after(Duration::from_secs(3))))?;
            match op {
                "init" => {
                    out!(self, "init  Running  service manager responding\n");
                    return Ok(());
                }
                "start" => client.start_sshd()?,
                "stop" => client.stop_sshd()?,
                "restart" => client.restart_sshd()?,
                _ => {
                    out!(
                        self,
                        "sshd  {:?}  port={}  connections={}  restarts={}\n",
                        state.phase,
                        state.port,
                        state.conns,
                        state.restarts
                    );
                    if state.phase == yarixos_rt::initctl::Phase::Failed {
                        use yarixos_rt::initctl::reason;
                        let why = match state.reason {
                            reason::NO_ENTROPY => "no entropy source",
                            reason::PORT_IN_USE => "port in use",
                            reason::CONF_LINE => "invalid configuration line",
                            reason::CONF_UNREADABLE => "configuration unreadable",
                            reason::BOOT_ARG => "invalid boot argument",
                            reason::HOST_KEY_WRITE => "cannot save host key",
                            reason::HOST_KEY_UNREADABLE => "cannot read host key",
                            reason::HOST_KEY_CORRUPT => "invalid host key",
                            reason::LISTEN_FAILED => "cannot listen",
                            _ => "service refused startup",
                        };
                        out!(
                            self,
                            "  {} (detail {}, exit {})\n",
                            why,
                            state.reason_arg,
                            state.exit_code
                        );
                    }
                    return Ok(());
                }
            }
            out!(self, "sshd: {} requested\n", op);
            Ok(())
        });
        if let Err(e) = result {
            err!(self, "svc: {}\n", e);
        }
    }

    fn ps(&mut self) {
        let Ok(ps) = sysinfo::processes() else { return };
        // MEM: private memory plus a share of shared buffers (as the System Monitor shows
        // it; the column adds up); SHR: pages also mapped elsewhere.
        out!(
            self,
            "  PID  PPID STATE    THR  CPU(ms)   MEM(K)   SHR(K) NAME\n"
        );
        for p in ps {
            out!(
                self,
                "{:>5} {:>5} {:<8} {:>3} {:>8} {:>8} {:>8} {}\n",
                p.pid,
                p.parent,
                state_name(p.state),
                p.threads,
                p.cpu_ns / 1_000_000,
                p.pss_bytes / 1024,
                p.shared_bytes / 1024,
                sysinfo::name_str(&p.name)
            );
        }
    }

    fn threads(&mut self) {
        let Ok(ts) = sysinfo::threads() else { return };
        out!(self, "  TID   PID CPU STATE    CPU(ms) NAME\n");
        for t in ts {
            out!(
                self,
                "{:>5} {:>5} {:>3} {:<8} {:>7} {}\n",
                t.tid,
                t.pid,
                t.cpu,
                state_name(t.state),
                t.cpu_ns / 1_000_000,
                sysinfo::name_str(&t.name)
            );
        }
    }

    fn mem(&mut self) {
        let Ok(s) = sysinfo::system() else { return };
        let apps: u64 = sysinfo::processes()
            .map(|ps| ps.iter().map(|p| p.pss_bytes).sum())
            .unwrap_or(0);
        let up = s.uptime_ns / 1_000_000;
        out!(
            self,
            "uptime {}.{:03} s, {} CPUs, {} processes, {} threads\n\
             memory: {} KiB total, {} KiB free, apps {} KiB, kernel heap {} KiB\n",
            up / 1000,
            up % 1000,
            s.cpu_count,
            s.process_count,
            s.thread_count,
            s.total_ram / 1024,
            s.free_ram / 1024,
            apps / 1024,
            s.kernel_heap / 1024
        );
        for c in 0..s.cpu_count as usize {
            let idle = s.idle_ns[c.min(7)];
            let busy = s.uptime_ns.saturating_sub(idle);
            out!(
                self,
                "cpu{}: {}% busy since boot\n",
                c,
                busy * 100 / s.uptime_ns.max(1)
            );
        }
    }

    pub(crate) fn kill(&mut self, arg: Option<&str>) {
        let Some(pid) = arg.and_then(|a| a.parse::<u64>().ok()) else {
            return err!(self, "usage: kill <pid>\n");
        };
        match self.jobs.iter().position(|j| j.pid == pid) {
            Some(i) => {
                let j = self.jobs.remove(i);
                for p in &j.procs {
                    p.kill();
                }
                let mut code = 0;
                for p in &j.procs {
                    code = p.process().wait().unwrap_or(0);
                }
                out!(self, "[{}] killed ({})\n", pid, code);
            }
            // Not ours: any process, if we hold the root resource.
            None => match &self.root {
                Some(r) => match Process::open(r, pid, yarixos_rt::abi::rights::SAME) {
                    Ok(p) => {
                        let _ = p.kill();
                        let code = p.wait().unwrap_or(0);
                        out!(self, "{} killed ({})\n", pid, code);
                    }
                    Err(Error::NOT_FOUND) => err!(self, "kill: {}: no such process\n", pid),
                    Err(e) => err!(self, "kill: {}: {}\n", pid, files::msg(e)),
                },
                None => err!(self, "kill: {}: no such job\n", pid),
            },
        }
    }

    /// Collects finished background jobs.
    pub fn reap(&mut self, report: bool) {
        let mut i = 0;
        while i < self.jobs.len() {
            let done = self.jobs[i]
                .procs
                .iter()
                .all(|p| matches!(p.process().try_wait(), Ok(Some(_)) | Err(_)));
            if done {
                let j = self.jobs.remove(i);
                let code = j
                    .procs
                    .last()
                    .and_then(|p| p.process().try_wait().ok().flatten())
                    .unwrap_or(0);
                if self.completed.len() == 128 {
                    self.completed.remove(0);
                }
                self.completed.push((j.pid, crate::exec::status_of(code)));
                if report {
                    eout!(self, "[{}] {} done ({})\n", j.pid, j.name, code);
                }
            } else {
                i += 1;
            }
        }
    }

    /// The nesting of functions, substitutions and `.` files may grow by one.
    pub fn may_nest(&self) -> bool {
        self.depth < NEST_MAX && self.stack_base.saturating_sub(stack_here()) < STACK_MAX
    }
}

fn state_name(s: u32) -> &'static str {
    match s {
        state::RUNNING => "running",
        state::BLOCKED => "blocked",
        state::READY => "ready",
        state::EXITED => "exited",
        _ => "?",
    }
}
