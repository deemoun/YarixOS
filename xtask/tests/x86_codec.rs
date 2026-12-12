//! Standalone host tests for the same topology walk the native driver uses.
#[path = "../../kernel/src/arch/x86_64/hda/route.rs"]
mod route;
use route::Routing;
use std::cell::RefCell;

#[derive(Default)]
struct Mock(RefCell<Vec<(u32, u32)>>);
impl Routing for Mock {
    fn verb(&self, n: u32, v: u32) -> Option<u32> {
        Some(match (n, v) {
            (1, 0xf0004) => 0x20008,
            (2, 0xf0009) => 1,                // stereo DAC
            (3, 0xf0009) => 0x200002,         // mixer with input amp
            (4 | 7, 0xf0009) => 0x300000,     // selectors
            (5 | 8 | 9, 0xf0009) => 0x400000, // pins
            (6, 0xf0009) => 0x100001,
            (5 | 6, 0xf000e) => 1,
            (3 | 4, 0xf000e) => 2,
            (7, 0xf000e) => 0x82, // long range list
            (5, 0xf0200) => 4,
            (4, 0xf0200) => 0x305, // cycle, then mixer
            (3, 0xf0200) => 0x204, // cycle, then DAC
            (1, 0xf000d) => 32,
            (6, 0xf0200) => 7,
            (7, 0xf0200) => 0x80090008, // inputs 8..9
            (8, 0xf000c) => 0,
            (9, 0xf000c) => 32,
            (9, 0xf1c00) => 10 << 20,
            (_, v) if v < 0x80000 => {
                self.0.borrow_mut().push((n, v));
                0
            }
            _ => return None,
        })
    }
}
#[test]
fn output_avoids_cycle_and_unmutes_selected_mixer_input() {
    let codec = Mock::default();
    assert_eq!(codec.route(1, 5, false), Some(2));
    assert_eq!(*codec.0.borrow(), [(3, 0x37120), (4, 0x70101)]);
}
#[test]
fn input_expands_long_connection_range_and_selects_mic() {
    let codec = Mock::default();
    assert_eq!(codec.route(1, 6, true), Some(9));
    assert_eq!(*codec.0.borrow(), [(7, 0x70101)]);
}
#[test]
fn missing_converter_does_not_change_routing() {
    let codec = Mock::default();
    assert_eq!(codec.route(1, 6, false), None);
    assert!(codec.0.borrow().is_empty());
}
