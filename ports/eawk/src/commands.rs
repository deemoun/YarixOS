//! Shell commands share awk's inherited streams. Each distinct command string
//! keeps one child and one stream per direction until close or program exit.
use crate::{
    Error,
    io::{RecordSep, next_record},
    platform::BufReader,
};
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use yarixos_rt::{
    Handle, Result,
    abi::rights,
    channel::Channel,
    io::Stream,
    process::{Command, Process},
};

struct Pipe<T> {
    stream: T,
    child: Process,
}

impl<T> Pipe<T> {
    fn disconnect(self) -> Process {
        drop(self.stream);
        self.child
    }
}

#[derive(Default)]
pub(crate) struct Commands {
    streams: Option<[Handle; 3]>,
    reads: BTreeMap<String, Pipe<BufReader<Stream>>>,
    writes: BTreeMap<String, Pipe<Stream>>,
}

impl Commands {
    pub fn configure(&mut self, streams: [Handle; 3]) {
        self.streams = Some(streams);
    }

    fn spawn(&self, cmd: &str, input: Option<Handle>, output: Option<Handle>) -> Result<Process> {
        let [stdin, stdout, stderr] = self.streams.as_ref().ok_or(yarixos_rt::Error::BAD_HANDLE)?;
        let input = match input {
            Some(h) => h,
            None => stdin.duplicate(rights::SAME)?,
        };
        let output = match output {
            Some(h) => h,
            None => stdout.duplicate(rights::SAME)?,
        };
        Command::new("/bin/sh")
            .args(["-c", cmd])
            .handle(input)
            .handle(output)
            .stderr(stderr.duplicate(rights::SAME)?)
            .spawn()
    }

    pub fn system(&self, cmd: &str) -> i64 {
        self.spawn(cmd, None, None)
            .and_then(|p| p.wait())
            .unwrap_or(-1)
    }

    pub fn read(
        &mut self,
        cmd: &str,
        sep: &RecordSep,
    ) -> core::result::Result<Option<String>, Error> {
        if !self.reads.contains_key(cmd) {
            let (reader, writer) = Channel::create()?;
            let stream = BufReader::new(Stream::new(reader.into_handle())?);
            let child = self.spawn(cmd, None, Some(writer.into_handle()))?;
            self.reads.insert(cmd.into(), Pipe { stream, child });
        }
        next_record(&mut self.reads.get_mut(cmd).unwrap().stream, sep)
    }

    pub fn write(&mut self, cmd: &str, bytes: &[u8]) -> Result<()> {
        if !self.writes.contains_key(cmd) {
            let (reader, writer) = Channel::create()?;
            let stream = Stream::new(writer.into_handle())?;
            let child = self.spawn(cmd, Some(reader.into_handle()), None)?;
            self.writes.insert(cmd.into(), Pipe { stream, child });
        }
        self.writes.get_mut(cmd).unwrap().stream.write(bytes)
    }

    pub fn close(&mut self, cmd: &str) -> Option<i64> {
        let reader = self.reads.remove(cmd).map(Pipe::disconnect);
        let writer = self.writes.remove(cmd).map(Pipe::disconnect);
        let mut result = None;
        for child in reader.into_iter().chain(writer) {
            let code = child.wait().unwrap_or(-1);
            if result.unwrap_or(0) == 0 {
                result = Some(code);
            }
        }
        result
    }
}

impl Drop for Commands {
    fn drop(&mut self) {
        let children: Vec<_> = core::mem::take(&mut self.writes)
            .into_values()
            .map(Pipe::disconnect)
            .chain(
                core::mem::take(&mut self.reads)
                    .into_values()
                    .map(Pipe::disconnect),
            )
            .collect();
        for child in children {
            let _ = child.wait();
        }
    }
}
