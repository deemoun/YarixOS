//! Board-independent BCM43430 firmware download over a checked backplane.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;
pub type Result<T> = core::result::Result<T, &'static str>;
const RAM: usize = 512 * 1024;
const CPU: u32 = 0x18103000;
const MEMORY: u32 = 0x18104000;
const RESET: u32 = 0x800;
const CLOCK: u32 = 0x408;

pub trait Bus {
    /// Aligned, little-endian transfers of up to 256 bytes.
    fn transfer(&mut self, addr: u32, data: &mut [u8], write: bool) -> Result<()>;
    fn delay_ms(&self, ms: u64);
}
fn read(bus: &mut impl Bus, addr: u32) -> Result<u32> {
    let mut word = [0; 4];
    bus.transfer(addr, &mut word, false)?;
    Ok(u32::from_le_bytes(word))
}
fn write(bus: &mut impl Bus, addr: u32, value: u32) -> Result<()> {
    bus.transfer(addr, &mut value.to_le_bytes(), true)
}
fn reset(bus: &mut impl Bus, core: u32, held: bool) -> Result<()> {
    write(bus, core + CLOCK, 3)?;
    write(bus, core + RESET, u32::from(held))?;
    bus.delay_ms(1);
    if read(bus, core + RESET)? & 1 != u32::from(held) {
        return Err("core reset failed");
    }
    write(bus, core + CLOCK, 1)
}
/// Convert one board's text calibration file to NUL-separated variables,
/// padded to words with a length/complement trailer at the top of RAM.
fn pack(text: &[u8]) -> Result<Vec<u8>> {
    if text.len() > 16384 {
        return Err("oversize NVRAM");
    }
    let mut out = Vec::new();
    for raw in core::str::from_utf8(text)
        .map_err(|_| "invalid NVRAM")?
        .lines()
    {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (key, _) = line.split_once('=').ok_or("missing NVRAM value")?;
        if key.is_empty() || !line.bytes().all(|b| matches!(b, 32..=126)) {
            return Err("invalid NVRAM variable");
        }
        out.extend_from_slice(line.as_bytes());
        out.push(0);
    }
    if out.is_empty() {
        return Err("empty NVRAM");
    }
    out.push(0);
    out.resize(out.len().next_multiple_of(4), 0);
    let words = (out.len() / 4) as u32;
    out.extend_from_slice(&(words | (!words << 16)).to_le_bytes());
    Ok(out)
}
fn upload(bus: &mut impl Bus, start: usize, bytes: &[u8]) -> Result<()> {
    let mut scratch = [0; 256];
    let mut offset = 0;
    while offset < bytes.len() {
        let addr = start + offset;
        let n = (bytes.len() - offset)
            .min(256)
            .min(0x8000 - (addr & 0x7fff));
        let data = &mut scratch[..n.next_multiple_of(4)];
        data.fill(0);
        data[..n].copy_from_slice(&bytes[offset..offset + n]);
        bus.transfer(addr as u32, data, true)?;
        data.fill(0);
        bus.transfer(addr as u32, data, false)?;
        if data[..n] != bytes[offset..offset + n] {
            return Err("firmware readback mismatch");
        }
        offset += n;
    }
    Ok(())
}
pub fn download(
    bus: &mut impl Bus,
    id: u32,
    revision: u8,
    firmware: &[u8],
    nvram: &[u8],
) -> Result<()> {
    if id & 0xffff != 43430 || !matches!(revision, 1 | 2) || (id >> 16) & 15 != revision as u32 {
        return Err("firmware/chip mismatch");
    }
    let vars = pack(nvram)?;
    if firmware.len() < 4 || firmware.len() > RAM - vars.len() {
        return Err("firmware size outside RAM");
    }
    reset(bus, CPU, true)?;
    reset(bus, MEMORY, true)?;
    reset(bus, MEMORY, false)?;
    // BCM43430 bank 3 must remain powered through the CM3 restart.
    write(bus, 0x18004010, 3)?;
    write(bus, 0x18004044, 0)?;
    upload(bus, 0, firmware)?;
    upload(bus, RAM - vars.len(), &vars)?;
    reset(bus, CPU, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Mock {
        ram: Vec<u8>,
        cpu: u32,
        memory: u32,
        corrupt: bool,
    }
    impl Bus for Mock {
        fn delay_ms(&self, _: u64) {}
        fn transfer(&mut self, addr: u32, data: &mut [u8], write: bool) -> Result<()> {
            assert!(data.len() <= 256 && data.len() % 4 == 0);
            let start = addr as usize;
            assert_eq!(start >> 15, (start + data.len() - 1) >> 15);
            if start < RAM {
                assert_eq!(self.cpu, 1);
                let chunk = &mut self.ram[start..start + data.len()];
                if write {
                    chunk.copy_from_slice(data)
                } else {
                    data.copy_from_slice(chunk);
                    if self.corrupt {
                        data[0] ^= 1
                    }
                }
            } else {
                let reg = if addr == CPU + RESET {
                    &mut self.cpu
                } else if addr == MEMORY + RESET {
                    &mut self.memory
                } else {
                    return Ok(());
                };
                if write {
                    *reg = u32::from_le_bytes(data.try_into().unwrap())
                } else {
                    data.copy_from_slice(&reg.to_le_bytes())
                }
            }
            Ok(())
        }
    }
    #[test]
    fn checks_before_release() {
        let mut bus = Mock {
            ram: alloc::vec![0;RAM],
            cpu: 0,
            memory: 0,
            corrupt: false,
        };
        let id = 43430 | 1 << 16;
        let fw = alloc::vec![7;65539];
        let nv = b"# calibration\r\na=b\r\n";
        assert!(download(&mut bus, id, 2, &fw, nv).is_err());
        assert!(download(&mut bus, id, 1, &fw, b"bad").is_err());
        assert_eq!(bus.cpu, 0);
        download(&mut bus, id, 1, &fw, nv).unwrap();
        assert_eq!(bus.cpu, 0);
        assert_eq!(&bus.ram[..fw.len()], &fw);
        assert_eq!(&bus.ram[RAM - 12..], b"a=b\0\0\0\0\0\x02\0\xfd\xff");
        bus.corrupt = true;
        assert!(download(&mut bus, id, 1, &fw, nv).is_err());
        assert_eq!(bus.cpu, 1);
    }
}
pub mod sdpcm;
pub mod v3d;
pub mod acm;
pub mod sbc;
