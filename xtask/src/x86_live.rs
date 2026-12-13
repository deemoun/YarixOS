//! One removable-media ESP. Never reuse the ARM loader or a writable data disk.
mod bios;
mod iso;
use crate::{
    fat,
    gpt::{self, Guid, Partition},
};
use std::{
    fs,
    process::{Command, ExitCode},
};
const EFI: &str = "/EFI/BOOT/BOOTX64.EFI";
fn installed(toolchain: &str, target: &str) -> bool {
    Command::new("rustc")
        .args([toolchain, "--print", "target-libdir", "--target", target])
        .env("RUSTUP_AUTO_INSTALL", "0")
        .output()
        .is_ok_and(|o| {
            o.status.success()
                && std::path::Path::new(String::from_utf8_lossy(&o.stdout).trim()).is_dir()
        })
}
pub fn build(args: &[String]) -> Result<ExitCode, String> {
    media(args, false)
}
pub fn native(args: &[String]) -> Result<ExitCode, String> {
    media(args, true)
}
fn media(args: &[String], kernel: bool) -> Result<ExitCode, String> {
    let format = match args {
        [] => "iso",
        [flag] if flag == "--iso" => "iso",
        [flag] if flag == "--img" => "img",
        [flag] if flag == "--both" => "both",
        _ => return Err("usage: cargo xtask x86-live [--iso|--img|--both]".into()),
    };
    let root = crate::root();
    let dest = root.join(if kernel {
        "target/x86-native"
    } else {
        "target/x86-live"
    });
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let user_dir = dest.join("user");
    if kernel {
        native_programs(&user_dir)?;
    }
    let mut cmd = Command::new("cargo");
    let native = "x86_64-unknown-uefi";
    let coff = "x86_64-pc-windows-msvc";
    let (target, binary) = if installed("+1.100.1", native) {
        (native, "yarix-live.efi")
    } else {
        // Stable COFF fallback for offline hosts. Same x64 ABI, no Windows imports.
        let version = ["+1.100.1", "+1.100.0"]
            .into_iter()
            .find(|v| installed(v, coff))
            .ok_or("install the x64 target with rustup target add x86_64-unknown-uefi")?;
        cmd.arg(version).env_remove("CARGO_ENCODED_RUSTFLAGS").env(
            "RUSTFLAGS",
            concat!(
                "-C linker=rust-lld -C link-arg=/entry:efi_main ",
                "-C link-arg=/subsystem:efi_application ",
                "-C link-arg=/nodefaultlib -C link-arg=/timestamp:0"
            ),
        );
        (coff, "yarix-live.exe")
    };
    let binary = if kernel {
        if target == coff {
            "yarix-native.exe"
        } else {
            "yarix-native.efi"
        }
    } else {
        binary
    };
    cmd.arg("build");
    if kernel {
        cmd.args(["--bin", "yarix-native", "--features", "x86-native"])
            .env("YARIX_NATIVE_PROGRAMS", &user_dir);
    }
    cmd.current_dir(&root)
        .args([
            "--release",
            "--locked",
            "-p",
            if kernel { "yarixos-kernel" } else { "yarix-live" },
            "--target",
            target,
        ])
        .env("CARGO_TARGET_DIR", root.join("target"));
    if !cmd.status().map_err(|e| e.to_string())?.success() {
        return Err("x86 live build failed".into());
    }
    let app = fs::read(
        root.join("target")
            .join(target)
            .join("release")
            .join(binary),
    )
    .map_err(|e| e.to_string())?;
    let pe = u32::from_le_bytes(app.get(60..64).ok_or("short PE")?.try_into().unwrap()) as usize;
    let h = app.get(pe..pe + 152).ok_or("missing PE header")?;
    if &h[..6] != b"PE\0\0\x64\x86"
        || h[24..26] != [11, 2]
        || h[92..94] != [10, 0]
        || h[144..152] != [0; 8]
    {
        return Err("expected x64 EFI application".into());
    }
    let flags = cmd
        .get_envs()
        .find(|(k, _)| *k == "RUSTFLAGS")
        .and_then(|(_, v)| v)
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if !cmd
        .env("CARGO_TARGET_DIR", dest.join("legacy"))
        .args(["--features", "bios"])
        .env("RUSTFLAGS", format!("{flags} -C link-arg=/base:0x1000000"))
        .status()
        .map_err(|e| e.to_string())?
        .success()
    {
        return Err("BIOS build failed".into());
    }
    let bios = fs::read(
        dest.join("legacy")
            .join(target)
            .join("release")
            .join(binary),
    )
    .map_err(|e| e.to_string())?;
    // The BIOS copy includes zero-filled PE sections. The optical copy also
    // needs space for its FATs and directory entries.
    let bios_pe = u32::from_le_bytes(bios.get(60..64).ok_or("short BIOS PE")?.try_into().unwrap()) as usize;
    let image_size = bios.get(bios_pe + 80..bios_pe + 84).ok_or("short BIOS PE header")?;
    let bios_bytes = u32::from_le_bytes(image_size.try_into().unwrap()) as usize;
    let slot_mib = (bios_bytes.max(app.len() + (1 << 20)).div_ceil(1 << 20) as u64)
        .max(if kernel { 30 } else { 4 });
    // Allow room for the FATs as the embedded system image grows.
    let esp_mib = ((app.len() + app.len() / 32).div_ceil(1 << 20) as u64 + 2).max(64);
    let legacy_start = 1 + esp_mib;
    let optical_start = legacy_start + slot_mib;
    let sectors = (optical_start + slot_mib + 1) * 2048;
    let legacy = Partition {
        type_guid: Guid(0x21686148, 0x6449, 0x6e6f, *b"tNeedEFI"),
        guid: Guid::derived("Yarix BIOS"),
        first_lba: legacy_start * 2048,
        last_lba: optical_start * 2048 - 1,
        name: "BIOS boot".into(),
    };
    let esp = Partition {
        type_guid: gpt::ESP_TYPE,
        guid: Guid::derived("Yarix x64 ESP"),
        first_lba: 2048,
        last_lba: legacy_start * 2048 - 1,
        name: "EFI System".into(),
    };
    let mut fat = fat::Builder::new(esp_mib << 20, 2048, "YARIXLIVE");
    fat.add(EFI, app.clone())?;
    for name in ["OFL-Lato.txt", "OFL-SourceCodePro.txt", "OFL-Han.txt"] {
        fat.add(
            &format!("/licenses/{name}"),
            fs::read(root.join("assets/fonts").join(name)).map_err(|e| e.to_string())?,
        )?;
    }
    let (volume, _) = fat.build()?;
    let mut disk = vec![0; (sectors * 512) as usize];
    for (sector, data) in gpt::build(sectors, Guid::derived("Yarix x64 live"), &[esp, legacy]) {
        let off = (sector * 512) as usize;
        disk[off..off + data.len()].copy_from_slice(&data)
    }
    disk[1 << 20..(legacy_start as usize) << 20].copy_from_slice(&volume);
    bios::install(&mut disk, &bios, &dest, kernel, (legacy_start as usize) << 20, (slot_mib as usize) << 20)?;
    let parts = gpt::read(&disk)?;
    let p = parts.first().ok_or("no ESP")?;
    if p.type_guid != gpt::ESP_TYPE
        || fat::Reader::new(&disk[(p.first_lba * 512) as usize..((p.last_lba + 1) * 512) as usize])?
            .read(EFI)?
            != app
    {
        return Err("EFI readback failed".into());
    }
    save(&dest, "efi", &app)?;
    if format != "iso" {
        save(&dest, "img", &disk)?
    }
    if format != "img" {
        iso::overlay(
            &mut disk,
            (optical_start as usize) << 20,
            (slot_mib as usize) << 20,
            &app,
        )?;
        gpt::read(&disk)?;
        save(&dest, "iso", &disk)?;
    }
    Ok(ExitCode::SUCCESS)
}
fn save(dest: &std::path::Path, ext: &str, disk: &[u8]) -> Result<(), String> {
    use yarixos_crypto::hash::{Hash, Sha256};
    let name = format!("YarixOS-x86_64.{ext}");
    let path = dest.join(&name);
    let tmp = path.with_extension(format!("{ext}.{}.tmp", std::process::id()));
    fs::write(&tmp, disk)
        .and_then(|_| fs::rename(&tmp, &path))
        .map_err(|e| e.to_string())?;
    let sum: String = Sha256::digest(disk)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    fs::write(
        dest.join(format!("{name}.sha256")),
        format!("{sum}  {name}\n"),
    )
    .map_err(|e| e.to_string())?;
    println!("x86-64 live image {}", path.display());
    Ok(())
}

fn native_programs(dest: &std::path::Path) -> Result<(), String> {
    let (version, target) = ["+1.100.1", "+1.100.0"]
        .into_iter()
        .find_map(|version| {
            ["x86_64-unknown-none", "x86_64-unknown-linux-gnu"]
                .into_iter()
                .find(|target| installed(version, target))
                .map(|target| (version, target))
        })
        .ok_or("install x86_64-unknown-none for the native userspace build")?;
    let flags = "--cfg yarix_freestanding -C linker=rust-lld -C linker-flavor=ld.lld -C relocation-model=static -C code-model=large -C no-redzone=yes -C panic=abort -C link-arg=-static -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=separate-code -C link-arg=--image-base=0x400000000 -C link-arg=--strip-all";
    let root = crate::root();
    let programs = crate::userland::programs(&root, false)?;
    let flags = if target.ends_with("linux-gnu") {
        format!("{flags} -Aexplicit_builtin_cfgs_in_flags --cfg target_os=\"none\"")
    } else {
        flags.to_owned()
    };
    let mut cmd = Command::new("cargo");
    cmd.args([
        version,
        "build",
        "--release",
        "--locked",
        "--target",
        target,
    ]);
    for p in &programs {
        cmd.args(["-p", p]);
    }
    let status = cmd
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env("RUSTFLAGS", &flags)
        .env("CARGO_TARGET_DIR", dest)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("native userspace build failed".into());
    }
    let mut files = Vec::new();
    crate::userland::add_programs(
        &root,
        &dest.join(target).join("release"),
        &programs,
        &mut files,
    )?;
    crate::userland::add_shared_tools(
        &root,
        &dest.join(target).join("release"),
        &mut files,
        |cmd| {
            cmd.env("YARIX_RUST_TARGET", target)
                .env("YARIX_C_TARGET", "x86_64-none-elf")
                .env("YARIX_C_BUILD_DIR", dest.join("c-sdk"))
                .env("RUSTUP_TOOLCHAIN", &version[1..])
                .env_remove("CARGO_ENCODED_RUSTFLAGS")
                .env("RUSTFLAGS", &flags);
        },
    )?;
    if let Some(roots) = crate::tlsserve::image_roots(&root, &dest.join("roots.txt"))? {
        files.push(("etc/ssl/roots.bin".into(), roots));
    }
    crate::userland::add_linux_shell(&root,"x86_64",&mut files)?;
    crate::userland::add_featherpad(&root, "x86_64", &mut files)?;
    crate::userland::add_focuswriter(&root, "x86_64", &mut files)?;
    crate::manuals::install(&mut files)?;
    fs::write(dest.join("system.img"), crate::userland::pack(&files)).map_err(|e| e.to_string())?;
    Ok(())
}
