mod common;
use common::*;
use yarix_fs::{Error, Fs, MemDevice, MountOptions};

fn recovery(fs: Fs<MemDevice>) -> Fs<MemDevice> {
    Fs::mount(
        fs.unmount().unwrap(),
        MountOptions {
            read_only: true,
            ..Default::default()
        },
    )
    .unwrap()
}
fn read(fs: &mut Fs<MemDevice>, name: &str) -> Vec<u8> {
    fs.snapshot_request(&format!("read {name} 0 0 /data/a"), false, false)
        .unwrap()[10..]
        .to_vec()
}
#[test]
fn shared_root_branches_and_collection() {
    let mut fs = new_fs(16 * MIB);
    let initial = fs.statfs().free_blocks;
    let old = vec![4; 2 * 1024 * 1024];
    let ino = fs.write_file("/a", &old).unwrap();
    fs.sync().unwrap();
    let free = fs.statfs().free_blocks;
    fs.device().reset_counts();
    fs.snapshot_create("first").unwrap();
    assert_eq!(fs.statfs().free_blocks, free);
    assert_eq!(fs.device().counts().read_bytes, 0);
    assert_eq!(fs.device().counts().written_bytes, 4096);
    assert_eq!(fs.snapshot_create("first"), Err(Error::Exists));
    assert_eq!(fs.snapshot_create(".."), Err(Error::InvalidName));
    fs.write_at(ino, 0, b"new").unwrap();
    fs.snapshot_create("second").unwrap();
    fs.remove("/a").unwrap();
    let mut fs = remount(fs);
    assert_eq!(read(&mut fs, "first"), old[..32768]);
    assert_eq!(&read(&mut fs, "second")[..3], b"new");
    assert_fsck(&mut fs, "shared roots");
    assert_eq!(fs.schedule_rollback("first"), Err(Error::ReadOnly));
    let mut fs = recovery(fs);
    assert_eq!(fs.snapshot_delete("first"), Err(Error::ReadOnly));
    assert_eq!(
        fs.snapshot_request("rollback first", false, false),
        Err(Error::ReadOnly)
    );
    fs.schedule_rollback("first").unwrap();
    assert_eq!(fs.resolve("/a"), Err(Error::NotFound));
    let mut fs = remount(fs);
    assert_eq!(fs.read_file("/a").unwrap(), old);
    fs.snapshot_delete("first").unwrap();
    let mut fs = remount(fs);
    fs.remove("/a").unwrap();
    fs.write_file("/fill", &vec![7; 3 * 1024 * 1024]).unwrap();
    fs.sync().unwrap();
    assert_fsck(&mut fs, "diverged snapshot");
    let mut fs = recovery(fs);
    fs.schedule_rollback("second").unwrap();
    let mut fs = remount(fs);
    let mut expected = old;
    expected[..3].copy_from_slice(b"new");
    assert_eq!(fs.read_file("/a").unwrap(), expected);
    fs.snapshot_delete("second").unwrap();
    fs.remove("/a").unwrap();
    fs.sync().unwrap();
    assert_fsck(&mut fs, "reclaimed");
    assert_eq!(fs.statfs().free_blocks, initial);
}
#[test]
fn retention_keeps_manual_and_blocks_protected_reads() {
    let mut fs = new_fs(8 * MIB);
    fs.write_file("/a", b"manual").unwrap();
    fs.mkdir_all("/.secrets").unwrap();
    fs.write_file("/.secrets/key", b"secret").unwrap();
    fs.snapshot_create("mine").unwrap();
    for p in [
        ".secrets/key",
        "../.secrets/key",
        "dir/../.secrets/key",
        "modules/a",
        "/.secrets/key",
    ] {
        assert!(
            fs.snapshot_request(&format!("read mine 0 0 /data/{p}"), false, false)
                .is_err()
        )
    }
    for request in ["retain 0", "retain 17", "auto", "create pre-update-2"] {
        assert!(fs.snapshot_request(request, false, false).is_err())
    }
    for n in 0..6 {
        fs.write_file("/a", &vec![n; 10000]).unwrap();
        fs.snapshot_request("auto", false, true).unwrap();
    }
    fs.snapshot_request("retain 2", false, false).unwrap();
    let mut fs = remount(fs);
    let names = String::from_utf8(fs.snapshot_request("list", false, false).unwrap()).unwrap();
    assert!(names.starts_with("Automatic retention: 2"));
    assert_eq!(names.matches("pre-update-").count(), 2);
    assert_eq!(read(&mut fs, "mine"), b"manual");
    assert_fsck(&mut fs, "pruned");
}
#[test]
fn interrupted_snapshot_publication_and_deletion() {
    let mut fs = new_fs(2 * MIB);
    fs.write_file("/a", &vec![8; 65536]).unwrap();
    fs.sync().unwrap();
    let base = fs.into_device().into_image();
    let mut fs = Fs::mount(RecDev::new(base.clone()), MountOptions::default()).unwrap();
    fs.snapshot_create("save").unwrap();
    fs.write_file("/a", &vec![9; 65536]).unwrap();
    fs.sync().unwrap();
    fs.snapshot_delete("save").unwrap();
    let log = fs.into_device().log.into_inner();
    let mut rng = Rng::new(92);
    for cut in 0..=log.len() {
        for all in [true, false] {
            let img = crash_image(&base, &log, cut, &mut rng, all);
            let mut fs = Fs::mount(MemDevice::from_image(img), MountOptions::default()).unwrap();
            assert_fsck(&mut fs, "crash");
            let live = fs.read_file("/a").unwrap();
            assert!(live == vec![8; 65536] || live == vec![9; 65536]);
            match fs.snapshot_request("read save 0 0 /data/a", false, false) {
                Ok(data) => assert_eq!(data[10..], vec![8; 32768]),
                Err(Error::NotFound) => (),
                _ => panic!("bad snapshot"),
            }
        }
    }
}

#[test]
fn rollback_commit_retries_after_power_loss() {
    let mut fs = new_fs(4 * MIB);
    fs.write_file("/a", &vec![1; 65536]).unwrap();
    fs.snapshot_create("stable").unwrap();
    fs.write_file("/a", &vec![2; 65536]).unwrap();
    fs.write_file("/extra", b"recent").unwrap();
    let mut fs = recovery(fs);
    fs.schedule_rollback("stable").unwrap();
    let base = fs.into_device().into_image();
    let applied = Fs::mount(RecDev::new(base.clone()), MountOptions::default()).unwrap();
    let log = applied.into_device().log.into_inner();
    assert!(!log.is_empty());
    let mut rng = Rng::new(123);
    for cut in 0..=log.len() {
        for landed in [true, false] {
            let disk = MemDevice::from_image(crash_image(&base, &log, cut, &mut rng, landed));
            let mut fs = Fs::mount(disk, MountOptions::default()).unwrap();
            assert_eq!(fs.read_file("/a").unwrap(), vec![1; 65536]);
            assert_eq!(fs.resolve("/extra"), Err(Error::NotFound));
            fs.write_file("/next", b"survives").unwrap();
            let mut fs = remount(fs);
            assert_eq!(fs.read_file("/next").unwrap(), b"survives");
            assert_fsck(&mut fs, "rollback restart");
        }
    }
}

#[test]
fn bad_saved_data_refuses_rollback_without_touching_the_volume() {
    let mut fs = new_fs(4 * MIB);
    fs.write_file("/a", &vec![0x57; 8192]).unwrap();
    fs.snapshot_create("old").unwrap();
    fs.write_file("/a", b"live").unwrap();
    let mut fs = recovery(fs);
    fs.device().with_image(|img| {
        let block = img
            .chunks_exact_mut(4096)
            .find(|b| b.iter().all(|&x| x == 0x57))
            .unwrap();
        block[33] ^= 1;
    });
    fs.device().reset_counts();
    assert_eq!(fs.schedule_rollback("old"), Err(Error::Corrupt));
    assert_eq!(fs.device().counts().writes, 0);
    assert!(fs.is_read_only());
    assert!(!fs.fsck().unwrap().is_clean());
    assert_eq!(remount(fs).read_file("/a").unwrap(), b"live");
}

#[test]
fn deep_tree_and_snapshot_name_reuse() {
    let mut fs = new_fs(16 * MIB);
    for i in 0..400 {
        fs.write_file(&format!("/entry-{i}"), &vec![i as u8; 5000]).unwrap();
    }
    fs.write_file("/a", &vec![0xab; 70000]).unwrap();
    fs.snapshot_create("batch").unwrap();
    let chunk = fs.snapshot_request("read batch 0 0 /data/a", false, false).unwrap();
    let id = u64::from_le_bytes(chunk[..8].try_into().unwrap());
    for i in 0..400 {
        fs.remove(&format!("/entry-{i}")).unwrap();
    }
    fs.snapshot_create("after").unwrap();
    let mut fs = remount(fs);
    assert_fsck(&mut fs, "deep snapshot");
    fs.snapshot_delete("batch").unwrap();
    fs.snapshot_create("batch").unwrap();
    assert_eq!(
        fs.snapshot_request(&format!("read batch {id} 32768 /data/a"), false, false),
        Err(Error::NotFound)
    );
    assert_fsck(&mut fs, "deep pruned");
}
