#![no_std]
#![no_main]

extern crate alloc;
use alloc::{format, string::ToString};
use yarix_sdk::{
    prelude::*,
    ui::calendar::{MONTHS, Month, WEEK},
};
yarix_sdk::entry!(main);

#[derive(Clone)]
enum Msg {
    Previous,
    Today,
    Next,
}

struct Calendar {
    month: Month,
    title: WidgetId,
    cells: [WidgetId; 42],
    zone: i32,
}

fn today(zone: i32) -> Option<i64> {
    yarixos_rt::time::wall_clock_ns()
        .ok()
        .map(|ns| ((ns / 1_000_000_000) as i64 + i64::from(zone) * 60).div_euclid(86400))
}

impl App for Calendar {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        let now = today(self.zone);
        let date = match msg {
            Msg::Previous => self.month.first - 1,
            Msg::Next => self.month.first + i64::from(self.month.length),
            Msg::Today => now.unwrap_or(self.month.first),
        };
        self.month = Month::containing(date);
        ui.set_text(
            self.title,
            &format!(
                "{} {}",
                MONTHS[self.month.number as usize - 1],
                self.month.year
            ),
        );
        for (i, id) in self.cells.iter().enumerate() {
            let label = self
                .month
                .cell(i)
                .map(|d| {
                    if Some(self.month.first + i64::from(d - 1)) == now {
                        format!("• {d}")
                    } else {
                        d.to_string()
                    }
                })
                .unwrap_or_default();
            ui.set_text(*id, &label);
        }
    }
}

fn main() -> i32 {
    run(
        WindowOptions::new("Calendar", 420, 340).app("Calendar", Icon::Clock),
        |ui, cx| {
            let zone = cx.settings().map_or(0, |s| s.tz_minutes);
            let mut cal = Calendar {
                month: Month::containing(0),
                title: WidgetId::NONE,
                cells: [WidgetId::NONE; 42],
                zone,
            };
            ui.build(|b| {
                b.column().fill().padding(16).spacing(8).children(|b| {
                    b.label("").bind(&mut cal.title);
                    b.row().spacing(8).children(|b| {
                        b.button("Previous").on_click(Msg::Previous);
                        b.button("Today").on_click(Msg::Today);
                        b.button("Next").on_click(Msg::Next);
                    });
                    b.row().children(|b| {
                        for day in WEEK {
                            b.label(day).width(54);
                        }
                    });
                    for week in cal.cells.chunks_mut(7) {
                        b.row().height(28).children(|b| {
                            for id in week {
                                b.label("").width(54).bind(id);
                            }
                        });
                    }
                });
            });
            cal.update(ui, Msg::Today);
            cal
        },
    )
}
