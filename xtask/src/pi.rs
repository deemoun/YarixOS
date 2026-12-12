//! Separate firmware payloads. Never write a block device or the virt boot images.
use super::{kernel_image, parse, profile, root, userland};
use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use yarixos_abi::card;
struct Board {
    id: &'static str,
    dtb: &'static str,
    firmware: &'static [&'static str],
    storage: &'static str,
}
const ZERO2: Board = Board {
    id: "pi-zero-2w",
    dtb: "bcm2710-rpi-zero-2-w.dtb",
    firmware: &["bootcode.bin", "start.elf", "fixup.dat"],
    storage: "pi-sdhost data=sd2",
};

pub fn stage(args: &[String]) -> Result<ExitCode, String> {
    let board = &ZERO2;
    let mut image = false;
    let mut firmware = None;
    let mut radios = false;
    let mut gadget = false;
    let mut system = true;
    let mut kernel = true;
    let mut common = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--image" => image = true,
            "--firmware" => {
                firmware = Some(PathBuf::from(
                    it.next().ok_or("missing firmware directory")?,
                ))
            }
            "--radios" => radios = true,
            "--gadget" => gadget = true,
            "--release" => common.push(arg.clone()),
            "--kernel-only" if kernel => system = false,
            "--system-only" if system => kernel = false,
            _ => {
                return Err(
                    "usage: cargo xtask pi-zero-2w [--release] [--radios] [--gadget] [--image --firmware DIR] [--kernel-only|--system-only]"
                        .into(),
                );
            }
        }
    }
    if image && (!kernel || !system) {
        return Err("--image requires a complete build".into());
    }
    if !image && firmware.is_some() {
        return Err("--firmware requires --image".into());
    }
    let fw = if image {
        let dir = firmware
            .or_else(|| std::env::var_os("YARIX_PI_FIRMWARE").map(PathBuf::from))
            .ok_or(
                "provide a Pi firmware boot directory with --firmware DIR or YARIX_PI_FIRMWARE",
            )?;
        Some(firmware_files(board, &dir, radios)?)
    } else {
        None
    };
    if (radios || gadget) && !kernel {
        return Err("--radios or --gadget requires staging config.txt".into());
    }
    let o = parse(&common)?;
    let root = root();
    let target = root.join("target").join(board.id);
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
        if gadget {
            stage_file("yarix-usb.txt", &|tmp| {
                fs::write(
                    tmp,
                    if radios {
                        "pi-gadget pi-wifi pi-bt\n"
                    } else {
                        "pi-gadget\n"
                    },
                )
                .map_err(|e| e.to_string())
            })?;
        } else if radios {
            stage_file("yarix-radio.txt", &|tmp| {
                fs::write(tmp, "pi-wifi pi-bt\n").map_err(|e| e.to_string())
            })?;
        }
        stage_file("config.txt", &|tmp| {
            let mut config =
                fs::read_to_string(root.join("boards").join(board.id).join("config.txt"))
                    .map_err(|e| e.to_string())?;
            if radios {
                config = config.replace(
                    "dtoverlay=disable-bt",
                    "dtoverlay=miniuart-bt\ncore_freq=250\ncore_freq_min=250\ncmdline=yarix-radio.txt",
                );
            }
            if gadget {
                config = config
                    .lines()
                    .filter(|line| !line.starts_with("cmdline="))
                    .collect::<Vec<_>>()
                    .join("\n");
                config.push_str("\ncmdline=yarix-usb.txt\n");
            }
            fs::write(tmp, config).map_err(|e| e.to_string())
        })?;
    }
    if system {
        stage_file("system.img", &|tmp| {
            userland::build_to(&root, o.release, tmp.to_owned()).map(|_| ())
        })?;
    }
    if gadget {
        let viewer = out.parent().unwrap().join("Connect.html");
        fs::copy(
            root.join("boards").join(board.id).join("Connect.html"),
            &viewer,
        )
        .map_err(|e| e.to_string())?;
        eprintln!(
            "Trusted hosts only. Open {} in Chrome or Edge to connect.",
            viewer.display()
        );
    }
    if let Some(files) = fw {
        let dest = out.parent().unwrap().join("yarix-sd.img");
        let tmp = dest.with_extension(format!("{}.tmp", std::process::id()));
        let result = pack(board, &out, files, radios, gadget, &tmp)
            .and_then(|_| fs::rename(&tmp, &dest).map_err(|e| e.to_string()));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        eprintln!("SD card image {}", dest.display());
    }
    eprintln!(
        "Pi Zero 2 W boot files in {} (firmware and DTB separate)",
        out.display()
    );
    Ok(ExitCode::SUCCESS)
}

type Files = Vec<(String, Vec<u8>)>;
fn firmware_files(board: &Board, dir: &Path, radios: bool) -> Result<Files, String> {
    let overlay = if radios {
        "overlays/miniuart-bt.dtbo"
    } else {
        "overlays/disable-bt.dtbo"
    };
    board
        .firmware
        .iter()
        .copied()
        .chain([board.dtb, overlay])
        .map(|name| {
            let p = dir.join(name);
            let meta = fs::metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            if !meta.is_file() || !(1..=16 << 20).contains(&meta.len()) {
                return Err(format!("invalid firmware file {name}"));
            }
            let bytes = fs::read(&p).map_err(|e| e.to_string())?;
            if (name.ends_with(".dtb") || name.ends_with(".dtbo"))
                && !bytes.starts_with(&0xd00dfeedu32.to_be_bytes())
            {
                return Err(format!("bad device tree header in {name}"));
            }
            Ok((name.into(), bytes))
        })
        .collect()
}

fn pack(
    board: &Board,
    boot: &Path,
    mut files: Files,
    radios: bool,
    gadget: bool,
    path: &Path,
) -> Result<(), String> {
    for name in ["kernel8.img", "system.img"] {
        files.push((
            name.into(),
            fs::read(boot.join(name)).map_err(|e| e.to_string())?,
        ));
    }
    let config = fs::read_to_string(boot.join("config.txt")).map_err(|e| e.to_string())?;
    let config = config
        .lines()
        .filter(|l| !l.starts_with("cmdline="))
        .collect::<Vec<_>>()
        .join("\n");
    files.push((
        "config.txt".into(),
        format!("{config}\ncmdline=cmdline.txt\ndevice_tree={}\n", board.dtb).into_bytes(),
    ));
    let radio = if radios { " pi-wifi pi-bt" } else { "" };
    files.push((
        "cmdline.txt".into(),
        format!(
            "{}{radio}{}\n",
            board.storage,
            if gadget { " pi-gadget" } else { "" }
        )
        .into_bytes(),
    ));
    let mut fat = crate::fat::Builder::new(
        u64::from(card::DATA - card::BOOT) * 512,
        card::BOOT,
        "YARIXBOOT",
    );
    for (name, bytes) in files {
        fat.add(&name, bytes)?
    }
    let (volume, _) = fat.build()?;
    let write = || -> std::io::Result<()> {
        let mut f = fs::File::create_new(path)?;
        f.set_len(u64::from(card::SECTORS) * 512)?;
        f.write_all(&card::mbr())?;
        f.seek(SeekFrom::Start(u64::from(card::BOOT) * 512))?;
        f.write_all(&volume)?;
        f.sync_all()
    };
    write().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_roundtrip() {
        let dir = std::env::temp_dir().join(format!("yarix-card-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("overlays")).unwrap();
        assert!(firmware_files(&ZERO2, &dir, true).is_err());
        for file in [
            "kernel8.img",
            "system.img",
            "bootcode.bin",
            "start.elf",
            "fixup.dat",
            ZERO2.dtb,
            "overlays/miniuart-bt.dtbo",
        ] {
            fs::write(dir.join(file), 0xd00dfeedu32.to_be_bytes()).unwrap();
        }
        fs::write(dir.join("config.txt"), "cmdline=yarix-radio.txt\n").unwrap();
        let path = dir.join("test.img");
        pack(
            &ZERO2,
            &dir,
            firmware_files(&ZERO2, &dir, true).unwrap(),
            true,
            true,
            &path,
        )
        .unwrap();
        let mut f = fs::File::open(path).unwrap();
        use std::io::Read;
        let mut sector = [0; 512];
        f.read_exact(&mut sector).unwrap();
        assert_eq!(sector, card::mbr());
        assert_eq!(f.metadata().unwrap().len(), 256 << 20);
        let mut buf = vec![0; 64 << 20];
        f.seek(SeekFrom::Start(2048 * 512)).unwrap();
        f.read_exact(&mut buf).unwrap();
        let reader = crate::fat::Reader::new(&buf).unwrap();
        assert_eq!(
            reader.read("cmdline.txt").unwrap(),
            b"pi-sdhost data=sd2 pi-wifi pi-bt pi-gadget\n"
        );
        for file in [
            ZERO2.dtb,
            "overlays/miniuart-bt.dtbo",
            "kernel8.img",
            "system.img",
        ] {
            assert_eq!(reader.read(file).unwrap(), 0xd00dfeedu32.to_be_bytes());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
