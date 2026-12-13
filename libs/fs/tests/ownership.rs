mod common;
use common::*;
use yarix_fs::Error;

#[test]
fn persistent_ids_and_access() {
    let mut fs = new_fs(16 * MIB);
    let i = fs.write_file("doc", b"private").unwrap();
    fs.as_user(1000, |fs| {
        assert_eq!(fs.chown(i, Some(0), None), Err(Error::Access));
        fs.chown(i, None, Some(1001)).unwrap();
        fs.set_mode(i, 0o640).unwrap();
    });
    fs.as_user(0, |fs| fs.chown(i, Some(90000), None)).unwrap();
    fs.snapshot_create("before").unwrap();
    let mut fs = remount(fs);
    let s = fs.stat(i).unwrap();
    assert_eq!((s.uid, s.gid), (90000, 1001));
    fs.as_user(1000, |fs| {
        assert_eq!(fs.read_file("doc").unwrap(), b"private");
        assert_eq!(fs.write_file("doc", b"bad"), Err(Error::Access));
        assert_eq!(fs.set_mode(i, 0o777), Err(Error::Access));
    });
    fs.as_user(65534, |fs| assert_eq!(fs.read_file("doc"), Err(Error::Access)));
    fs.as_user(0, |fs| fs.chown(i, Some(1000), Some(1000))).unwrap();
    let mut fs = remount(fs);
    assert_eq!(fs.stat(i).unwrap().uid, 1000);
    assert_fsck(&mut fs, "owner transitions");
}
#[test]
fn shared_directory() {
    let mut fs = new_fs(8 * MIB);
    let d = fs.mkdir_all("work").unwrap();
    fs.as_user(1000, |fs| {
        fs.chown(d, None, Some(1001)).unwrap();
        fs.set_mode(d, 0o3777).unwrap();
        fs.write_file("work/first", b"a").unwrap();
    });
    fs.as_user(65534, |fs| {
        let i = fs.write_file("work/mine", b"b").unwrap();
        let s = fs.stat(i).unwrap();
        assert_eq!((s.uid, s.gid), (65534, 1001));
        assert_eq!(fs.remove("work/first"), Err(Error::Access));
        assert_eq!(fs.rename_path("work/mine", "work/first"), Err(Error::Access));
    });
    fs.set_mode(d, 0o700).unwrap();
    fs.as_user(65534, |fs| assert_eq!(fs.resolve("work/mine"), Err(Error::Access)));
    assert_fsck(&mut fs, "sticky");
}

#[test]
fn local_accounts_acl_and_attributes() {
    let mut fs = new_fs(16 * MIB);
    let ino = fs.write_file("report", b"hello").unwrap();
    fs.set_mode(ino, 0o640).unwrap();
    fs.as_user(1000, |fs| {
        assert_eq!(
            fs.snapshot_request("accounts useradd alice", false, false),
            Err(Error::Access)
        );
    });
    for request in [
        "groupadd staff",
        "useradd alice",
        "usermod -aG staff alice",
        "sudoers allow alice",
    ] {
        fs.as_user(0, |fs| {
            fs.snapshot_request(&format!("accounts {request}"), false, false)
        })
        .unwrap();
    }
    fs.as_user(1000, |fs| {
        for request in [
            "setfacl -m g:staff:r-- /data/report",
            "setfattr -n user.label -v draft /data/report",
        ] {
            fs.snapshot_request(&format!("accounts {request}"), false, false)
                .unwrap();
        }
    });
    let mut fs = remount(fs);
    fs.as_user(1003, |fs| {
        let i = fs.resolve("users/alice").unwrap();
        assert_eq!(fs.stat(i).unwrap().mode, 0o700);
        fs.write_file("users/alice/own", b"private").unwrap();
        assert_eq!(fs.read_file("report").unwrap(), b"hello");
        assert_eq!(fs.write_file("report", b"oops"), Err(Error::Access));
        assert_eq!(
            fs.snapshot_request("accounts getfattr /data/report", false, false)
                .unwrap(),
            b"user.label draft\n"
        );
        assert_eq!(
            fs.snapshot_request("accounts setfacl -m u:alice:rwx /data/report", false, false),
            Err(Error::Access)
        );
    });
    fs.as_user(0, |fs| {
        fs.snapshot_request("accounts userdel alice", false, false).unwrap();
        fs.snapshot_request("accounts useradd bob", false, false).unwrap();
    });
    let mut fs = remount(fs);
    let home = fs.resolve("users/bob").unwrap();
    assert_eq!(fs.stat(home).unwrap().uid, 1004);
    fs.as_user(1004, |fs| {
        assert_eq!(fs.read_file("users/alice/own"), Err(Error::Access))
    });
    assert_fsck(&mut fs, "persistent account catalog");
}
