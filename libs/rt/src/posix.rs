//! POSIX-style standard descriptors for native Rust programs. Take the startup
//! streams once. Descriptor 2 shares output unless the parent supplied stderr.
use crate::{
    Error, Result,
    handle::{object_info, wait_item, wait_many},
    io::Stream,
    process,
    time::Instant,
    tty::{Control, Notice, WinSize},
};

pub const STDIN: i32 = 0;
pub const STDOUT: i32 = 1;
pub const STDERR: i32 = 2;

pub struct Stdio {
    input: Stream,
    output: Stream,
    error: Option<Stream>,
}

impl Stdio {
    pub fn from_startup() -> Result<Self> {
        let take = |i| Stream::new(process::take_startup_handle(i).ok_or(Error::BAD_HANDLE)?);
        Ok(Self {
            input: take(0)?,
            output: take(1)?,
            error: process::take_stderr().map(Stream::new).transpose()?,
        })
    }

    fn stream(&self, fd: i32) -> Result<&Stream> {
        match fd {
            STDIN => Ok(&self.input),
            STDOUT => Ok(&self.output),
            STDERR => Ok(self.error.as_ref().unwrap_or(&self.output)),
            _ => Err(Error::BAD_HANDLE),
        }
    }

    pub fn isatty(&self, fd: i32) -> Result<bool> {
        let h = self.stream(fd)?.handle();
        Ok(object_info::<u32>(h.raw(), yarixos_abi::info::IS_TERMINAL)? != 0)
    }

    pub fn read(&mut self, fd: i32, buf: &mut [u8]) -> Result<usize> {
        if fd != STDIN {
            return Err(Error::BAD_HANDLE);
        }
        if buf.is_empty() {
            return Ok(0);
        }
        self.input.read(buf)
    }

    pub fn write(&mut self, fd: i32, bytes: &[u8]) -> Result<usize> {
        let out = match fd {
            STDOUT => &mut self.output,
            STDERR => self.error.as_mut().unwrap_or(&mut self.output),
            _ => return Err(Error::BAD_HANDLE),
        };
        out.write(bytes)?;
        Ok(bytes.len())
    }

    /// Wait for raw input or a control notice until an absolute monotonic
    /// deadline. Input is returned in the caller's buffer. No line editing.
    pub fn next_event(
        &mut self,
        ctl: &mut Control,
        buf: &mut [u8],
        deadline: Option<Instant>,
    ) -> Result<TerminalEvent> {
        if buf.is_empty() {
            return Err(Error::INVALID);
        }
        loop {
            match ctl.try_recv() {
                Ok(Some(Notice::WinSize(size))) => return Ok(TerminalEvent::Resize(size)),
                Ok(Some(Notice::Interrupt)) => return Ok(TerminalEvent::Interrupt),
                Ok(Some(Notice::CatchInterrupt(_))) => continue,
                Err(Error::PEER_CLOSED) => return Ok(TerminalEvent::Closed),
                Err(e) => return Err(e),
                Ok(None) => {}
            }
            match self.input.try_read(buf) {
                Ok(0) => return Ok(TerminalEvent::Closed),
                Ok(n) => return Ok(TerminalEvent::Input(n)),
                Err(Error::SHOULD_WAIT) => {}
                Err(e) => return Err(e),
            }
            let mut waits = [
                wait_item(self.input.handle(), Control::SIGNALS),
                wait_item(ctl, Control::SIGNALS),
            ];
            match wait_many(&mut waits, deadline) {
                Ok(_) => {}
                Err(Error::TIMED_OUT) => return Ok(TerminalEvent::Timeout),
                Err(e) => return Err(e),
            }
        }
    }
}

pub enum TerminalEvent {
    Input(usize),
    Resize(WinSize),
    Interrupt,
    Timeout,
    Closed,
}
