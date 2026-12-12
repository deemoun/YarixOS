//! Installer target inspection uses the same physical disk identities as Disk Partitioner.
use alloc::{format, string::String, vec::Vec};
use yarix_fs::gpt;
use yarix_sdk::{
    prelude::*,
    ui::{ListItem, VecModel},
};
use yarixos_rt::{abi::hardware::DISK, process, sys, sysinfo};

#[derive(Clone)]
enum Msg {
    Select(usize),
    Close,
    Mode(usize),
    Install,
    Done(Result<String, String>),
}
struct Installer {
    details: WidgetId,
    descriptions: Vec<String>,
    source: WidgetId,
    destination: WidgetId,
    action: WidgetId,
    mode: usize,
    cx: Context<Msg>,
    busy: bool,
}
impl App for Installer {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Select(i) => {
                if let Some(text) = self.descriptions.get(i) {
                    ui.set_text(self.details, text);
                }
            }
            Msg::Mode(mode) if !self.busy => {
                self.mode = mode;
                ui.set_text(
                    self.source,
                    if mode == 0 {
                        "/shared/YarixOS-x86_64.efi"
                    } else {
                        "/shared/YarixOS-x86_64.iso"
                    },
                );
                ui.set_text(
                    self.destination,
                    if mode == 0 {
                        ""
                    } else {
                        "/data/home/yarixos-installed.img"
                    },
                );
                ui.set_text(
                    self.details,
                    if mode == 0 {
                        "Enter the mount path of a writable EFI System Partition."
                    } else {
                        "Enter a new disk image path. Existing files are protected."
                    },
                );
            }
            Msg::Install if !self.busy => {
                let source = String::from(ui.text(self.source).trim());
                let dest = String::from(ui.text(self.destination).trim());
                if dest.is_empty() || source.is_empty() {
                    ui.set_text(self.details, "Enter the source and destination.");
                    return;
                }
                let mode = self.mode;
                self.busy = true;
                ui.set_enabled(self.action, false);
                ui.set_text(self.details, "Installing…");
                if let Err(e) = self.cx.background(
                    move || {
                        if mode == 0 {
                            install_side_by_side(&source, &dest)
                        } else {
                            install_image(&source, &dest, mode == 2)
                        }
                    },
                    |r| Msg::Done(r.map_err(crate::image::err).and_then(|r| r)),
                ) {
                    self.update(ui, Msg::Done(Err(crate::image::err(e))));
                }
            }
            Msg::Done(result) => {
                self.busy = false;
                ui.set_enabled(self.action, true);
                ui.set_text(
                    self.details,
                    &result.unwrap_or_else(|e| format!("Install failed: {e}")),
                );
            }
            Msg::Close if !self.busy => ui.close(),
            _ => {}
        }
    }
}

pub(super) fn show() -> i32 {
    let cap = process::take_startup_handle_of_type(yarixos_rt::abi::obj::RESOURCE);
    let mut choices = Vec::new();
    let mut descriptions = Vec::new();
    let mut add = |name: &str, info: String| {
        choices.push(ListItem::new(name));
        descriptions.push(info);
    };
    match (cap, sysinfo::hardware_nodes()) {
        (Some(cap), Ok(nodes)) => {
            for node in nodes.iter().filter(|n| n.device.category == DISK) {
                let d = &node.device;
                let name =
                    core::str::from_utf8(d.name.split(|b| *b == 0).next().unwrap_or_default())
                        .unwrap_or("Disk");
                if d.first != 512 {
                    add(
                        name,
                        "Installer inspection requires 512-byte logical sectors.".into(),
                    );
                    continue;
                }
                let parts = gpt::read_indexed(d.blocks, |offset, buf| {
                    sys::disk_read(cap.raw(), node.id as u32, offset / 512, buf)
                        .map_err(|e| format!("Disk read failed: {e}"))
                });
                match parts {
                    Ok(parts) if !parts.is_empty() => {
                        for (slot, p) in parts {
                            let mib = (p.last_lba - p.first_lba + 1) / 2048;
                            let role = if p.type_guid == gpt::ESP_TYPE {
                                "EFI System Partition. An EFI loader belongs here."
                            } else if p.type_guid == gpt::YARIX_DATA_TYPE {
                                "YarixOS data partition. It needs a valid yarix-fs filesystem to mount as /data."
                            } else {
                                "Other partition type. YarixOS cannot use it directly as persistent /data."
                            };
                            add(
                                &format!("{name}   #{slot}   {}   ({mib} MiB)", p.name),
                                role.into(),
                            );
                        }
                    }
                    Ok(_) => add(name, "Empty GPT partition table.".into()),
                    Err(reason) => add(name, format!("GPT partitions unavailable. {reason}")),
                }
            }
        }
        _ => add(
            "Disk inventory unavailable",
            "Open Installer from the desktop menu for disk access.".into(),
        ),
    }
    run(
        WindowOptions::new("YarixOS Installer", 760, 560).app("Installer", Icon::Drive),
        move |ui, cx| {
            let mut details = WidgetId::NONE;
            let mut source = WidgetId::NONE;
            let mut destination = WidgetId::NONE;
            let mut action = WidgetId::NONE;
            ui.build(|b| {
                b.column().fill().padding(16).spacing(10).children(|b| {
                    b.heading("Installation target");
                    b.label("Select a partition to inspect its role.");
                    b.list(VecModel { items: choices })
                        .fill()
                        .on_select(Msg::Select);
                    b.dropdown(
                        &[
                            "Keep existing loader — add YarixOS EFI file",
                            "Native UEFI — new disk image",
                            "Native legacy BIOS — new disk image",
                        ],
                        0,
                    )
                    .on_select(Msg::Mode);
                    b.label("Source release file");
                    b.text_field("/shared/YarixOS-x86_64.efi").bind(&mut source);
                    b.label(
                        "Destination (mounted ESP for existing loader, new image path otherwise)",
                    );
                    b.text_field("").bind(&mut destination);
                    b.label(if descriptions.is_empty() {
                        "No disks detected."
                    } else {
                        "Choose a partition above."
                    })
                    .bind(&mut details);
                    b.button("Install").on_click(Msg::Install).bind(&mut action);
                    b.button("Close").on_click(Msg::Close);
                });
            });
            Installer {
                details,
                descriptions,
                source,
                destination,
                action,
                mode: 0,
                cx: cx.clone(),
                busy: false,
            }
        },
    )
}

/// Build an installed disk using the native payload from the release ISO.
/// BIOS second stage addresses are tied to the source payload's absolute LBA.
pub(super) fn install_image(source: &str, destination: &str, bios: bool) -> crate::image::Result<String> {
    use crate::image::{Slice, err, guid, read};
    use yarixos_rt::fs::{self, File};
    let input = File::open(source).map_err(err)?;
    let bytes = input.metadata().map_err(err)?.len();
    let parts = gpt::read_at(bytes / 512, |at, buf| read(&input, at, buf))?;
    let kind = if bios {
        gpt::Guid(0x21686148, 0x6449, 0x6e6f, *b"tNeedEFI")
    } else {
        gpt::ESP_TYPE
    };
    let mut payload = parts
        .into_iter()
        .find(|p| {
            p.type_guid == kind
                && p.guid == gpt::Guid::derived(if bios { "Yarix BIOS" } else { "Yarix x64 ESP" })
        })
        .ok_or("Choose the YarixOS x86-64 release ISO")?;
    if payload.first_lba < 2048 {
        return Err("Unexpected boot partition location".into());
    }
    payload.guid = guid()?;
    let first = (payload.last_lba + 1).div_ceil(2048) * 2048;
    let data = gpt::Partition {
        type_guid: gpt::YARIX_DATA_TYPE,
        guid: guid()?,
        name: "YarixOS data".into(),
        first_lba: first,
        last_lba: first + 64 * 2048 - 1,
    };
    let sectors = data.last_lba + 34;
    let disk_id = guid()?;
    let out = File::create_new(destination).map_err(err)?;
    let result = (|| {
        out.set_len(sectors * 512).map_err(err)?;
        let mut buf = alloc::vec![0; 65536];
        let mut at = payload.first_lba * 512;
        let end = (payload.last_lba + 1) * 512;
        while at < end {
            let n = (end - at).min(buf.len() as u64) as usize;
            read(&input, at, &mut buf[..n])?;
            if buf[..n].iter().any(|&b| b != 0) {
                out.write_all_at(&buf[..n], at).map_err(err)?;
            }
            at += n as u64;
        }
        let volume = Slice {
            file: &out,
            start: first * 512,
            len: 64 << 20,
        };
        yarix_fs::format(
            &volume,
            &yarix_fs::FormatOptions {
                uuid: u64::from_le_bytes(data.guid.bytes()[..8].try_into().unwrap()),
                ..Default::default()
            },
        )
        .map_err(|e| format!("Format failed: {e:?}"))?;
        let layout = [payload, data];
        for (lba, block) in gpt::build(sectors, disk_id, &layout) {
            out.write_all_at(&block, lba * 512).map_err(err)?;
        }
        if bios {
            for (off, len) in [(65536, 2048), (0, 440)] {
                read(&input, off, &mut buf[..len])?;
                out.write_all_at(&buf[..len], off).map_err(err)?;
            }
        }
        out.sync_all().map_err(err)?;
        if gpt::read_at(sectors, |at, buf| read(&out, at, buf))? != layout {
            return Err("Partition verification failed".into());
        }
        Ok(format!(
            "Installed to {destination} with 64 MiB of persistent data."
        ))
    })();
    drop(out);
    if result.is_err() {
        fs::remove_file(destination).map_err(err)?;
    }
    result
}

fn install_side_by_side(source: &str, mount: &str) -> crate::image::Result<String> {
    use crate::image::{err, read};
    use yarixos_rt::fs::{self, File};
    let mounts = yarixos_app::storage::volumes().map_err(err)?;
    let vol = mounts
        .iter()
        .find(|v| v.path == mount)
        .ok_or("Choose the root of a mounted FAT EFI System Partition")?;
    if vol.stats.read_only()
        || !vol.stats.name.to_ascii_lowercase().contains("fat")
        || vol.stats.name.to_ascii_lowercase().contains("exfat")
    {
        return Err("The EFI System Partition must be mounted as writable FAT".into());
    }
    let f = File::open(source).map_err(err)?;
    let mut header = [0; 64];
    read(&f, 0, &mut header)?;
    if &header[..2] != b"MZ" {
        return Err("Expected an x86-64 EFI application".into());
    }
    let pe = u32::from_le_bytes(header[60..64].try_into().unwrap()) as u64;
    let mut nt = [0; 96];
    read(&f, pe, &mut nt)?;
    if &nt[..6] != b"PE\0\0\x64\x86" || nt[24..26] != [11, 2] || nt[92..94] != [10, 0] {
        return Err("Expected an x86-64 EFI application".into());
    }
    let dir = format!("{mount}/EFI/YarixOS");
    fs::create_dir_all(&dir).map_err(err)?;
    let path = format!("{dir}/YarixOS.efi");
    let out = File::create_new(&path).map_err(err)?;
    let result = (|| {
        let mut buf = alloc::vec![0;65536];
        let mut remaining = f.metadata().map_err(err)?.len();
        while remaining > 0 {
            let n = remaining.min(buf.len() as u64) as usize;
            f.read_exact(&mut buf[..n]).map_err(err)?;
            out.write_all(&buf[..n]).map_err(err)?;
            remaining -= n as u64;
        }
        out.sync_all().map_err(err)?;
        Ok(format!(
            "Added {path}. Select this file in your EFI boot manager."
        ))
    })();
    drop(out);
    if result.is_err() {
        fs::remove_file(&path).map_err(err)?;
    }
    result
}
