//! Native x64 live desktop. Firmware owns device drivers and remains active.
#![no_std]
#![no_main]
extern crate alloc;
#[cfg(not(feature = "bios"))]
#[path = "../../efi/src/efi.rs"]
mod efi;
mod inspector;
#[cfg_attr(feature = "bios", path = "bios.rs")]
mod platform;
use alloc::{format, vec, vec::Vec};
use platform::{Firmware, Input};
use yarixos_gfx::{Canvas, Color, GlyphCache, Point, Size, TextStyle, draw_text};
use yarixos_proto::{Button, Damage, Event, Rect, Request, WindowFlags, WindowKind};
use yarixos_ui::{Fonts, leak_font};
use yarixos_wm::{ClientId, ClientMemory, Config, Engine, HostAction};

struct Pixels(Vec<u32>);
impl ClientMemory for Pixels {
    fn read(&self, _: ClientId, _: u32, offset: usize, dst: &mut [u32]) -> bool {
        let Some(src) = self.0.get(offset..offset.saturating_add(dst.len())) else {
            return false;
        };
        dst.copy_from_slice(src);
        true
    }
}

fn welcome(wm: &mut Engine, fonts: Fonts, now: u64) -> Option<ClientId> {
    let (w, h) = (458, 213);
    let mut pixels = Pixels(vec![0xfff6f9fc; w * h]);
    let mut c = Canvas::new(&mut pixels.0, w as i32, h as i32, w)?;
    let mut cache = GlyphCache::new(128 * 1024);
    let mode = wm.screen_size();
    let info = format!(
        "x86-64    /    {}    /    {} × {}",
        if cfg!(feature = "bios") {
            "BIOS"
        } else {
            "UEFI"
        },
        mode.w,
        mode.h
    );
    for (y, size, color, text) in [
        (47, 32., Color::rgb(15, 55, 89), "YarixOS"),
        (78, 17., Color::rgb(0, 106, 118), info.as_str()),
        (
            119,
            16.,
            Color::rgb(42, 61, 78),
            "Live desktop   ·   Changes stay in memory.",
        ),
        (
            155,
            15.,
            Color::rgb(62, 80, 98),
            "Arrow keys move the pointer. Enter clicks.",
        ),
        (
            181,
            15.,
            Color::rgb(62, 80, 98),
            "F1  About     F2  Theme     F3  Hardware     F10  Off",
        ),
    ] {
        draw_text(
            &mut c,
            &mut cache,
            &TextStyle::new(fonts.ui, size, color),
            Point::new(26, y),
            text,
        );
    }
    window(wm, now, "About YarixOS", w, h, pixels)
}
fn window(
    wm: &mut Engine,
    now: u64,
    title: &str,
    w: usize,
    h: usize,
    pixels: Pixels,
) -> Option<ClientId> {
    let id = wm.client_connected()?;
    let (w, h) = (w as u32, h as u32);
    for request in [
        Request::Hello {
            version: yarixos_proto::VERSION,
            app_name: title.into(),
            icon: 0,
        },
        Request::CreateWindow {
            window: 1,
            kind: WindowKind::Normal,
            parent: 0,
            flags: WindowFlags(0),
            title: title.into(),
            width: w,
            height: h,
            min_width: w,
            min_height: h,
            max_width: w,
            max_height: h,
        },
        Request::AttachBuffer {
            window: 1,
            buffer: 1,
            width: w,
            height: h,
            stride: w,
        },
        Request::Commit {
            window: 1,
            damage: Damage::from_rect(Rect::new(0, 0, w as i32, h as i32)),
        },
    ] {
        wm.client_request(now, id, request, &pixels)
    }
    Some(id)
}
fn desktop(fw: &mut Firmware) -> Option<()> {
    let fonts = Fonts {
        ui: leak_font(include_bytes!("../../../assets/fonts/Lato-Regular.ttf"))?,
        light: leak_font(include_bytes!("../../../assets/fonts/Lato-Light.ttf"))?,
        mono: leak_font(include_bytes!(
            "../../../assets/fonts/SourceCodePro-Regular.ttf"
        ))?,
    };
    let (w, h) = fw.size;
    let mut hardware = inspector::Inspector::scan(fw);
    let apps = yarixos_wm::apps::parse(
        "Hardware Inspector,settings,/hardware\nAbout YarixOS,info,/about\nSwitch theme,settings,/theme\nShut down,power,/off",
    )
    .entries;
    let mut wm = Engine::new(
        Config {
            screen: Size::new(w, h),
            fixed_resolution: true,
            software_cursor: true,
            reduce_motion: true,
            apps,
            clock: true,
            ..Config::default()
        },
        fonts,
    );
    let mut surface = vec![0u32; w as usize * h as usize];
    wm.pointer_motion(0, w * 3 / 4, h * 3 / 4);
    let mut about = Some(welcome(&mut wm, fonts, 0)?);
    let mut now = 0;
    let mut buttons = [false; 2];
    loop {
        while let Some((id, event)) = wm.next_event() {
            hardware.event(&mut wm, fonts, now, id, &event);
            if matches!(event, Event::CloseRequested { .. }) && about == Some(id) {
                wm.client_disconnected(now, id);
                about = None;
            }
        }
        while let Some(action) = wm.next_action() {
            match action {
                HostAction::PowerOff => fw.power(false),
                HostAction::Reboot => fw.power(true),
                HostAction::OpenDesktop(_) => {
                    if let Some(id) = about.take() {
                        wm.client_disconnected(now, id)
                    }
                    about = welcome(&mut wm, fonts, now)
                }
                HostAction::Launch { command } | HostAction::LaunchPinned(command) => {
                    match command.as_str() {
                        "/hardware" => hardware.open(&mut wm, fonts, now),
                        "/off" => fw.power(false),
                        "/theme" => wm.set_dark(!wm.dark()),
                        "/about" => {
                            if let Some(id) = about.take() {
                                wm.client_disconnected(now, id)
                            }
                            about = welcome(&mut wm, fonts, now)
                        }
                        _ => (),
                    }
                }
                _ => (),
            }
        }
        wm.tick(now);
        if wm.frame_due(now) {
            let damage = wm.render(now, &mut Canvas::new(&mut surface, w, h, w as usize)?);
            fw.present(&surface, damage.rects());
        }
        let event = fw.wait(
            wm.next_deadline()
                .map(|t| t.saturating_sub(fw.now()).max(1)),
        )?;
        now = now.max(fw.now());
        match event {
            Input::Timer => (),
            Input::Mouse(x, y, b) => {
                wm.pointer_motion_relative(now, x, y);
                for (i, key) in [Button::Left, Button::Right].into_iter().enumerate() {
                    if b[i] != buttons[i] {
                        wm.pointer_button(now, key, b[i])
                    }
                }
                buttons = b;
            }
            Input::Key(scan, ch) => match (scan, ch) {
                (1..=4, _) => {
                    let (x, y) = [(0, -12), (0, 12), (12, 0), (-12, 0)][scan as usize - 1];
                    wm.pointer_motion_relative(now, x, y)
                }
                (11, _) => {
                    if let Some(id) = about.take() {
                        wm.client_disconnected(now, id)
                    }
                    about = welcome(&mut wm, fonts, now)
                }
                (13, _) => hardware.open(&mut wm, fonts, now),
                (14..=16, _) => hardware.action(&mut wm, fonts, now, scan - 14),
                (12, _) => wm.set_dark(!wm.dark()),
                (20, _) => fw.power(false),
                (_, 13 | 32) => {
                    wm.pointer_button(now, Button::Left, true);
                    wm.pointer_button(now, Button::Left, false)
                }
                _ => {
                    let code = match (scan, ch) {
                        (23, _) => 1,
                        (_, 9) => 15,
                        (_, 8) => 14,
                        _ => continue,
                    };
                    wm.key(now, code, true);
                    wm.key(now, code, false)
                }
            },
        }
    }
}

#[cfg(not(feature = "bios"))]
#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(_: efi::Handle, table: *mut efi::SystemTable) -> usize {
    // SAFETY: UEFI passes the live system table and keeps it valid until return.
    if let Some(mut fw) = unsafe { Firmware::start(table) } {
        desktop(&mut fw);
    }
    efi::UNSUPPORTED
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    platform::abort()
}

#[cfg(target_os = "windows")]
mod freestanding;
