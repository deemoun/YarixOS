#![no_std]
#![no_main]

extern crate alloc;
use alloc::format;
use yarix_sdk::prelude::*;
use yarixos_rt::process;
yarix_sdk::entry!(main);

// No process-control handle is passed to this dialog. The compositor
// validates the result against the original client before acting.
struct Dialog;
impl App for Dialog {
    type Msg = i64;
    fn update(&mut self, _: &mut Ui<i64>, code: i64) {
        process::exit(code);
    }
}

fn main() -> i32 {
    let mut args = process::args().skip(1);
    let mode = args.next().unwrap_or("");
    let name = args.next().unwrap_or("Application");
    let detail = args.next().unwrap_or("");
    let stalled = mode == "stalled";
    run(
        WindowOptions::new(
            if mode == "memory" {
                "Low memory"
            } else if stalled {
                "Application not responding"
            } else {
                "Application stopped"
            },
            490,
            180,
        )
        .fixed()
        .centered()
        .app("Application status", Icon::Warning),
        move |ui, _| {
            let mut safe = WidgetId::NONE;
            ui.build(|b| {
                b.column().fill().padding(16).spacing(12).children(|b| {
                    b.label(&format!("{name} {detail}"));
                    b.label(if mode == "memory" {
                        "New windows may be delayed until memory is available."
                    } else if stalled {
                        "Force closing will discard unsaved changes."
                    } else {
                        "Unsaved changes may have been lost."
                    });
                    b.row().spacing(12).children(|b| {
                        b.button(if stalled { "Wait" } else { "Close" })
                            .bind(&mut safe)
                            .default_button()
                            .on_click(0);
                        if stalled {
                            b.button("Force close").on_click(70);
                        } else if mode == "restart" {
                            b.button("Reopen").on_click(71);
                        }
                    });
                });
            });
            ui.focus(safe);
            Dialog
        },
    )
}
