use yarix_update::{imports, ypkg::Manifest};

fn client(desc: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 140 + desc.len().next_multiple_of(4)];
    b[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    b[16] = 2;
    b[32] = 64;
    b[54] = 56;
    b[56] = 1;
    b[64] = 4;
    b[72] = 120;
    let len = b.len() as u64 - 120;
    b[96..104].copy_from_slice(&len.to_le_bytes());
    b[120] = 6;
    b[124..128].copy_from_slice(&(desc.len() as u32).to_le_bytes());
    b[128..132].copy_from_slice(&0x594c4942u32.to_le_bytes());
    b[132..138].copy_from_slice(b"YARIX\0");
    b[140..140 + desc.len()].copy_from_slice(desc);
    b
}
fn parse(b: &[u8]) -> Option<String> {
    imports::startup(
        b,
        |pos, buf| {
            let Some(data) = b.get(pos..).and_then(|s| s.get(..buf.len())) else {
                return false;
            };
            buf.copy_from_slice(data);
            true
        },
        &mut [0; 4096],
    )
    .ok()
    .map(str::to_owned)
}
#[test]
fn native_startup_metadata() {
    let text = "libone.so.1 first second\nlibtwo.so.2 call";
    let b = client(text.as_bytes());
    assert_eq!(parse(&b).as_deref(), Some(text));
    for i in 0..140 + text.len() {
        assert!(parse(&b[..i]).is_none())
    }
}
#[test]
fn reject_invalid_metadata() {
    for bad in [
        "../libfoo.so.1 call",
        "libfoo.so.1",
        "libfoo.so.1 a/b",
        "libfoo.so.1 bad\0name",
    ] {
        assert!(parse(&client(bad.as_bytes())).is_none());
    }
    for i in [32, 72, 96, 120, 124] {
        let mut b = client(b"libfoo.so.1 call");
        b[i..i + 8].fill(255);
        assert!(parse(&b).is_none());
    }
}
#[test]
fn libraries_do_not_request_permissions() {
    assert!(
        Manifest::parse("foo 1 none 8 100 0 bar@2 library")
            .unwrap()
            .library
    );
    for cap in ["read", "write", "net", "gui", "threads"] {
        assert!(Manifest::parse(&format!("foo 1 {cap} 8 100 0 - library")).is_err());
    }
}
