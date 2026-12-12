#![no_std]
#![no_main]
extern crate alloc;

use alloc::format;
use yarix_sdk::prelude::*;
yarix_sdk::entry!(main);

#[derive(Clone)]
enum Msg {
    Press(usize),
    Retry,
    Next,
}
struct Board {
    level: usize,
    lights: u32,
    moves: u32,
    cells: [WidgetId; 25],
    status: WidgetId,
}
// Build every puzzle by making legal moves from an unlit board.
const PUZZLES: &[u32] = &[
    1 << 12,
    (1 << 6) | (1 << 18),
    0x10101,
    0x80184,
    0x144142,
    0x1055541,
    0x12449a3,
    0x1ace735,
];

fn toggle_mask(i: usize) -> u32 {
    let mut bits = 1 << i;
    if i >= 5 {
        bits |= 1 << (i - 5);
    }
    if i < 20 {
        bits |= 1 << (i + 5);
    }
    if i % 5 != 0 {
        bits |= 1 << (i - 1);
    }
    if i % 5 != 4 {
        bits |= 1 << (i + 1);
    }
    bits
}
impl Board {
    fn reset(&mut self) {
        self.moves = 0;
        self.lights = 0;
        for i in 0..25 {
            if PUZZLES[self.level] & (1 << i) != 0 {
                self.lights ^= toggle_mask(i);
            }
        }
    }
    fn show(&self, ui: &mut Ui<Msg>) {
        for (i, &id) in self.cells.iter().enumerate() {
            ui.set_text(
                id,
                if self.lights & (1 << i) != 0 {
                    "ON"
                } else {
                    "·"
                },
            );
        }
        let state = if self.lights == 0 { "Solved" } else { "Moves" };
        ui.set_text(
            self.status,
            &format!(
                "Puzzle {} of {}   |   {state}: {}",
                self.level + 1,
                PUZZLES.len(),
                self.moves
            ),
        );
    }
    fn new(ui: &mut Ui<Msg>, _: &Context<Msg>) -> Self {
        let mut board = Self {
            level: 0,
            lights: 0,
            moves: 0,
            cells: [WidgetId::NONE; 25],
            status: WidgetId::NONE,
        };
        ui.build(|b| {
            b.column().padding(12).spacing(6).children(|b| {
                b.label("Turn off every light. Each tile flips its neighbors too.")
                    .wrap();
                for row in 0..5 {
                    b.row().spacing(5).children(|b| {
                        for col in 0..5 {
                            let i = row * 5 + col;
                            b.button("·")
                                .width(48)
                                .height(32)
                                .on_click(Msg::Press(i))
                                .bind(&mut board.cells[i]);
                        }
                    });
                }
                b.label("").bind(&mut board.status);
                b.row().spacing(8).children(|b| {
                    b.button("Retry").on_click(Msg::Retry);
                    b.button("Next puzzle").on_click(Msg::Next);
                });
            });
        });
        board.reset();
        board.show(ui);
        board
    }
}
impl App for Board {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Press(i) if self.lights != 0 => {
                self.moves += 1;
                self.lights ^= toggle_mask(i);
            }
            Msg::Press(_) => return,
            Msg::Next => {
                self.level = (self.level + 1) % PUZZLES.len();
                self.reset();
            }
            Msg::Retry => self.reset(),
        }
        self.show(ui);
    }
}
fn main() -> i32 {
    run(
        WindowOptions::new("Lights Out", 340, 350)
            .app("Lights Out", Icon::Grid)
            .open_functions(),
        Board::new,
    )
}
