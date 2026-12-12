//! about: the "About YarixOS" window — OS version, CPUs, memory, live uptime (a periodic
//! source of the event loop), process count, display, kernel command line; copy it all to the
//! clipboard or close.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;

use yarixos_app::{Context, WindowOptions};
use yarixos_rt::sysinfo;
use yarixos_ui::*;

yarixos_rt::entry!(main);

#[derive(Clone)]
enum Msg {
    Second,
    Copy,
    Close,
}

struct About {
    cx: Context<Msg>,
    uptime: WidgetId,
    memory: WidgetId,
    procs: WidgetId,
    status: WidgetId,
    cmdline: String,
    processor: String,
}

#[cfg(target_arch = "x86_64")]
const ARCH: &str = "x86-64";
#[cfg(target_arch = "aarch64")]
const ARCH: &str = "arm64";

#[cfg(target_arch = "x86_64")]
fn processor_model() -> String {
    use core::arch::x86_64::__cpuid;
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        let mut brand = [0u8; 48];
        for (index, chunk) in brand.chunks_exact_mut(16).enumerate() {
            let leaf = __cpuid(0x8000_0002 + index as u32);
            for (out, word) in chunk
                .chunks_exact_mut(4)
                .zip([leaf.eax, leaf.ebx, leaf.ecx, leaf.edx])
            {
                out.copy_from_slice(&word.to_le_bytes());
            }
        }
        let end = brand.iter().position(|&b| b == 0).unwrap_or(brand.len());
        if let Ok(name) = core::str::from_utf8(&brand[..end]) {
            let name = name.trim();
            if !name.is_empty() {
                return name.into();
            }
        }
    }
    let vendor = __cpuid(0);
    let bytes = [vendor.ebx, vendor.edx, vendor.ecx].map(u32::to_le_bytes);
    let vendor = core::str::from_utf8(bytes.as_flattened())
        .unwrap_or("")
        .trim_matches(char::from(0));
    format!("{vendor} x86-64").trim().into()
}

#[cfg(target_arch = "aarch64")]
fn processor_model() -> String {
    ARCH.into()
}

fn mib(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

fn uptime_text(ns: u64) -> String {
    let s = ns / 1_000_000_000;
    match (s / 86_400, s / 3600 % 24, s / 60 % 60, s % 60) {
        (0, 0, m, s) => format!("{m} min {s:02} s"),
        (0, h, m, s) => format!("{h} h {m:02} min {s:02} s"),
        (d, h, m, _) => format!("{d} d {h} h {m:02} min"),
    }
}

/// A "Label ........ value" row; returns the value label.
fn row(b: &mut Builder<'_, Msg>, name: &str, value: &str) -> WidgetId {
    let mut id = WidgetId::NONE;
    b.row().spacing(16).min_height(26).children(|b| {
        b.label(name).dim().width(110);
        b.label(value).fill().bind(&mut id);
    });
    id
}

impl About {
    fn new(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> About {
        let si = sysinfo::system().ok();
        let cmdline = sysinfo::cmdline().unwrap_or_default();
        let cpus = si.map_or(1, |s| s.cpu_count);
        let mut a = About {
            cx: cx.clone(),
            uptime: WidgetId::NONE,
            memory: WidgetId::NONE,
            procs: WidgetId::NONE,
            status: WidgetId::NONE,
            cmdline,
            processor: format!(
                "{} · {} online CPU{}",
                processor_model(),
                cpus,
                if cpus == 1 { "" } else { "s" }
            ),
        };
        let screen = cx.screen_size();
        ui.build(|b| {
            b.column().fill().children(|b| {
                b.column().fill().padding(24).spacing(18).children(|b| {
                    b.row().spacing(16).children(|b| {
                        b.icon(Icon::Yarix, 48).tone(Tone::Accent);
                        b.column().spacing(2).fill().children(|b| {
                            b.title("YarixOS");
                            b.caption(&format!(
                                "Version {} \u{b7} {ARCH}",
                                env!("CARGO_PKG_VERSION")
                            ));
                        });
                    });
                    b.card().spacing(2).children(|b| {
                        b.row().spacing(16).min_height(26).children(|b| {
                            b.label("Processor").dim().width(110);
                            b.label(&a.processor).fill().wrap();
                        });
                        b.separator();
                        a.memory = row(b, "Memory", "");
                        b.separator();
                        a.uptime = row(b, "Uptime", "");
                        b.separator();
                        a.procs = row(b, "Processes", "");
                        b.separator();
                        row(b, "Display", &format!("{} \u{d7} {}", screen.w, screen.h));
                    });
                    b.column().spacing(6).children(|b| {
                        b.label("Kernel command line").small().dim();
                        let shown = if a.cmdline.is_empty() {
                            "(empty)"
                        } else {
                            a.cmdline.as_str()
                        };
                        b.label(shown).mono().wrap().max_lines(3);
                    });
                });
                b.row()
                    .insets(Insets::new(24, 12, 24, 12))
                    .spacing(8)
                    .style(PanelStyle::StatusBar)
                    .children(|b| {
                        b.label("").dim().small().fill().bind(&mut a.status);
                        b.button("Copy info").icon(Icon::Copy).on_click(Msg::Copy);
                        b.button("Close")
                            .primary()
                            .default_button()
                            .cancel_button()
                            .on_click(Msg::Close);
                    });
            });
        });
        a.refresh(ui);
        cx.every(1000, Msg::Second);
        a
    }

    fn refresh(&self, ui: &mut Ui<Msg>) {
        let Ok(s) = sysinfo::system() else { return };
        let used = s.total_ram.saturating_sub(s.free_ram);
        ui.set_text(
            self.memory,
            &format!("{} MiB used of {} MiB", mib(used), mib(s.total_ram)),
        );
        ui.set_text(self.uptime, &uptime_text(s.uptime_ns));
        ui.set_text(
            self.procs,
            &format!("{} processes, {} threads", s.process_count, s.thread_count),
        );
    }

    fn summary(&self) -> String {
        let s = sysinfo::system().ok();
        format!(
            "YarixOS {} ({ARCH})\nProcessor: {}\nMemory: {} MiB\nUptime: {}\nCommand line: {}\n",
            env!("CARGO_PKG_VERSION"),
            self.processor,
            s.map_or(0, |s| mib(s.total_ram)),
            s.map_or(String::new(), |s| uptime_text(s.uptime_ns)),
            self.cmdline
        )
    }
}

impl App for About {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            // Nothing to show while minimized: skip the work.
            Msg::Second if self.cx.visible() => self.refresh(ui),
            Msg::Second => {}
            Msg::Copy => {
                ui.request(Request::SetClipboard(self.summary()));
                ui.set_text(self.status, "Copied to the clipboard");
            }
            Msg::Close => ui.close(),
        }
    }
}

fn main() -> i32 {
    yarixos_app::run(
        WindowOptions::new("About YarixOS", 460, 440)
            .app("About", Icon::Yarix)
            .min_size(380, 400)
            .centered(),
        About::new,
    )
}
