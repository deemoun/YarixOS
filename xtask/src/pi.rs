//! Separate firmware payloads. Never write a block device or the virt boot images.
use super::{kernel_image, parse, profile, root, userland};
use std::{fs, process::ExitCode};

pub fn stage(args: &[String]) -> Result<ExitCode, String> {
    let mut radios = false;
    let mut system = true;
    let mut kernel = true;
    let mut common = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--radios" => radios = true,
            "--release" => common.push(arg.clone()),
            "--kernel-only" if kernel => system = false,
            "--system-only" if system => kernel = false,
            _ => {
                return Err(
                    "usage: cargo xtask pi-zero-2w [--release] [--radios] [--kernel-only|--system-only]"
                        .into(),
                );
            }
        }
    }
    if radios && !kernel {
        return Err("--radios requires staging config.txt".into());
    }
    let o = parse(&common)?;
    let root = root();
    let target = root.join("target/pi-zero-2w");
    let out = target.join(profile(&o)).join("boot");
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // Concurrent test builds must never expose a truncated boot payload.
    let stage_file = |name: &str, write: &dyn Fn(&std::path::Path) -> Result<(), String>| {
        let tmp = out.join(format!(".{name}.{}.tmp", std::process::id()));
        let result =
            write(&tmp).and_then(|()| fs::rename(&tmp, out.join(name)).map_err(|e| e.to_string()));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    };
    if kernel {
        let bytes = kernel_image(&o, Some(&target))?;
        // The firmware loads system.img separately, beyond the kernel including BSS.
        let header = bytes.get(..64).ok_or("short ARM64 image")?;
        let size = u64::from_le_bytes(header[16..24].try_into().unwrap());
        if &header[56..60] != b"ARM\x64"
            || size < bytes.len() as u64
            || size > 0x08000000 - 0x200000
        {
            return Err("invalid Pi kernel layout".into());
        }
        stage_file("kernel8.img", &|tmp| {
            fs::write(tmp, &bytes).map_err(|e| e.to_string())
        })?;
        if radios {
            stage_file("yarix-radio.txt", &|tmp| {
                fs::write(tmp, "pi-wifi pi-bt\n").map_err(|e| e.to_string())
            })?;
        }
        stage_file("config.txt", &|tmp| {
            let mut config = fs::read_to_string(root.join("boards/pi-zero-2w/config.txt"))
                .map_err(|e| e.to_string())?;
            if radios {
                config=config.replace("dtoverlay=disable-bt","dtoverlay=miniuart-bt\ncore_freq=250\ncore_freq_min=250\ncmdline=yarix-radio.txt");
            }
            fs::write(tmp, config).map_err(|e| e.to_string())
        })?;
    }
    if system {
        stage_file("system.img", &|tmp| {
            userland::build_to(&root, o.release, tmp.to_owned()).map(|_| ())
        })?;
    }
    eprintln!(
        "Pi Zero 2 W boot files in {} (firmware and DTB separate)",
        out.display()
    );
    Ok(ExitCode::SUCCESS)
}
