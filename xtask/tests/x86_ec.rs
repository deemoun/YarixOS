//! rustc --edition 2024 --test xtask/tests/x86_ec.rs -o /tmp/x86_ec && /tmp/x86_ec
mod console {
    use std::sync::Mutex;
    static PORTS: Mutex<[u8; 2048]> = Mutex::new([0; 2048]);
    pub fn read(p: u16) -> u8 {
        PORTS.lock().unwrap()[p as usize]
    }
    pub fn write(p: u16, v: u8) {
        PORTS.lock().unwrap()[p as usize] = v
    }
}
#[path = "../../kernel/src/arch/x86_64/battery/ec.rs"]
mod ec;
#[test]
fn ec_read_interrupts_and_timeout() {
    use console::{read, write};
    let mut controller = ec::Controller::default();
    let mut f = [0; 116];
    f[..4].copy_from_slice(b"FACP");
    f[46] = 9;
    f[65] = 4;
    f[81] = 5;
    f[92] = 8;
    controller.table(&f);
    write(0x400, 1);
    assert!(controller.enable().is_none());
    let mut t = [0; 66];
    t[..4].copy_from_slice(b"ECDT");
    for (off, port) in [(36, 0x66), (48, 0x62)] {
        t[off] = 1;
        t[off + 1] = 8;
        t[off + 4] = port;
    }
    t[64] = 9;
    controller.table(&t);
    write(0x505, 2);
    assert!(controller.enable().is_none());
    write(0x505, 4);
    controller.enable().unwrap();
    assert_eq!(read(0x505), 6);
    assert!(ec::request(0x34));
    assert!(!ec::request(0x56));
    assert_eq!(read(0x66), 0x80);
    write(0x66, 0);
    ec::irq();
    assert_eq!(read(0x62), 0);
    write(0x501, 2);
    ec::irq();
    assert_eq!(read(0x62), 0x34);
    assert_eq!(ec::answer(false), None);
    write(0x66, 1);
    write(0x62, 73);
    ec::irq();
    assert_eq!(ec::answer(false), Some(Ok(73)));
    write(0x66, 0);
    assert!(ec::request(0x35));
    assert_eq!(ec::answer(true), Some(Err(())));
    assert_eq!(read(0x505), 4);
    assert!(!ec::request(0x36));
}
