mod common;
use common::*;
use yarix_fs::Error;

#[test]
fn clone_reboot_and_snapshot() {
    let mut fs = new_fs(16 * MIB);
    let old = vec![34; 2 * MIB as usize];
    let a = fs.write_file("a", &old).unwrap();
    fs.sync().unwrap();
    let before = fs.statfs().free_blocks;
    let b = fs.reflink("a", "b").unwrap();
    assert_ne!(a, b);
    fs.sync().unwrap();
    assert!(fs.statfs().free_blocks + 10 >= before);
    fs.snapshot_create("start").unwrap();
    let mut fs = remount(fs);
    fs.write_at(a, 4094, b"new!").unwrap();
    assert_eq!(fs.read_file("b").unwrap(), old);
    fs.truncate(b, 7000).unwrap();
    fs.snapshot_delete("start").unwrap();
    assert_fsck(&mut fs, "post gc");
    fs.remove("a").unwrap();
    let mut fs = remount(fs);
    assert_eq!(fs.read_file("b").unwrap(), old[..7000]);
    fs.remove("b").unwrap();
    assert_fsck(&mut fs, "last owner");
}
#[test]
fn links() {
    let mut fs = new_fs(8 * MIB);
    let a = fs.write_file("a", b"hello").unwrap();
    fs.mkdir_all("dir").unwrap();
    fs.hard_link("a", "dir/b").unwrap();
    fs.symlink("b", "dir/c").unwrap();
    fs.symlink("/data/dir/c", "d").unwrap();
    let mut fs = remount(fs);
    assert_eq!(fs.resolve("d").unwrap(), a);
    fs.rename_path("a", "dir/b").unwrap();
    assert_eq!(fs.stat(a).unwrap().nlink, 2);
    assert_fsck(&mut fs, "names");
    fs.remove("a").unwrap();
    fs.write_file("d", b"bye").unwrap();
    assert_eq!(fs.read_file("dir/b").unwrap(), b"bye");
    fs.remove("dir/b").unwrap();
    assert_eq!(fs.resolve("d"), Err(Error::NotFound));
    fs.remove("d").unwrap();
    fs.symlink("loop", "loop").unwrap();
    assert!(fs.resolve("loop").is_err());
    assert!(fs.symlink("/data/.secrets/key", "bad").is_err());
    assert_fsck(&mut fs, "dangling");
}
#[test]
fn packed() {
    let mut fs = new_fs(8 * MIB);
    let bytes = vec![9; 65536];
    let a = fs.write_file("a", &bytes).unwrap();
    assert!(fs.compress("a").unwrap());
    assert_eq!(fs.stat(a).unwrap().blocks, 0);
    let b = fs.reflink("a", "b").unwrap();
    let mut fs = remount(fs);
    assert_eq!(fs.read_file("a").unwrap(), bytes);
    fs.write_at(a, 22, b"changed").unwrap();
    fs.truncate(b, 6100).unwrap();
    assert_fsck(&mut fs, "shrink packed");
    fs.truncate(b, 17).unwrap();
    assert_eq!(fs.read_file("b").unwrap(), bytes[..17]);
    assert_eq!(&fs.read_file("a").unwrap()[22..29], b"changed");
    assert_fsck(&mut fs, "expanded");
}

#[test]
fn discard_only_committed_free_space() {
    use yarix_fs::{BlockDevice, Fs, MemDevice, Result};
    struct Erase(MemDevice);
    impl BlockDevice for Erase {
        fn block_size(&self) -> usize {
            self.0.block_size()
        }
        fn num_blocks(&self) -> u64 {
            self.0.num_blocks()
        }
        fn read_only(&self) -> bool {
            false
        }
        fn read_blocks(&self, b: u64, v: &mut [u8]) -> Result<()> {
            self.0.read_blocks(b, v)
        }
        fn write_blocks(&self, b: u64, v: &[u8]) -> Result<()> {
            self.0.write_blocks(b, v)
        }
        fn flush(&self) -> Result<()> {
            self.0.flush()
        }
        fn discard(&self, b: u64, n: u64) -> Result<()> {
            assert!(b > 0 && n > 0);
            self.write_blocks(b, &vec![0xdd; n as usize * self.block_size()])
        }
    }
    let dev = Erase(new_fs(8 * MIB).unmount().unwrap());
    let mut fs = Fs::mount(dev, Default::default()).unwrap();
    let bytes = vec![55; 65536];
    fs.write_file("source", &bytes).unwrap();
    fs.reflink("source", "copy").unwrap();
    fs.snapshot_create("safe").unwrap();
    fs.remove("source").unwrap();
    fs.write_file("copy", b"new").unwrap();
    assert_eq!(fs.trim().unwrap(), fs.statfs().free_blocks);
    let mut fs = Fs::mount(fs.unmount().unwrap(), Default::default()).unwrap();
    assert_eq!(fs.read_file("copy").unwrap(), b"new");
    assert_fsck(&mut fs, "after discard");
}

#[test]
fn overlapping_shared_runs() {
    let mut fs = new_fs(16 * MIB);
    let mut expected = vec![7; 128 * 4096];
    let a = fs.write_file("a", &expected).unwrap();
    let b = fs.reflink("a", "b").unwrap();
    fs.write_at(b, 4096 * 9, &[8; 4096 * 15]).unwrap();
    expected[4096 * 9..4096 * 24].fill(8);
    let c = fs.reflink("b", "c").unwrap();
    fs.truncate(a, 4096 * 40).unwrap();
    fs.write_at(c, 4096 * 7, &[1; 4096 * 60]).unwrap();
    let mut fs = remount(fs);
    fs.remove("c").unwrap();
    fs.remove("a").unwrap();
    assert_eq!(fs.read_file("b").unwrap(), expected);
    fs.remove("b").unwrap();
    assert_fsck(&mut fs, "overlap");
}

#[test]
fn torn_clone_and_compression() {
    use yarix_fs::{Fs, MemDevice};
    let mut fs = new_fs(4 * MIB);
    let bytes = vec![0x56; 16 * 4096];
    fs.write_file("a", &bytes).unwrap();
    let base = fs.unmount().unwrap().into_image();
    let mut fs = Fs::mount(RecDev::new(base.clone()), Default::default()).unwrap();
    fs.reflink("a", "b").unwrap();
    fs.sync().unwrap();
    fs.hard_link("b", "alias").unwrap();
    fs.symlink("alias", "sym").unwrap();
    assert!(fs.compress("a").unwrap());
    fs.sync().unwrap();
    let log = fs.into_device().log.into_inner();
    let mut rng = Rng::new(732);
    for cut in 0..=log.len() {
        for land in [false, true] {
            let image = crash_image(&base, &log, cut, &mut rng, land);
            let mut fs = Fs::mount(MemDevice::from_image(image), Default::default()).unwrap();
            assert_eq!(fs.read_file("a").unwrap(), bytes);
            match fs.resolve("b") {
                Ok(b) => {
                    assert_eq!(fs.read_file("b").unwrap(), bytes);
                    if fs.stat(b).unwrap().nlink == 2 {
                        assert_eq!(fs.resolve("sym").unwrap(), b);
                    } else {
                        assert_eq!(fs.resolve("alias"), Err(Error::NotFound));
                    }
                    fs.write_at(b, 5, b"mutate").unwrap();
                    assert_eq!(fs.read_file("a").unwrap(), bytes);
                }
                Err(Error::NotFound) => assert!(cut < log.len()),
                Err(e) => panic!("{e:?}"),
            }
            assert_fsck(&mut fs, "power loss");
        }
    }
}

#[test]
fn commands_reject_reserved_paths_and_recovery_writes() {
    use yarix_fs::{Fs, MountOptions};
    let mut fs = new_fs(8 * MIB);
    fs.write_file("input", b"content").unwrap();
    for cmd in [
        "storage clone /data/input\t/data/modules/a",
        "storage link /data/.secrets/a\t/data/copy",
        "storage symlink ../.secrets/a\t/data/alias",
        "storage symlink /data/modules/file\t/data/output",
        "storage clone /data/input\t/data/../outside",
    ] {
        assert!(fs.snapshot_request(cmd, false, false).is_err(), "{cmd}");
    }
    let mut fs = Fs::mount(
        fs.unmount().unwrap(),
        MountOptions {
            read_only: true,
            ..Default::default()
        },
    )
    .unwrap();
    for cmd in [
        "storage trim",
        "storage compress /data/input",
        "storage clone /data/input\t/data/new",
        "storage link /data/input\t/data/hard",
        "storage symlink input\t/data/sym",
    ] {
        assert_eq!(fs.snapshot_request(cmd, true, false), Err(Error::ReadOnly), "{cmd}");
    }
}
