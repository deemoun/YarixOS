#![no_std]
#![no_main]

extern crate alloc;
mod compat;
use alloc::{format, string::String, vec, vec::Vec};
use yarixos_app::format::size;
use yarixos_rt::{abi::hardware as hw, net, sysinfo};
use yarix_sdk::{
    prelude::*,
    ui::{Column, ListItem, VecModel},
};
yarix_sdk::entry!(main);

type Rows = Vec<(String, String)>;

fn snapshot() -> Rows {
    let mut rows = Rows::new();
    let mut add = |name: &str, value: String| rows.push((name.into(), value));
    match sysinfo::system() {
        Ok(s) => {
            add(
                "Processor",
                format!(
                    "{} · {} online",
                    if cfg!(target_arch = "x86_64") {
                        "x86-64"
                    } else {
                        "AArch64"
                    },
                    s.cpu_count
                ),
            );
            add(
                "Memory",
                format!(
                    "{} total · {} available",
                    size(s.total_ram),
                    size(s.free_ram)
                ),
            );
        }
        Err(e) => add("System", format!("Unavailable ({e:?})")),
    }
    match sysinfo::hardware_nodes() {
        Ok(devices) => {
            for node in &devices {
                let d = node.device;
                let name = sysinfo::name_str(&d.name);
                match d.category {
                    hw::LID => add("Lid",format!("{name} · {}",match d.first{0=>"Closed",1=>"Open",_=>"State unavailable"})),
                    hw::BATTERY => {
                        let status=match d.second{
                            u32::MAX=>"Status unavailable",
                            v if v&4!=0=>"Critical",
                            v if v&2!=0=>"Charging",
                            v if v&1!=0=>"Discharging",
                            _=>"Idle",
                        };
                        let mut reading=format!("{name} · {status}");
                        if d.first<=100{reading.push_str(&format!(" · {}%",d.first));}
                        if d.ids!=u32::MAX && d.ids!=0{reading.push_str(&format!(" · {} mV",d.ids));}
                        let rate=(d.blocks>>32) as u32;
                        let unit=d.blocks as u32;
                        if rate!=u32::MAX && unit<=1{reading.push_str(&format!(" · {rate} {}",if unit==0{"mW"}else{"mA"}));}
                        if let Some(cap) = devices.iter().find(|v|v.parent==node.id && v.device.category==hw::BATTERY_CAPACITY) {
                            let c=cap.device;
                            if c.ids<=1 && c.first!=u32::MAX && !matches!(c.second,0|u32::MAX) {
                                reading.push_str(&format!(" · {}/{} {}",c.first,c.second,if c.ids==0{"mWh"}else{"mAh"}));
                                if sysinfo::name_str(&node.driver)=="ACPI live"
                                    && let Some(t)=compat::minutes(d.second,c.first,c.second,c.blocks as u32,c.ids){
                                    reading.push_str(&format!(" · ~{}h {:02}m {}",t/60,t%60,if d.second&2!=0{"to full"}else{"left"}));
                                }
                            }
                        }
                        add(if sysinfo::name_str(&node.driver)=="ACPI live"{"Battery"}else{"Battery (boot)"},reading)
                    }
                    hw::BOARD => add("Board", name.into()),
                    hw::DISPLAY => add("Display", format!("{name} · {} × {}", d.first, d.second)),
                    hw::DISK => add(
                        "Storage",
                        format!(
                            "{name} · {} · {}",
                            size(d.blocks.saturating_mul(u64::from(d.first))),
                            if d.second != 0 {
                                "read-only"
                            } else {
                                "read-write"
                            }
                        ),
                    ),
                    hw::INPUT if node.bus==hw::BUS_USB && d.ids!=0 => add("USB input",format!("{name} · {:04x}:{:04x} · {}",d.ids>>16,d.ids&65535,sysinfo::name_str(&node.driver))),
                    hw::INPUT => add("Input", format!("#{id} · {name}", id = d.first)),
                    hw::PCI => add(
                        "PCI",
                        format!(
                            "{:02x}:{:02x}.{} · {:04x}:{:04x} · {} · {}",
                            d.first >> 8,
                            (d.first >> 3) & 31,
                            d.first & 7,
                            d.ids >> 16,
                            d.ids & 65535,
                            compat::pci(d.ids,d.second).unwrap_or(name),
                            if node.state == hw::BOUND {
                                format!("Active ({})", sysinfo::name_str(&node.driver))
                            } else {
                                "No bound driver".into()
                            }
                        ),
                    ),
                    _ => (),
                }
            }
        }
        Err(e) => add("Devices", format!("Unavailable ({e:?})")),
    }
    match net::interface() {
        Ok(n) if n.present => {
            let [a, b, c, d, e, f] = n.mac;
            add(
                "Network",
                format!(
                    "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x} · {} · MTU {}",
                    if n.link_up { "link up" } else { "link down" },
                    n.mtu
                ),
            );
        }
        Ok(_) => add("Network", "No interface registered".into()),
        Err(e) => add("Network", format!("Unavailable ({e:?})")),
    }
    rows
}

#[derive(Clone)]
enum Msg {
    Export,
    Saved(yarixos_rt::Result<()>),
    Changed,
    Refresh,
    Loaded(yarixos_rt::Result<Rows>),
}
struct Inspector {
    cx: Context<Msg>,
    table: WidgetId,
    refresh: WidgetId,
    export:WidgetId,
    status: WidgetId,
    loading: bool,
    pending: bool,
    watch: Option<yarixos_rt::sysinfo::HardwareWatch>,
}
impl Inspector {
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut app = Self {
            cx: cx.clone(),
            table: WidgetId::NONE,
            refresh: WidgetId::NONE,
            export:WidgetId::NONE,
            status: WidgetId::NONE,
            loading: false,
            pending: false,
            watch: None,
        };
        ui.build(|b| {
            b.column().fill().padding(14).spacing(8).children(|b| {
                b.row().spacing(10).children(|b| {
                    b.button("Refresh")
                        .script_id("refresh")
                        .on_click(Msg::Refresh)
                        .bind(&mut app.refresh);
                    b.button("Export report").script_id("export").on_click(Msg::Export).bind(&mut app.export);
                    b.caption("").bind(&mut app.status);
                });
                b.list(VecModel::new())
                    .columns(vec![
                        Column::fixed("Hardware", 110),
                        Column::flex("Details", 1),
                    ])
                    .header(true)
                    .fill()
                    .script_id("devices")
                    .bind(&mut app.table);
            });
        });
        if let Ok(w) = yarixos_rt::sysinfo::HardwareWatch::new()
            && cx
                .watch(&w, yarixos_rt::abi::signals::SIGNALED, |_| Msg::Changed)
                .is_ok()
        {
            app.watch = Some(w);
        }
        app.update(ui, Msg::Refresh);
        app
    }
}
impl App for Inspector {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Export => match self.cx.background(export, |r| Msg::Saved(r.and_then(|x|x))) {
                Ok(_) => {ui.set_enabled(self.export,false);ui.set_text(self.status,"Saving…");}
                Err(e)=>ui.set_text(self.status,&format!("Export failed ({e:?})")),
            },
            Msg::Saved(result)=>{
                ui.set_enabled(self.export,true);
                match result{
                    Ok(())=>ui.set_text(self.status,"Saved to Desktop"),
                    Err(e)=>ui.set_text(self.status,&format!("Export failed ({e:?})")),
                }
            }
            Msg::Changed => {
                if let Some(w) = &self.watch {
                    let _ = w.acknowledge();
                }
                if self.loading {
                    self.pending = true;
                } else {
                    self.update(ui, Msg::Refresh);
                }
            }
            Msg::Refresh if !self.loading => match self.cx.background(snapshot, Msg::Loaded) {
                Ok(_) => {
                    self.loading = true;
                    ui.set_enabled(self.refresh, false);
                    ui.set_text(self.status, "Reading hardware…");
                }
                Err(e) => ui.set_text(self.status, &format!("Cannot start refresh ({e:?})")),
            },
            Msg::Loaded(result) => {
                self.loading = false;
                if core::mem::take(&mut self.pending) {
                    self.update(ui, Msg::Refresh);
                    return;
                }
                ui.set_enabled(self.refresh, true);
                match result {
                    Ok(rows) => {
                        let items = rows
                            .into_iter()
                            .map(|(k, v)| ListItem::new(&k).cell(&v))
                            .collect();
                        ui.set_list_model(self.table, VecModel { items });
                        ui.set_text(self.status, "");
                    }
                    Err(e) => ui.set_text(self.status, &format!("Cannot refresh hardware ({e:?})")),
                }
            }
            _ => (),
        }
    }
}
fn export()->yarixos_rt::Result<()> {
    use core::fmt::Write;
    let mut report=String::from("YarixOS hardware compatibility report\n");
    for (key,value) in snapshot(){
        let _=writeln!(report,"{key}: {value}");
    }
    if let Ok((_,log))=sysinfo::event_log(){
        report.push_str("\nBoot diagnostics\n");
        for line in String::from_utf8_lossy(&log).lines().filter(|s|s.contains("Boot stage:")||s.contains("Boot mode:")){
            let _=writeln!(report,"{line}");
        }
    }
    let path=format!("/data/home/Desktop/Hardware-{}.txt",yarixos_rt::time::Instant::now().as_nanos());
    yarixos_rt::fs::write_atomic(&path,report.as_bytes())
}
fn main() -> i32 {
    if yarixos_rt::process::args().nth(1)==Some("--report"){
        return match export(){
            Ok(())=>{yarixos_rt::println!("Hardware report saved to Desktop");0}
            Err(e)=>{yarixos_rt::println!("Hardware report failed: {e:?}");1}
        }
    }
    run(
        WindowOptions::new("Hardware Inspector", 640, 450)
            .min_size(420, 280)
            .app("Hardware Inspector", Icon::Cpu)
            .open_functions(),
        Inspector::build,
    )
}
