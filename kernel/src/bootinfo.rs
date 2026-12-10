//! Heap-free handoff from the selected architecture. All addresses are
//! physical and ranges are half-open. Firmware data stays in the backend.
use crate::{mm::PAGE_SIZE, sync::Once};
static BOOT: Once<BootInfo> = Once::new();
pub fn get() -> &'static BootInfo {
    BOOT.get().expect("boot information unavailable")
}
pub fn publish(info: BootInfo) -> &'static BootInfo {
    BOOT.set(info)
        .unwrap_or_else(|_| panic!("duplicate boot information"))
}

pub struct BootInfo {
    pub kernel_pa: usize,
    pub entry_ticks: u64,
    pub mapped_end: usize,
    pub command_line: &'static str,
    pub initrd: Option<(u64, u64)>,
    pub ram: Ranges<16>,
    pub reserved: Ranges<64>,
}
impl BootInfo {
    pub fn new(
        entry_ticks: u64,
        kernel_pa: usize,
        mapped_end: usize,
        command_line: &'static str,
        initrd: Option<(u64, u64)>,
    ) -> Self {
        let mut info = Self {
            entry_ticks,
            kernel_pa,
            mapped_end,
            command_line,
            initrd,
            ram: Ranges::new(),
            reserved: Ranges::new(),
        };
        if let Some((start, end)) = initrd {
            info.reserve(start, end.checked_sub(start).expect("invalid initrd"));
        }
        info
    }
    pub fn add_ram(&mut self, start: u64, size: u64) {
        let end = start.checked_add(size).expect("RAM wraps") as usize;
        self.ram.push_ram(
            (start as usize)
                .checked_next_multiple_of(PAGE_SIZE)
                .expect("RAM alignment"),
            end & !(PAGE_SIZE - 1),
        );
    }
    pub fn reserve(&mut self, start: u64, size: u64) {
        if size == 0 {
            return;
        }
        let end = start
            .checked_add(size)
            .and_then(|v| v.checked_next_multiple_of(PAGE_SIZE as u64))
            .expect("reservation wraps");
        self.reserved
            .push_reserved(start as usize & !(PAGE_SIZE - 1), end as usize);
    }
}
#[derive(Clone, Copy)]
/// Small fixed-capacity list of physical ranges (no heap during early boot).
pub(crate) struct Ranges<const N: usize> {
    items: [(usize, usize); N],
    len: usize,
}

impl<const N: usize> Ranges<N> {
    pub(crate) const fn new() -> Self {
        Self {
            items: [(0, 0); N],
            len: 0,
        }
    }
    /// Adds a range (empty ones are ignored); `false` when the list is full.
    fn try_push(&mut self, start: usize, end: usize) -> bool {
        if start >= end {
            return true;
        }
        if self.len == N {
            return false;
        }
        self.items[self.len] = (start, end);
        self.len += 1;
        true
    }

    /// Adds a RAM bank. Dropping one when the list is full is safe (that RAM is just not
    /// used), so it only warns.
    pub(crate) fn push_ram(&mut self, start: usize, end: usize) {
        if !self.try_push(start, end) {
            crate::warn!(
                "mm: more than {} RAM ranges, ignoring {:#x}..{:#x}",
                N,
                start,
                end
            );
        }
    }

    /// Adds a reserved range. Dropping one would hand memory that is not free (firmware's, the
    /// kernel's, the frame metadata) to the buddy: a full list stops the boot.
    pub(crate) fn push_reserved(&mut self, start: usize, end: usize) {
        if !self.try_push(start, end) {
            panic!("mm: more than {N} reserved ranges, cannot reserve {start:#x}..{end:#x}");
        }
    }
    pub(crate) fn as_slice(&self) -> &[(usize, usize)] {
        &self.items[..self.len]
    }
    pub(crate) fn sort(&mut self) {
        self.items[..self.len].sort_unstable();
    }
}
