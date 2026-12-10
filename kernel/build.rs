// Hands the linker script to rust-lld. Only the kernel binary is linked with it.
fn main() {
        println!("cargo:rerun-if-env-changed=YARIX_BUILD_ID");
        println!("cargo:rerun-if-env-changed=GITHUB_SHA");
        let id = std::env::var("YARIX_BUILD_ID").or_else(|_| std::env::var("GITHUB_SHA")).unwrap_or_else(|_| "development".into());
        assert!(id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c)));
        println!("cargo:rustc-env=YARIX_BUILD_ID={id}");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        return;
    }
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
        println!("cargo:rerun-if-env-changed=YARIX_WIFI_DIR");
        let mut firmware = Vec::new();
        let mut nvram = Vec::new();
        let mut revision = 0;
        if let Some(dir) = std::env::var_os("YARIX_WIFI_DIR") {
            let dir = std::path::PathBuf::from(dir);
            assert!(dir.is_absolute(), "YARIX_WIFI_DIR must be absolute");
            for (rev, chip) in [(1, "43436s"), (2, "43436")] {
                let path = dir.join(format!("brcmfmac{chip}-sdio.bin"));
                if !path.exists() {
                    continue;
                }
                assert_eq!(
                    revision, 0,
                    "supply one chip revision per firmware directory"
                );
                let vars = dir.join(format!(
                    "brcmfmac{chip}-sdio.raspberrypi,model-zero-2-w.txt"
                ));
                println!("cargo:rerun-if-changed={}", path.display());
                println!("cargo:rerun-if-changed={}", vars.display());
                firmware = std::fs::read(path).expect("Wi-Fi firmware");
                nvram = std::fs::read(vars).expect("Zero 2 W calibration");
                assert!(
                    (4..=512 * 1024).contains(&firmware.len())
                        && (1..=16384).contains(&nvram.len())
                );
                revision = rev;
            }
            assert_ne!(revision, 0, "missing Wi-Fi firmware");
        }
        for (name, data) in [
            ("wifi.bin", firmware),
            ("wifi.txt", nvram),
            ("wifi.rev", vec![revision]),
        ] {
            std::fs::write(out.join(name), data).expect("stage Wi-Fi firmware");
        }
        std::fs::write(out.join("bluetooth.hcd"), patch).expect("stage Bluetooth patch");
    }
}
