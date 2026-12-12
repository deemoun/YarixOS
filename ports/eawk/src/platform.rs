//! Buffered byte input for eawk's record reader.
use alloc::{vec, vec::Vec};
use yarixos_rt::{
    Error, Result,
    io::{Read, Stream},
    process,
};

pub struct Memory(pub Vec<u8>, pub usize);
impl Read for Memory {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = buf.len().min(self.0.len() - self.1);
        buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
        self.1 += n;
        Ok(n)
    }
}

pub struct Stdin(Option<Stream>);
impl Stdin {
    pub fn take() -> Self {
        Self(process::take_startup_handle(0).and_then(|h| Stream::new(h).ok()))
    }
}
impl Read for Stdin {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.0.as_mut().map_or(Ok(0), |s| s.read(buf))
    }
}

pub trait BufRead {
    fn fill_buf(&mut self) -> Result<&[u8]>;
    fn consume(&mut self, n: usize);
}
pub struct BufReader<R> {
    source: R,
    buf: Vec<u8>,
    pos: usize,
    end: usize,
}
impl<R: Read> BufReader<R> {
    pub fn new(source: R) -> Self {
        Self {
            source,
            buf: vec![0; 4096],
            pos: 0,
            end: 0,
        }
    }
}
impl<R: Read> BufRead for BufReader<R> {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        if self.pos == self.end {
            self.end = self.source.read(&mut self.buf)?;
            self.pos = 0;
        }
        self.buf.get(self.pos..self.end).ok_or(Error::INVALID)
    }
    fn consume(&mut self, n: usize) {
        self.pos += n;
    }
}
