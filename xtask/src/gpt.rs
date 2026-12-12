pub use yarix_fs::gpt::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(sectors: u64, parts: &[Partition]) -> Vec<u8> {
        let mut d = vec![0u8; (sectors * SECTOR) as usize];
        for (lba, b) in build(sectors, Guid::derived("disk"), parts) {
            d[(lba * SECTOR) as usize..(lba * SECTOR) as usize + b.len()].copy_from_slice(&b);
        }
        d
    }

    #[test]
    fn crc32_known_values() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn guid_layout() {
        assert_eq!(
            ESP_TYPE.bytes(),
            [
                0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e,
                0xc9, 0x3b
            ]
        );
        let g = Guid::derived("x");
        assert_eq!(Guid::from_bytes(&g.bytes()), g);
        assert_eq!(g.2 >> 12, 4);
        assert_ne!(Guid::derived("x"), Guid::derived("y"));
    }

    #[test]
    fn write_then_read() {
        let parts = vec![
            Partition {
                type_guid: ESP_TYPE,
                guid: Guid::derived("esp"),
                first_lba: 2048,
                last_lba: 4095,
                name: "EFI System".into(),
            },
            Partition {
                type_guid: YARIX_DATA_TYPE,
                guid: Guid::derived("data"),
                first_lba: 4096,
                last_lba: 8191,
                name: "vibeOS data".into(),
            },
        ];
        let mut d = disk(8192 + 34, &parts);
        assert_eq!(read(&d).unwrap(), parts);
        // Any corruption of a header or the array is caught.
        d[512 + 100] ^= 1; // past the header: not covered, still fine
        assert!(read(&d).is_ok());
        d[512 + 24] ^= 1;
        assert!(read(&d).unwrap_err().contains("CRC"));
        let mut d = disk(8192 + 34, &parts);
        d[2 * 512 + 130] ^= 1;
        assert!(read(&d).unwrap_err().contains("entry array"));
        let mut d = disk(8192 + 34, &parts);
        let n = d.len();
        d[n - 512 + 30] ^= 1;
        assert!(read(&d).is_err());
    }
}
