//! Test the same policy implementation linked by the two native kernels.
#[path = "../../kernel/src/sandbox.rs"]
mod sandbox;
use sandbox::Policy;
use std::sync::atomic::Ordering::Relaxed;
use yarixos_abi::{err, fs, sandbox::*, sys};

fn confined(bits: u32) -> Policy {
    let p = Policy::default();
    let flags = ENABLE | (1 << 8) | bits;
    assert!(valid(flags));
    p.flags.store(flags, Relaxed);
    p
}

#[test]
fn flags_fail_closed() {
    for b in [
        0,
        ENABLE,
        ENABLE | 256 | 1,
        ENABLE | 256 | WRITE,
        ENABLE | 256 | 64 | 1,
        ENABLE | 256 | 128,
    ] {
        assert!(!valid(b));
    }
    let p = confined(0);
    for n in [
        sys::THREAD_CREATE,
        sys::PROCESS_SPAWN,
        sys::FS_RENAME,
        sys::PROCESS_OPEN,
        sys::FS_SNAPSHOT,
        sys::NET_CONFIGURE,
        sys::SERVICE_REGISTER,
        sys::LOCAL_CONNECT,
        sys::SOCKET_CREATE,
        sys::SERVICE_CONNECT,
        sys::COUNT,
        u64::MAX,
    ] {
        assert_eq!(p.check(n, 0), Err(err::ACCESS));
    }
    assert_eq!(
        p.check(sys::FS_IDENTITY, yarixos_abi::identity::SWITCH),
        Err(err::ACCESS)
    );
}

#[test]
fn file_access() {
    let p = confined(0);
    assert!(p.path("/fonts/Lato.ttf", fs::READ).is_ok());
    assert!(p.path("/data", fs::READ).is_err());
    let p = confined(DATA);
    assert!(p.path("/data/file", fs::READ).is_ok());
    for mode in [fs::CREATE, fs::APPEND, fs::WRITE, fs::TRUNC] {
        assert!(p.path("/data/file", mode).is_err());
    }
    let p = confined(DATA | WRITE);
    assert!(p.path("/data/file", fs::WRITE).is_ok());
    assert!(p.path("/fonts/a", fs::WRITE).is_err());
    for path in [
        "/data2/x",
        "/data/../bin",
        "/fonts/../etc",
        "/data/a\0",
        "/shared/x",
        "/proc/self/status",
    ] {
        assert_eq!(p.path(path, fs::READ), Err(err::ACCESS));
    }
}

#[test]
fn independent_grants() {
    let p = confined(GUI);
    assert!(p.check(sys::SERVICE_CONNECT, 0).is_ok() && p.service(b"compositor").is_ok());
    assert!(p.service(b"audio").is_err());
    assert!(p.check(sys::SOCKET_CREATE, 0).is_err());
    let p = confined(NETWORK);
    assert!(p.check(sys::SERVICE_CONNECT, 0).is_err());
    for n in sys::SOCKET_CREATE..=sys::SOCKET_INFO {
        assert!(p.check(n, 0).is_ok());
    }
    assert!(p.check(sys::NET_CONFIGURE, 0).is_err());
}

#[test]
fn budgets() {
    let p = confined(2 << 16);
    assert!(!p.expired(1_999_999_999));
    assert!(p.expired(2_000_000_000));
    assert!(!confined(0).expired(u64::MAX));
    assert_eq!(p.check(sys::VMO_CREATE, 1), Ok(None));
    assert_eq!(p.check(sys::VMO_CREATE, 255 * 4096), Ok(None));
    for n in [1, u64::MAX] {
        assert_eq!(p.check(sys::VMO_CREATE, n), Err(err::NO_MEMORY));
    }
    assert_eq!(p.usage(), (p.bits(), 1048576, 2));
}

#[test]
fn managed_policy() {
    let flags = ENABLE | EXTENDED | DATA | (8 << 8) | (1 << 16);
    let args = b"\x32\0/data/app\0argv";
    let (p, rest) = Policy::decode(flags | THREADS, args).unwrap();
    assert_eq!(rest, b"argv");
    assert!(p.check(sys::THREAD_CREATE, 0).is_ok());
    assert!(p.path("/data/app/a", fs::READ).is_ok());
    for path in ["/data/apple", "/data/app/../b", "/data"] {
        assert!(p.path(path, fs::READ).is_err());
    }
    assert!(!p.oversized(8 << 20));
    assert!(p.oversized((8 << 20) + 1));
    assert_eq!(p.account(30_000_000, 30_000_000), (false, 0));
    assert_eq!(p.account(50_000_000, 20_000_000), (false, 50_000_000));
    assert_eq!(p.account(110_000_000, 1), (false, 0));
    assert!(p.account(2_000_000_000, 1_000_000_000).0);
    let (workers, _) = Policy::decode(flags | 1 | THREADS, args).unwrap();
    assert!(workers.linux_clone(0x3d0f00));
    assert!(!workers.linux_clone(17));
    assert!(!workers.linux_clone(0x4100 | 17));
    assert!(!p.linux_clone(0x10f00 | 0x40000000));
    let (linux, _) = Policy::decode(flags | 1, args).unwrap();
    assert!(!linux.linux_clone(0x10f00));
    assert!(linux.linux_open("/data/app/a", 0).is_ok());
    assert!(linux.linux_open("/data/app/a", 1).is_err());
    assert!(!linux.linux_call(59, false));
    assert!(!linux.linux_call(221, true));
    assert!(Policy::decode(flags, b"\x32\0/data/../etc\0").is_err());
    assert!(Policy::decode(flags, b"\x32\x01short").is_err());
}
