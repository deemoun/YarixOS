//! Linux eventfd counter, shared by the two guest ABIs.
pub struct Counter {
    value: u64,
    semaphore: bool,
}
impl Counter {
    pub fn new(value: u32, semaphore: bool) -> Self {
        Self { value: value.into(), semaphore }
    }
    pub fn readable(&self) -> u64 {
        if self.semaphore { self.value.min(1) } else { self.value }
    }
    pub fn consume(&mut self, n: u64) { self.value -= n; }
    pub fn add(&mut self, n: u64) -> bool {
        if n >= u64::MAX - self.value { return false }
        self.value += n;
        true
    }
    pub fn signals(&self) -> u32 {
        use yarixos_abi::signals::{READABLE, WRITABLE};
        u32::from(self.value > 0) * READABLE | u32::from(self.value < u64::MAX - 1) * WRITABLE
    }
}
