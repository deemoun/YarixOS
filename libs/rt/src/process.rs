//! Processes: spawning, waiting, killing, exiting.

use alloc::vec::Vec;

use yarixos_abi::{CPU_ANY, ProcInfo, SpawnArgs, info, signals};

use crate::error::Result;
use crate::handle::{AsHandle, Handle, object_info};
use crate::sys;
use crate::time::Instant;

pub use crate::start::{
    args, args_blob, pid, startup_handle_count, startup_handle_rights, startup_handle_type,
    take_startup_handle, take_startup_handle_of_type,
};

/// The most bytes arguments and environment may take in a [`Command`]: `limits::ARGS_MAX`
/// less the room an error stream's declaration needs, kept whether or not there is one.
pub const ARGS_ROOM: usize = yarixos_abi::limits::ARGS_MAX - crate::env::DECL_ROOM;

/// The error stream this process was started with ([`Command::stderr`]), if any: the
/// startup handle its parent declared as such (never guessed from types or rights).
pub fn take_stderr() -> Option<Handle> {
    take_startup_handle(stderr_index()?)
}

/// The startup index of the declared error stream, taken or not (lookups of other
/// optional startup handles skip it).
pub fn stderr_index() -> Option<usize> {
    crate::env::declared("stderr")
}

/// Ends the calling process (all threads) with `code`.
pub fn exit(code: i64) -> ! {
    sys::process_exit(code)
}

/// A child process (handle with `MANAGE` rights).
#[derive(Debug)]
pub struct Process(Handle);

impl Process {
    pub fn from_handle(h: Handle) -> Self {
        Process(h)
    }

    pub fn info(&self) -> Result<ProcInfo> {
        object_info(self.0.raw(), info::PROCESS)
    }

    pub fn pid(&self) -> u64 {
        self.info().map_or(0, |i| i.pid)
    }

    /// Blocks until the process exits; returns its exit code.
    pub fn wait(&self) -> Result<i64> {
        self.wait_deadline(None)
    }

    pub fn wait_deadline(&self, deadline: Option<Instant>) -> Result<i64> {
        self.0.wait(signals::TERMINATED, deadline)?;
        Ok(self.info()?.exit_code)
    }

    /// Exit code if it has exited.
    pub fn try_wait(&self) -> Result<Option<i64>> {
        let s = self.0.signals()?;
        if s & signals::TERMINATED != 0 {
            Ok(Some(self.info()?.exit_code))
        } else {
            Ok(None)
        }
    }

    /// Terminates it (asynchronously; `wait` to know it is gone).
    pub fn kill(&self) -> Result<()> {
        sys::process_kill(self.0.raw()).map(|_| ())
    }

    /// Opens the live process `pid` with `rights` (`yarixos_abi::rights::SAME`: all process
    /// rights). `resource` must be a resource handle with `rights::OPEN_PROCESS`.
    pub fn open(resource: &Handle, pid: u64, rights: u32) -> Result<Process> {
        let h = sys::process_open(resource.raw(), pid, rights)?;
        // SAFETY: a fresh handle the kernel just gave us.
        Ok(Process(unsafe { Handle::from_raw(h) }))
    }
}

impl AsHandle for Process {
    fn as_handle(&self) -> &Handle {
        &self.0
    }
}

/// Builder for spawning a program from the filesystem.
///
/// The child inherits this process's environment (working directory and variables, see
/// [`crate::env`]) with the changes made by [`Command::current_dir`], [`Command::env`],
/// [`Command::env_remove`] and [`Command::env_clear`].
pub struct Command<'a> {
    path: &'a str,
    args: Vec<u8>,
    handles: Vec<Handle>,
    name: &'a str,
    cpu: u32,
    linux: bool,
    policy: u32,
    group: Option<u32>,
    restriction: Option<alloc::vec::Vec<u8>>,
    env: crate::env::Changes,
    /// The error stream ([`Command::stderr`]), moved in after the other handles.
    stderr: Option<Handle>,
    declarations: Vec<(alloc::string::String, usize)>,
    /// An argument equal to the environment marker, or holding a NUL (the separator of the
    /// startup blob), was given: refused at spawn rather than silently split.
    bad_arg: bool,
}

impl<'a> Command<'a> {
    /// `argv[0]` is set to the last path component. `path` must be absolute (resolve a
    /// relative one with [`crate::env::absolute`]).
    pub fn new(path: &'a str) -> Self {
        let base = path.rsplit('/').next().unwrap_or(path);
        Self {
            path,
            args: Vec::from(base.as_bytes()),
            handles: Vec::new(),
            name: "",
            cpu: CPU_ANY,
            linux: false,
            policy: 0,
            group: None,
            restriction: None,
            env: crate::env::Changes::default(),
            stderr: None,
            declarations: Vec::new(),
            bad_arg: false,
        }
    }

    /// Place the child in a group before its first instruction. Zero creates a group.
    pub fn process_group(mut self, group: u32) -> Self {
        self.group = Some(group);
        self
    }

    pub fn sandbox(mut self, flags: u32) -> Self {
        self.policy = flags | yarixos_abi::sandbox::ENABLE;
        self.env_clear().current_dir("/")
    }

    /// The kernel consumes this prefix before decoding the initial argv.
    pub fn confined(mut self, flags:u32, scope:&str, percent:u8, digest:Option<&[u8;32]>) -> Self {
        use yarixos_abi::sandbox::*;
        self = self.sandbox(flags | EXTENDED);
        self.bad_arg |= scope.contains('\0') || !(1..=100).contains(&percent);
        let mut prefix = alloc::vec![percent, u8::from(digest.is_some())];
        if let Some(d) = digest { prefix.extend_from_slice(d); }
        prefix.extend_from_slice(scope.as_bytes());
        prefix.push(0);
        self.restriction = Some(prefix);
        self
    }

    pub fn linux(mut self) -> Self { self.linux = true; self }

    pub fn arg(mut self, a: &str) -> Self {
        self.bad_arg |= a.as_bytes() == crate::env::MARK || a.contains('\0');
        self.args.push(0);
        self.args.extend_from_slice(a.as_bytes());
        self
    }

    /// Override argv[0] for callers supplying a complete argument vector.
    pub fn argv0(mut self, name: &str) -> Self {
        self.bad_arg |= name.as_bytes() == crate::env::MARK || name.contains('\0');
        self.args = name.as_bytes().to_vec();
        self
    }

    /// Private startup metadata, consumed only by the immediate child.
    pub fn startup_number(mut self, key: &str, value: usize) -> Self {
        self.bad_arg |= key.is_empty()
            || key == "stderr"
            || !key.bytes().all(|b| b.is_ascii_alphanumeric());
        self.declarations.push((key.into(), value));
        self
    }

    /// The child's working directory (relative: against ours).
    pub fn current_dir(mut self, dir: &str) -> Self {
        self.env.cwd = Some(alloc::string::String::from(dir));
        self
    }

    /// Sets a variable in the child's environment.
    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env_op(key, Some(value));
        self
    }

    /// Removes a variable from the child's environment.
    pub fn env_remove(mut self, key: &str) -> Self {
        self.env_op(key, None);
        self
    }

    /// The child starts with no variables (except those set afterwards with [`Command::env`]);
    /// the working directory is still passed.
    pub fn env_clear(mut self) -> Self {
        self.env.clear = true;
        self.env.vars.clear();
        self
    }

    fn env_op(&mut self, key: &str, value: Option<&str>) {
        use alloc::string::String;
        self.env.vars.retain(|(k, _)| k != key);
        self.env
            .vars
            .push((String::from(key), value.map(String::from)));
    }

    pub fn args<'b>(mut self, it: impl IntoIterator<Item = &'b str>) -> Self {
        for a in it {
            self = self.arg(a);
        }
        self
    }

    /// Moves `h` into the child (its startup handle number = order of `handle` calls).
    pub fn handle(mut self, h: Handle) -> Self {
        self.handles.push(h);
        self
    }

    /// Moves `h` into the child as its **error stream**: the startup handle after all the
    /// others (whenever this is called), its index declared in the startup blob
    /// ([`crate::env`]), where the child's [`take_stderr`] finds it. A child started without
    /// one writes its messages with its output (`yarixos_rt::cli`).
    pub fn stderr(mut self, h: Handle) -> Self {
        self.stderr = Some(h);
        self
    }

    pub fn name(mut self, n: &'a str) -> Self {
        self.name = n;
        self
    }

    /// Pins the main thread to `cpu`.
    pub fn cpu(mut self, cpu: u32) -> Self {
        self.cpu = cpu;
        self
    }

    /// Checks what [`Command::spawn`] refuses: an argument that is the environment marker
    /// (`"\x1e"`) or holds a NUL, a working directory holding a NUL, a variable whose name is
    /// empty or holds `=`/NUL or whose value holds a NUL. Each would otherwise be split at the
    /// NUL in the startup blob, turning one argument into several, or into a working
    /// directory and variables of the caller's choosing.
    fn validate(&self) -> Result<()> {
        let bad_env = self.env.vars.iter().any(|(k, v)| {
            k.is_empty() || k.contains(['=', '\0']) || v.as_ref().is_some_and(|v| v.contains('\0'))
        });
        let bad_cwd = self.env.cwd.as_ref().is_some_and(|d| d.contains('\0'));
        if self.bad_arg || bad_env || bad_cwd {
            return Err(crate::Error::INVALID);
        }
        Ok(())
    }

    /// Starts the program. `INVALID` if [`Command::validate`] refuses it; `TOO_BIG` if
    /// arguments and environment take more than [`ARGS_ROOM`] bytes (with or without an
    /// error stream: the same command fits everywhere or nowhere).
    pub fn spawn(self) -> Result<Process> { self.launch(false) }

    /// Replace this image on success. Only a failed exec returns.
    pub fn exec(self) -> Result<Process> { self.launch(true) }

    fn launch(mut self, exec: bool) -> Result<Process> {
        if self.policy == 0 && !self.linux && matches!(self.path, "/bin/counter" | "/bin/lightsout") {
            if let Some(policy) = crate::sandbox::default_for(self.path) {
                self = self.sandbox(policy);
            }
        }
        self.validate()?;
        if self.policy != 0 && ((!yarixos_abi::sandbox::valid(self.policy))
            || (self.linux && self.restriction.is_none())
            || (self.policy & yarixos_abi::sandbox::EXTENDED != 0) != self.restriction.is_some()) {
            return Err(crate::Error::INVALID);
        }
        if !self.linux {
            crate::env::encode_for_child(&self.env, &mut self.args);
        } else {
            self.args.extend_from_slice(b"\0\x1e\0");
            self.args.extend_from_slice(self.env.cwd.as_deref().unwrap_or(&crate::env::current_dir()).as_bytes());
        }
        if self.args.len() > ARGS_ROOM {
            return Err(crate::Error::TOO_BIG);
        }
        if let Some(h) = self.stderr.take() {
            crate::env::declare(&mut self.args, "stderr", self.handles.len());
            self.handles.push(h);
        }
        for (key, value) in self.declarations {
            crate::env::declare(&mut self.args, &key, value);
        }
        if let Some(mut prefix) = self.restriction.take() {
            prefix.append(&mut self.args);
            self.args = prefix;
        }
        if self.args.len() > yarixos_abi::limits::ARGS_MAX {
            return Err(crate::Error::TOO_BIG);
        }
        let raw: Vec<u32> = self.handles.iter().map(|h| h.raw()).collect();
        let a = SpawnArgs {
            path: self.path.as_ptr() as u64,
            path_len: self.path.len() as u64,
            args: self.args.as_ptr() as u64,
            args_len: self.args.len() as u64,
            handles: raw.as_ptr() as u64,
            handle_count: raw.len() as u64,
            name: self.name.as_ptr() as u64,
            name_len: self.name.len() as u64,
            cpu: self.cpu,
            flags: self.policy | u32::from(self.linux),
        };
        let r = if exec { sys::process_exec(&a) } else { sys::process_spawn_group(&a, self.group) };
        if r.is_ok() {
            for h in self.handles {
                let _ = h.into_raw();
            }
        }
        // On failure the kernel may or may not have consumed them; dropping closes the ones
        // still ours (a consumed handle's value is stale and the close fails harmlessly).
        // SAFETY: fresh process handle owned by us.
        r.map(|h| Process(unsafe { Handle::from_raw(h) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nul_and_marker_are_refused_everywhere() {
        assert!(
            Command::new("/bin/sh")
                .arg("-c")
                .arg("echo ok")
                .validate()
                .is_ok()
        );
        let bad = [
            Command::new("/bin/sh")
                .arg("-c")
                .arg("echo safe\0\x1e\0/\0EVIL=1"),
            Command::new("/bin/sh").arg("\x1e"),
            Command::new("/bin/sh").args(["a", "b\0c"]),
            Command::new("/bin/sh").current_dir("/data\0X=1"),
            Command::new("/bin/sh").env("A", "1\0B=2"),
            Command::new("/bin/sh").env("A\0B", "1"),
            Command::new("/bin/sh").env("A=B", "1"),
            Command::new("/bin/sh").env("", "1"),
        ];
        for (i, c) in bad.iter().enumerate() {
            assert_eq!(c.validate(), Err(crate::Error::INVALID), "case {i}");
        }
        // A marker inside a longer argument is harmless (it is not a separate element).
        assert!(Command::new("/bin/sh").arg("a\x1eb").validate().is_ok());
    }
}
