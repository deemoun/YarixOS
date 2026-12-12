#![no_std]
#![no_main]
extern crate alloc;
mod backup;
mod check;
mod resize;
mod formats;
mod eject;
mod image;
mod installer;
use alloc::{format, string::String, vec::Vec};
use image::{Spec, TYPES};
use yarix_sdk::{
    prelude::*,
    ui::{Align, Column, ListItem, PanelStyle, Tone, VecModel},
};
use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog, MessageBox};
yarix_sdk::entry!(main);
#[derive(Clone)]
enum Msg {
    VolumeSelect(usize),
    OpenSelected,
    PhysicalPreview,
    PhysicalResult(Physical, u64, bool, image::Result<u64>),
    PhysicalConfirm(Option<usize>),
    CheckVolume,
    Checked(image::Result<String>),
    Dismiss,
    OpenVolume(usize),
    BackupKind(usize),
    BackupSelect(usize),
    BackupBrowse(bool),
    BackupPath(bool, Option<String>),
    Backup,
    ApplyResize(Option<usize>),
    BackupDone(image::Result<String>),
    Page(usize),
    Refresh,
    Inventory(Storage),
    Dialog(DialogMsg),
    Browse(bool),
    Path(Option<String>),
    Source(Option<String>),
    Kind(usize),
    Select(usize),
    Add,
    Remove,
    Create,
    Inspect,
    Done(image::Result<Vec<String>>),
}
impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Self {
        Self::Dialog(m)
    }
}
struct AppState {
    dialogs: Dialogs<Msg>,
    cx: Context<Msg>,
    specs: Vec<Spec>,
    kind: usize,
    selected: Option<usize>,
    busy: bool,
    backup_page: WidgetId,
    pending_resize: Option<(String, usize, u64)>,
    resize_slot: WidgetId,
    resize_mib: WidgetId,
    resize_options: WidgetId,
    backup_source: WidgetId,
    backup_dest: WidgetId,
    backup_status: WidgetId,
    backup_start: WidgetId,
    backup_mode: usize,
    backup_busy: bool,
    disk_ids: Vec<Option<u32>>,
    targets: Vec<Option<Physical>>,
    target: Option<Physical>,
    confirmation: Option<(Physical,u64,u64)>,
    physical_size: WidgetId,
    physical_button: WidgetId,
    physical_busy: bool,
    authority: Option<alloc::sync::Arc<yarixos_rt::Handle>>,
    current: WidgetId,
    planner: WidgetId,
    inventory: WidgetId,
    mounts: WidgetId,
    open_volume: WidgetId,
    check_volume: WidgetId,
    checking: bool,
    selected_volume: Option<usize>,
    volume_paths: Vec<String>,
    refresh: WidgetId,
    path: WidgetId,
    source: WidgetId,
    list: WidgetId,
    capacity: WidgetId,
    name: WidgetId,
    summary: WidgetId,
    status: WidgetId,
    add: WidgetId,
    remove: WidgetId,
    create: WidgetId,
    inspect: WidgetId,
    details: WidgetId,
}
impl AppState {
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let n = WidgetId::NONE;
        let mut app = Self {
            dialogs: Dialogs::new(),
            cx: cx.clone(),
            specs: Vec::new(),
            kind: 0,
            selected: None,
            busy: false,
            backup_page: n,
            pending_resize: None, resize_slot: n, resize_mib: n, resize_options: n,
            backup_source: n,
            backup_dest: n,
            backup_status: n,
            backup_start: n,
            backup_mode: 0,
            backup_busy: false,
            disk_ids: Vec::new(), targets:Vec::new(),target:None,confirmation:None,
            physical_size:n,physical_button:n,physical_busy:false,
            authority: yarixos_rt::process::take_startup_handle_of_type(
                yarixos_rt::abi::obj::RESOURCE,
            )
            .map(alloc::sync::Arc::new),
            current: n,
            planner: n,
            inventory: n,
            mounts: n,
            open_volume: n,
            check_volume: n,
            checking: false,
            selected_volume: None,
            volume_paths: Vec::new(),
            refresh: n,
            path: n,
            source: n,
            list: n,
            capacity: n,
            name: n,
            summary: n,
            status: n,
            add: n,
            remove: n,
            create: n,
            inspect: n,
            details: n,
        };
        ui.build(|b| {
            b.column().fill().align_items(Align::Stretch).children(|b| {
                b.tabs(&["Current storage", "Disk image planner", "Backup / resize"], 0)
                    .on_select(Msg::Page);
                app.current = b.column().fill().padding(14).spacing(10).children(|b| {
                    b.row().spacing(10).children(|b| {
                        b.heading("Disks and partitions").fill();
                        b.label("New size (MiB)");
                        b.text_field("").width(70).script_id("physical-size").bind(&mut app.physical_size);
                        b.button("Preview resize").on_click(Msg::PhysicalPreview).bind(&mut app.physical_button);
                        b.button("Refresh")
                            .on_click(Msg::Refresh)
                            .bind(&mut app.refresh);
                    });
                    b.list(VecModel::new())
                        .columns(alloc::vec![
                            Column::flex("Disk / partition", 2),
                            Column::flex("Type", 1),
                            Column::fixed("Capacity", 110)
                        ])
                        .header(true)
                        .fill()
                        .on_select(Msg::BackupSelect)
                        .script_id("inventory")
                        .bind(&mut app.inventory);
                    b.row().spacing(8).children(|b|{
                        b.heading("Mounted volumes").fill();
                        b.button("Check readability").on_click(Msg::CheckVolume).bind(&mut app.check_volume);
                        b.button("Open in Files").on_click(Msg::OpenSelected).bind(&mut app.open_volume);
                    });
                    b.list(VecModel::new())
                        .columns(alloc::vec![
                            Column::flex("Mount point", 1),
                            Column::flex("Filesystem", 1),
                            Column::fixed("Available", 100),
                            Column::fixed("Capacity", 100),
                            Column::fixed("Access", 90)
                        ])
                        .header(true)
                        .fill()
                        .on_select(Msg::VolumeSelect)
                        .on_activate(Msg::OpenVolume)
                        .script_id("mounts")
                        .bind(&mut app.mounts);
                });
                app.backup_page=b.column().fill().padding(14).spacing(10).children(|b|{
                    b.heading("Disk backup and offline resize");
                    b.label("Source disk (select in Current storage) or disk image");
                    b.row().spacing(8).children(|b|{
                        b.text_field("").fill().bind(&mut app.backup_source);
                        b.button("Browse images…").on_click(Msg::BackupBrowse(false));
                    });
                    b.dropdown(&[backup::MODES[0],backup::MODES[1],backup::MODES[2],"Resize yarix-fs in a GPT image copy","Check GPT and filesystem metadata","Resize original GPT image (yarix-fs)"],0).on_select(Msg::BackupKind);
                    app.resize_options = b.row().spacing(8).children(|b| {
                        b.label("GPT slot");
                        b.text_field("1").width(60).bind(&mut app.resize_slot);
                        b.label("New size (MiB)");
                        b.text_field("16").width(75).bind(&mut app.resize_mib);
                    });
                    b.label("Save backup to a new file");
                    b.row().spacing(8).children(|b|{
                        b.text_field("").fill().bind(&mut app.backup_dest);
                        b.button("Save as…").on_click(Msg::BackupBrowse(true));
                    });
                    b.button("Run operation").on_click(Msg::Backup).bind(&mut app.backup_start);
                    b.label("").wrap().bind(&mut app.backup_status);
                    b.heading("Mount support");
                    b.label("yarix-fs mounts automatically at /data. Attached FAT16/32, exFAT, ext2, clean ext3, NTFS and single-device Btrfs volumes can open read-only under /media. Manual mount and unmount are unavailable.").wrap();
                });
                app.planner = b.row().fill().align_items(Align::Stretch).children(|b| {
                    b.column()
                        .width(208)
                        .style(PanelStyle::Sidebar)
                        .padding(12)
                        .spacing(10)
                        .children(|b| {
                            b.heading("Planned partitions");
                            b.list(VecModel { items: Vec::new() })
                                .fill()
                                .row_height(40)
                                .on_select(Msg::Select)
                                .bind(&mut app.list);
                            b.label("Empty layout").wrap().bind(&mut app.summary);
                            b.button("Remove selected")
                                .on_click(Msg::Remove)
                                .bind(&mut app.remove);
                        });
                    b.column().fill().padding(14).spacing(8).children(|b| {
                        b.row().spacing(8).children(|b| {
                            b.icon(Icon::Drive, 28).tone(Tone::Accent);
                            b.heading("Disk Partitioner");
                        });
                        b.label("Disk image path");
                        b.row().spacing(6).children(|b| {
                            b.text_field("/data/home/disk.img")
                                .fill()
                                .script_id("path")
                                .bind(&mut app.path);
                            b.button("Browse…").on_click(Msg::Browse(false));
                            b.button("Inspect GPT")
                                .on_click(Msg::Inspect)
                                .bind(&mut app.inspect);
                        });
                        b.row().spacing(12).children(|b| {
                            b.column().spacing(4).children(|b| {
                                b.label("Filesystem");
                                b.dropdown(&TYPES, 0).on_select(Msg::Kind);
                            });
                            b.column().spacing(4).children(|b| {
                                b.label("Size (MiB)");
                                b.text_field("16")
                                    .width(85)
                                    .script_id("size")
                                    .bind(&mut app.capacity);
                            });
                            b.column().spacing(4).children(|b| {
                                b.label("Partition name (optional)");
                                b.text_field("")
                                    .width(170)
                                    .script_id("name")
                                    .bind(&mut app.name);
                            });
                        });
                        b.label("Raw filesystem image (optional)");
                        b.row().spacing(6).children(|b| {
                            b.text_field("")
                                .fill()
                                .script_id("source")
                                .bind(&mut app.source);
                            b.button("Browse…").on_click(Msg::Browse(true));
                        });
                        b.label("Creates an empty yarix-fs volume.")
                            .wrap()
                            .bind(&mut app.details);
                        b.button("Add partition")
                            .on_click(Msg::Add)
                            .bind(&mut app.add);
                        b.button("Create GPT image")
                            .primary()
                            .on_click(Msg::Create)
                            .bind(&mut app.create);
                        b.text_area("Choose a filesystem and size to start a layout.")
                            .read_only(true)
                            .fill()
                            .script_id("result")
                            .bind(&mut app.status);
                    });
                });
            });
        });
        ui.set_enabled(app.physical_button,false);
        ui.set_visible(app.resize_options, false);
        ui.set_visible(app.backup_page, false);
        ui.set_visible(app.planner, false);
        app.update(ui, Msg::Refresh);
        app.controls(ui);
        app
    }
    fn physical(&mut self, ui: &mut Ui<Msg>, target: Physical, mib: u64, token: u64) {
        self.physical_busy = true;
        ui.set_enabled(self.physical_button, false);
        let cap = self.authority.clone();
        let (disk, slot) = (target.disk, target.slot);
        let fallback = target.clone();
        if let Err(e) = self.cx.background(
            move || {
                let cap = cap.ok_or("Launch Disk Partitioner from the desktop menu")?;
                yarixos_rt::sys::disk_resize(cap.raw(), disk, slot, mib, token).map_err(|e| match e {
                    yarixos_rt::Error::NO_SPACE => String::from(
                        "Insufficient adjacent space or allocated blocks in the region to remove.",
                    ),
                    yarixos_rt::Error::ACCESS => String::from("The running system disk is protected."),
                    yarixos_rt::Error::UNSUPPORTED => {
                        String::from("Unsupported disk or filesystem layout.")
                    }
                    _ => format!("Disk operation failed: {e}"),
                })
            },
            move |r| {
                Msg::PhysicalResult(
                    target,
                    mib,
                    token != 0,
                    r.map_err(image::err).and_then(|r| r),
                )
            },
        ) {
            self.update(
                ui,
                Msg::PhysicalResult(fallback, mib, token != 0, Err(image::err(e))),
            );
        }
    }
    fn controls(&self, ui: &mut Ui<Msg>) {
        ui.set_enabled(self.create, !self.busy && !self.specs.is_empty());
        ui.set_enabled(self.inspect, !self.busy);
        ui.set_enabled(self.add, !self.busy && self.specs.len() < 128);
        ui.set_enabled(self.remove, !self.busy && self.selected.is_some());
    }
    fn layout(&mut self, ui: &mut Ui<Msg>) {
        let items = self
            .specs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                ListItem::new(&format!(
                    "{}. {}  ·  {} MiB",
                    i + 1,
                    if s.name.is_empty() {
                        TYPES[s.kind]
                    } else {
                        &s.name
                    },
                    s.mib
                ))
                .icon(Icon::Drive, Tone::Accent)
            })
            .collect();
        ui.set_list_model(self.list, VecModel { items });
        ui.set_selected(self.list, self.selected);
        ui.set_text(
            self.summary,
            &format!(
                "GPT · {} partitions\n{} MiB allocated",
                self.specs.len(),
                self.specs.iter().map(|s| s.mib).sum::<u64>()
            ),
        );
        self.controls(ui);
    }
}
impl App for AppState {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::BackupKind(k) => {
                self.backup_mode = k;
                ui.set_visible(self.resize_options, matches!(k, 3 | 5));
            }
            Msg::PhysicalPreview if !self.physical_busy => {
                if let Some(target) = self.target.clone() {
                    match ui.text(self.physical_size).trim().parse::<u64>() {
                        Ok(n) if n > 0 => self.physical(ui, target, n, 0),
                        _ => self.dialogs.message(
                            ui,
                            MessageBox::new("Invalid size", "Enter a positive whole number of MiB.")
                                .button("OK"),
                            |_| Msg::Dismiss,
                        ),
                    }
                }
            }
            Msg::PhysicalResult(target, mib, applied, result) => {
                self.physical_busy = false;
                ui.set_enabled(self.physical_button, self.target.is_some());
                match result {
                    Ok(token) if !applied => {
                        let kind = match (token >> 32) & 7 {
                            1 => "yarix-fs",
                            2 => "ext2",
                            3 => "ext3",
                            _ => "Unknown",
                        };
                        let bytes = (token >> 35) * 512;
                        let old = if bytes % (1 << 20) == 0 {
                            format!("{} MiB", bytes >> 20)
                        } else {
                            format!("{bytes} bytes")
                        };
                        let text = format!(
                            "{} · GPT partition {} ({kind})\n{old} → {mib} MiB\nApply this change to the disk? Open media handles will be invalidated.",
                            target.disk_name, target.slot
                        );
                        self.confirmation = Some((target, mib, token));
                        self.dialogs.message(
                            ui,
                            MessageBox::new("Preview partition resize", &text)
                                .button("Apply resize")
                                .cancel("Cancel"),
                            Msg::PhysicalConfirm,
                        );
                    }
                    Ok(_) => {
                        self.update(ui, Msg::Refresh);
                        self.dialogs.message(
                            ui,
                            MessageBox::new(
                                "Partition resized",
                                &format!(
                                    "{} · partition {} is now {mib} MiB.",
                                    target.disk_name, target.slot
                                ),
                            )
                            .button("OK"),
                            |_| Msg::Dismiss,
                        );
                    }
                    Err(e) => self.dialogs.message(
                        ui,
                        MessageBox::new("Cannot resize partition", &e).button("OK"),
                        |_| Msg::Dismiss,
                    ),
                }
            }
            Msg::PhysicalConfirm(answer) => {
                if let Some((target, mib, token)) = self.confirmation.take()
                    && answer == Some(0)
                {
                    self.physical(ui, target, mib, token)
                }
            }
            Msg::BackupSelect(i) => {
                self.target=self.targets.get(i).cloned().flatten();
                ui.set_enabled(self.physical_button,self.target.is_some()&&!self.physical_busy);
                if let Some(t)=&self.target {ui.set_text(self.physical_size,&format!("{}",t.bytes.div_ceil(1<<20)));}
                if let Some(Some(id)) = self.disk_ids.get(i) {
                    ui.set_text(self.backup_source, &format!("disk:{id}"));
                }
            }
            Msg::BackupBrowse(save) => {
                if save {
                    self.dialogs
                        .file(ui, FileDialog::save("backup.img").dir("/data/home"), |p| {
                            Msg::BackupPath(true, p)
                        });
                } else {
                    self.dialogs
                        .file(ui, FileDialog::open().dir("/data/home"), |p| {
                            Msg::BackupPath(false, p)
                        });
                }
            }
            Msg::BackupPath(save, Some(p)) => ui.set_text(
                if save {
                    self.backup_dest
                } else {
                    self.backup_source
                },
                &p,
            ),
            Msg::Backup if !self.backup_busy => {
                let source = String::from(ui.text(self.backup_source).trim());
                let dest = String::from(ui.text(self.backup_dest).trim());
                if source.is_empty() || (self.backup_mode < 4 && dest.is_empty()) {
                    ui.set_text(
                        self.backup_status,
                        "Choose a source and a destination file.",
                    );
                    return;
                }
                let mode = self.backup_mode;
                let slot = ui.text(self.resize_slot).trim().parse::<usize>();
                let mib = ui.text(self.resize_mib).trim().parse::<u64>();
                if mode == 5 {
                    let (Ok(slot), Ok(mib)) = (slot, mib) else {
                        ui.set_text(self.backup_status, "Enter a GPT slot and size in MiB.");
                        return;
                    };
                    self.pending_resize = Some((source.clone(), slot, mib));
                    self.dialogs.message(ui, MessageBox::new("Apply resize?", &format!("Resize partition {slot} in {source} to {mib} MiB? The verified image will replace the original.")).button("Apply").cancel("Cancel"),
                        Msg::ApplyResize);
                    return;
                }
                let cap = self.authority.clone();
                self.backup_busy = true;
                ui.set_enabled(self.backup_start, false);
                ui.set_text(self.backup_status, "Working…");
                if let Err(e) = self.cx.background(
                    move || if mode == 3 {
                        resize::copy(&source, &dest, slot.map_err(|_| "Invalid GPT slot")?, mib.map_err(|_| "Invalid size")?)
                    } else if mode == 4 { check::image(&source) } else { backup::copy(&source, &dest, mode, cap.as_deref()) },
                    |r| Msg::BackupDone(r.map_err(image::err).and_then(|r| r)),
                ) {
                    self.update(ui, Msg::BackupDone(Err(image::err(e))));
                }
            }
            Msg::ApplyResize(answer) if !self.backup_busy => {
                let Some((path, slot, mib)) = self.pending_resize.take() else { return; };
                if answer != Some(0) { return; }
                self.backup_busy = true;
                ui.set_enabled(self.backup_start, false);
                ui.set_text(self.backup_status, "Resizing and verifying…");
                if let Err(e) = self.cx.background(move || resize::apply(&path, slot, mib),
                    |r| Msg::BackupDone(r.map_err(image::err).and_then(|r| r))) {
                    self.update(ui, Msg::BackupDone(Err(image::err(e))));
                }
            }
            Msg::BackupDone(r) => {
                self.backup_busy = false;
                ui.set_enabled(self.backup_start, true);
                ui.set_text(
                    self.backup_status,
                    &r.unwrap_or_else(|e| format!("Operation failed: {e}")),
                );
            }
            Msg::Page(i) => {
                ui.set_visible(self.backup_page, i == 2);
                ui.set_visible(self.current, i == 0);
                ui.set_visible(self.planner, i == 1);
            }
            Msg::Refresh => {
                ui.set_enabled(self.refresh, false);
                if let Err(e) = self.cx.background(current_storage, |r| {
                    Msg::Inventory(
                        r.unwrap_or_else(|e| Storage::error(format!("Cannot read storage: {e:?}"))),
                    )
                }) {
                    ui.set_enabled(self.refresh, true);
                    self.update(
                        ui,
                        Msg::Inventory(Storage::error(format!("Cannot start refresh: {e:?}"))),
                    );
                }
            }
            Msg::CheckVolume if !self.checking => {
                let Some(path) = self.selected_volume.and_then(|i| self.volume_paths.get(i)).cloned() else { return; };
                self.checking = true;
                ui.set_enabled(self.check_volume, false);
                if let Err(e) = self.cx.background(move || check::mounted(&path), |r| Msg::Checked(r.map_err(image::err).and_then(|r| r))) {
                    self.update(ui, Msg::Checked(Err(image::err(e))));
                }
            }
            Msg::Checked(result) => {
                self.checking = false;
                ui.set_enabled(self.check_volume, self.selected_volume.is_some());
                let (title, detail) = match result {
                    Ok(s) => ("Readability check complete", s),
                    Err(e) => ("Readability check interrupted", e)
                };
                self.dialogs.message(ui, MessageBox::new(title, &detail).button("OK"), |_| Msg::Dismiss);
            }
            Msg::VolumeSelect(index) => {
                self.selected_volume = self.volume_paths.get(index).map(|_| index);
                ui.set_enabled(self.open_volume, self.selected_volume.is_some());
                ui.set_enabled(self.check_volume, self.selected_volume.is_some() && !self.checking);
            }
            Msg::Dismiss => {}
            Msg::OpenSelected => {
                if let Some(index) = self.selected_volume {
                    self.update(ui, Msg::OpenVolume(index));
                }
            }
            Msg::OpenVolume(index) => {
                if let Some(path) = self.volume_paths.get(index)
                    && let Err(e) = yarixos_rt::process::Command::new("/bin/files").arg(path).spawn()
                {
                    let message = format!("Could not open {path}: {e:?}");
                    self.dialogs.message(ui, MessageBox::new("Cannot open Files", &message).button("OK"), |_| Msg::Dismiss);
                }
            }
            Msg::Inventory(rows) => {
                self.volume_paths = rows.paths;
                self.selected_volume = None;
                ui.set_enabled(self.open_volume, false);
                ui.set_enabled(self.check_volume, false);
                self.disk_ids = rows.ids;
                self.target=None;
                self.targets=rows.targets;
                ui.set_enabled(self.physical_button,false);
                ui.set_list_model(self.inventory, VecModel { items: rows.disks });
                ui.set_list_model(self.mounts, VecModel { items: rows.mounts });
                ui.set_enabled(self.refresh, true);
            }
            Msg::Dialog(m) => self.dialogs.update(ui, m),
            Msg::Browse(source) if !self.busy => {
                let dialog = FileDialog::open().dir("/data/home");
                if source {
                    self.dialogs
                        .file(ui, dialog.title("Select raw filesystem image"), Msg::Source)
                } else {
                    self.dialogs
                        .file(ui, dialog.title("Select a GPT image to inspect"), Msg::Path)
                }
            }
            Msg::Path(Some(path)) => {
                ui.set_text(self.path, &path);
                self.update(ui, Msg::Inspect);
            }
            Msg::Source(Some(path)) => {
                ui.set_text(self.source, &path);
                if let Ok(m) = yarixos_rt::fs::metadata(&path)
                    && m.len().is_multiple_of(1 << 20)
                {
                    ui.set_text(self.capacity, &format!("{}", m.len() >> 20));
                }
            }

            Msg::Kind(k) if k < TYPES.len() => {
                self.kind = k;
                if k == 1 && ui.text(self.capacity) == "16" {
                    ui.set_text(self.capacity, "64");
                }
                ui.set_text(self.details,match k{
            5=>"Btrfs: supply an existing raw Btrfs volume to copy, or leave blank to reserve unformatted Linux filesystem space.",
            0=>"Creates an empty yarix-fs volume.",1=>"Creates an empty FAT32 volume (34 MiB minimum).",
            3=>"Creates an empty ext2 volume (2–128 MiB).",4=>"Creates an empty journaled ext3 volume (8–128 MiB).",
            _=>"Creates an empty exFAT volume."});
            }
            Msg::Select(i) => {
                self.selected = (i < self.specs.len()).then_some(i);
                self.controls(ui);
            }
            Msg::Add if !self.busy => {
                let s = Spec {
                    kind: self.kind,
                    name: ui.text(self.name).trim().into(),
                    mib: ui.text(self.capacity).trim().parse().unwrap_or(0),
                    source: ui.text(self.source).trim().into(),
                };
                if let Err(e) = image::check(&s) {
                    ui.set_text(self.status, &e);
                    return;
                }
                self.specs.push(s);
                self.selected = Some(self.specs.len() - 1);
                self.layout(ui);
                ui.set_text(self.source, "");
                ui.set_text(self.name, "");
                ui.set_text(
                    self.status,
                    "Layout updated. Create GPT image writes to a new file.",
                );
            }
            Msg::Remove if !self.busy => {
                if let Some(i) = self.selected.take() {
                    self.specs.remove(i);
                    self.layout(ui);
                }
            }
            Msg::Create | Msg::Inspect if !self.busy => {
                let path = String::from(ui.text(self.path).trim());
                let create = matches!(msg, Msg::Create);
                if path.is_empty() {
                    ui.set_text(self.status, "Enter an image path.");
                    return;
                }
                let specs = self.specs.clone();
                self.busy = true;
                self.controls(ui);
                ui.set_text(
                    self.status,
                    if create {
                        "Creating and verifying disk image…"
                    } else {
                        "Reading partition table…"
                    },
                );
                let result = self.cx.background(
                    move || {
                        if create {
                            image::create(&path, &specs)?
                        }
                        image::inspect(&path)
                    },
                    |r| Msg::Done(r.map_err(image::err).and_then(|r| r)),
                );
                if let Err(e) = result {
                    self.update(ui, Msg::Done(Err(image::err(e))));
                }
            }
            Msg::Done(r) => {
                self.busy = false;
                self.controls(ui);
                match r {
                    Ok(rows) => ui.set_text(
                        self.status,
                        &format!(
                            "Verified GPT · {} partitions\n{}",
                            rows.len(),
                            rows.join("\n")
                        ),
                    ),
                    Err(e) => ui.set_text(self.status, &format!("Disk image: {e}")),
                }
            }
            _ => {}
        }
    }
}
#[derive(Clone)]
struct Physical {disk:u32,slot:u32,bytes:u64,disk_name:String}
#[derive(Clone, Default)]
struct Storage {
    paths: Vec<String>,
    ids: Vec<Option<u32>>,
    targets: Vec<Option<Physical>>,
    disks: Vec<ListItem>,
    mounts: Vec<ListItem>,
}
impl Storage {
    fn error(message: String) -> Self {
        Self {
            disks: alloc::vec![ListItem::new(&message)],
            ..Self::default()
        }
    }
}
fn current_storage() -> Storage {
    use yarixos_app::format::size;
    use yarixos_rt::abi::hardware::{DISK, PARTITION};
    fn label(raw: &[u8]) -> &str {
        core::str::from_utf8(raw.split(|b| *b == 0).next().unwrap_or_default()).unwrap_or("?")
    }
    let mut rows = Storage::default();
    match yarixos_rt::sysinfo::hardware_nodes() {
        Ok(nodes) => {
            for disk in nodes.iter().filter(|n| n.device.category == DISK) {
                let d = &disk.device;
                rows.ids.push(Some(disk.id as u32));
                rows.targets.push(None);
                rows.disks.push(
                    ListItem::new(label(&d.name))
                        .icon(Icon::Drive, Tone::Accent)
                        .cell("Disk")
                        .cell(&size(d.blocks.saturating_mul(d.first.into()))),
                );
                let mut parts = nodes
                    .iter()
                    .filter(|p| p.device.category == PARTITION && p.parent == disk.id)
                    .peekable();
                if parts.peek().is_none() {
                    rows.ids.push(None);rows.targets.push(None);
                    rows.disks
                        .push(ListItem::new("    No partition entries reported"));
                }
                for p in parts {
                    rows.targets.push((label(&p.driver)=="GPT" && p.device.ids!=0).then(||Physical{disk:disk.id as u32,slot:p.device.ids,bytes:p.device.blocks.saturating_mul(p.device.first.into()),disk_name:label(&d.name).into()}));
                    rows.ids.push(Some(disk.id as u32));
                    rows.disks.push(
                        ListItem::new(&format!("    {}", label(&p.device.name)))
                            .cell(label(&p.driver))
                            .cell(&size(p.device.blocks.saturating_mul(p.device.first.into()))),
                    );
                }
            }
            if rows.disks.is_empty() {
                rows.disks.push(ListItem::new("No block disks reported"));
            }
        }
        Err(e) => rows
            .disks
            .push(ListItem::new(&format!("Disk inventory unavailable: {e:?}"))),
    }
    match yarixos_app::storage::volumes() {
        Ok(volumes) => {
            for v in volumes {
                let s = &v.stats;
                let capacity = |bytes| {
                    if s.total_blocks == 0 {
                        String::from("—")
                    } else {
                        size(bytes)
                    }
                };
                rows.paths.push(v.path.clone());
                rows.mounts.push(
                    ListItem::new(&v.path)
                        .cell(&s.name)
                        .cell(&capacity(s.avail_bytes()))
                        .cell(&capacity(s.total_bytes()))
                        .cell(if s.read_only() {
                            "Read-only"
                        } else {
                            "Read-write"
                        }),
                );
            }
        }
        Err(e) => rows.mounts.push(ListItem::new(&format!(
            "Mount information unavailable: {e:?}"
        ))),
    }
    rows
}
fn main() -> i32 {
    let args: Vec<_> = yarixos_rt::process::args().skip(1).collect();
    if args.as_slice()==["--eject"]{return eject::run_picker()}
    if args.as_slice() == ["--installer"] { return installer::show(); }
    if args.is_empty() {
        return run(
            WindowOptions::new("Disk Partitioner", 780, 520)
                .min_size(680, 500)
                .app("Disk Partitioner", Icon::Drive)
                .open_functions(),
            AppState::build,
        );
    }
    let mut io = yarixos_rt::cli::Io::take();
    use core::fmt::Write;
    let result = (|| -> image::Result<Vec<String>> {
        match args.as_slice() {
            ["--install-image", mode, source, dest] => {
                let bios = match *mode { "bios" => true, "uefi" => false, _ => return Err("Choose bios or uefi".into()) };
                Ok(alloc::vec![installer::install_image(source, dest, bios)?])
            }
            ["--backup", mode, source, dest] => {
                let kind = ["full","mbr","efi"].iter().position(|k|k==mode).ok_or("Use full, mbr or efi")?;
                let cap=yarixos_rt::process::take_startup_handle_of_type(yarixos_rt::abi::obj::RESOURCE);
                Ok(alloc::vec![backup::copy(source,dest,kind,cap.as_ref())?])
            }
            ["--resize", source, slot, mib] => Ok(alloc::vec![resize::apply(source, slot.parse().map_err(|_| "Invalid slot")?, mib.parse().map_err(|_| "Invalid MiB")?)?]),
            ["--resize-copy", source, slot, mib, dest] => Ok(alloc::vec![resize::copy(source, dest, slot.parse().map_err(|_| "Invalid slot")?, mib.parse().map_err(|_| "Invalid MiB")?)?]),
            ["--check-image", path] => Ok(alloc::vec![check::image(path)?]),
            ["--check-readable", path] => Ok(alloc::vec![check::mounted(path)?]),
            ["--storage"] => {
                let storage = current_storage();
                Ok(storage.disks.iter().chain(&storage.mounts).map(|row| row.cells.join("  ")).collect())
            }
            ["--inspect", path] => image::inspect(path),
            ["--create", path, entries @ ..] => {
                let mut specs = Vec::new();
                for entry in entries {
                    let mut fields = entry.splitn(3, ':');
                    let k = fields.next().unwrap_or("");
                    let kind = TYPES
                        .iter()
                        .position(|t| t.eq_ignore_ascii_case(k) || (*t == "yarix-fs" && k.eq_ignore_ascii_case("yarixfs")))
                        .ok_or("Unknown filesystem")?;
                    specs.push(Spec {
                        kind,
                        name: String::new(),
                        mib: fields
                            .next()
                            .and_then(|s| s.parse().ok())
                            .ok_or("Expected TYPE:MiB")?,
                        source: fields.next().unwrap_or("").into(),
                    });
                }
                image::create(path, &specs)?;
                image::inspect(path)
            }
            _ => Err(
                "usage: partitioner [--resize IMAGE SLOT MiB | --resize-copy SOURCE SLOT MiB NEW_IMAGE | --check-image GPT_IMAGE | --check-readable PATH | --backup full|mbr|efi SOURCE NEW_FILE | --storage | --inspect FILE | --create NEW_FILE TYPE:MiB[:SOURCE] ...]"
                    .into(),
            ),
        }
    })();
    match result {
        Ok(rows) => {
            for row in rows {
                let _ = writeln!(io.out, "{row}");
            }
            0
        }
        Err(e) => {
            let _ = writeln!(io.err(), "partitioner: {e}");
            1
        }
    }
}
