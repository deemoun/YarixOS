//! Build a fresh **test-only** data partition for the QEMU Classic controller.
fn main() {
    let path = std::env::args_os().nth(1).unwrap();
    let path = std::path::Path::new(&path);
    std::fs::File::create_new(path)
        .unwrap()
        .set_len((120001 - 2048) * 512)
        .unwrap();
    let dev = vibe_fs::host::FileDevice::open(path, false).unwrap();
    vibe_fs::format(
        &dev,
        &vibe_fs::FormatOptions {
            blocks: None,
            uuid: 42,
            time: 1,
        },
    )
    .unwrap();
    drop(dev);
    let mut fs = vibe_fs::host::open_image(path, false).unwrap();
    fs.mkdir_all("/.secrets").unwrap();
    let (parent, name) = fs.resolve_parent("/.secrets/bt_pin").unwrap();
    let ino = fs.create(parent, name, vibe_fs::Kind::File).unwrap();
    fs.write_at(ino, 0, b"938572").unwrap();
    fs.sync().unwrap();
}
