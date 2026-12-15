#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::ToString;
use yarix_sdk::prelude::*;

yarix_sdk::entry!(main);

#[derive(Clone)]
enum Msg {
    Increment,
    Arm(bool),
    TestCrash,
    TestHang,
}

struct Counter {
    value: u32,
    label: WidgetId,
}

impl Counter {
    fn new(ui: &mut Ui<Msg>, _: &Context<Msg>) -> Self {
        let mut label = WidgetId::NONE;
        ui.build(|b| {
            b.column().fill().padding(16).spacing(12).children(|b| {
                b.label("0").bind(&mut label);
                b.button("Add one")
                    .script_id("increment")
                    .default_button()
                    .on_click(Msg::Increment);
            });
        });
        match yarix_sdk::args().nth(1) {
            Some("--test-crash") => ui.post(Msg::Arm(true)),
            Some("--test-hang") => ui.post(Msg::Arm(false)),
            _ => {}
        }
        Self { value: 0, label }
    }
}

impl App for Counter {
    fn script_functions(&self) -> &'static str {
        "value() -> number\nincrement() -> number"
    }
    fn script_call(
        &mut self,
        ui: &mut Ui<Msg>,
        name: &str,
        arg: &str,
    ) -> Result<alloc::string::String, &'static str> {
        match (name, arg) {
            ("increment", "") => self.update(ui, Msg::Increment),
            ("value", "") => {}
            _ => return Err("unknown function or arguments"),
        }
        Ok(self.value.to_string())
    }
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            // Arm on the first UI event, when the clock has been initialized.
            Msg::Arm(crash) => ui.after(500, if crash { Msg::TestCrash } else { Msg::TestHang }),
            Msg::TestCrash => panic!("intentional desktop recovery test"),
            Msg::TestHang => {
                yarixos_rt::time::sleep(yarixos_rt::time::Duration::from_secs(30));
            }
            Msg::Increment => {
                self.value = self.value.saturating_add(1);
                ui.set_text(self.label, &self.value.to_string());
            }
        }
    }
}

fn main() -> i32 {
    run(
        WindowOptions::new("Counter", 280, 150)
            .open_functions()
            .app("Counter", Icon::Counter),
        Counter::new,
    )
}
