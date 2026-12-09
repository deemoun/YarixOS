// Hands the linker script to rust-lld. Only the kernel binary is linked with it.
fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    println!("cargo:rustc-link-arg-bins=-T{dir}/linker.ld");
    println!("cargo:rustc-link-arg-bins=--no-dynamic-linker");
    println!("cargo:rerun-if-changed=linker.ld");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_PI_ZERO_2W").is_some() {
        println!("cargo:rerun-if-env-changed=YARIX_BT_HCD");
        let mut patch = Vec::new();
        if let Some(path) = std::env::var_os("YARIX_BT_HCD") {
            let path = std::path::PathBuf::from(path);
            assert!(
                path.is_absolute(),
                "YARIX_BT_HCD requires an absolute file path"
            );
            println!("cargo:rerun-if-changed={}", path.display());
            let len = path.metadata().expect("Bluetooth patch metadata").len();
            assert!((3..=524288).contains(&len), "invalid Bluetooth patch size");
            patch = std::fs::read(path).expect("Bluetooth patch");
            let mut rest = patch.as_slice();
            while !rest.is_empty() {
                assert!(
                    rest.len() >= 3 && rest[1] == 0xfc,
                    "invalid Broadcom HCD record"
                );
                rest = rest
                    .get(3 + rest[2] as usize..)
                    .expect("truncated HCD record");
            }
        }
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        std::fs::write(out.join("bluetooth.hcd"), patch).expect("stage Bluetooth patch");
    }
}
