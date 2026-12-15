//! Window management state machine, input routing and coordinate translation, shortcuts and
//! shell actions — driven through the public host API with raw protocol clients.

#[path = "common/raw.rs"]
mod raw;

use raw::Raw;
use yarixos_proto::{CursorShape, ErrorCode, Event, Key, KeyState, Request, WindowFlags, WindowStates};
use yarixos_wm::keymap::evdev::*;
use yarixos_wm::*;

fn title_point(i: &WindowInfo) -> (i32, i32) {
    (i.frame.x + 120, i.frame.y + 18)
}

#[test]
fn handshake_create_map_focus_frame_done() {
    let mut r = Raw::new();
    let c = r.eng.client_connected().unwrap();
    r.req(c, Request::GetClipboard);
    assert!(matches!(r.take(c).as_slice(), [Event::Error { code: ErrorCode::Handshake, .. }]));
    r.req(c, Request::Hello { version: yarixos_proto::VERSION, app_name: "t".into(), icon: 3 });
    assert!(matches!(r.take(c).as_slice(), [Event::Welcome { screen_width: 1280, screen_height: 800, dark: false, .. }]));
    r.create(c, 7, 400, 300);
    let ev = r.take(c);
    assert!(matches!(ev.as_slice(), [Event::Configure { window: 7, width: 400, height: 300, .. }]), "{ev:?}");
    // Not visible before its first commit; commit without a buffer is an error.
    assert!(!r.info(c, 7).mapped);
    r.req(c, Request::Commit { window: 7, damage: Default::default() });
    assert!(matches!(r.take(c).as_slice(), [Event::Error { code: ErrorCode::NoBuffer, window: 7 }]));
    r.show(c, 7, 400, 300, 0xFF11_2233);
    let w = r.info(c, 7);
    assert!(w.mapped && w.focused);
    assert_eq!(w.content.size(), Size::new(400, 300));
    assert!(r.eng.work_area().contains_rect(&w.frame), "{:?}", w.frame);
    assert!(r.take(c).contains(&Event::FocusIn { window: 7 }));
    // The commit is acknowledged by FrameDone on the next frame, then the engine idles.
    r.wait(300);
    let ev = r.take(c);
    assert_eq!(ev.iter().filter(|e| matches!(e, Event::FrameDone { window: 7, .. })).count(), 1, "{ev:?}");
    assert!(!r.eng.wants_frame());
    // The client's pixels are on screen.
    let p = w.content.origin();
    assert_eq!(r.fb.pixel(p.x + 200, p.y + 150), Some(0xFF11_2233));
}

#[test]
fn move_by_title_bar_and_keep_reachable() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 400, 300);
    r.wait(300);
    let before = r.info(c, 1).frame;
    let t = title_point(&r.info(c, 1));
    r.drag(t, (t.0 + 100, t.1 + 50));
    assert_eq!(r.info(c, 1).frame, before.translate(100, 50));
    // Far up-left: the title bar stays reachable.
    let t = title_point(&r.info(c, 1));
    r.drag(t, (0, 0));
    let f = r.info(c, 1).frame;
    assert!(f.y >= 0 && f.right() >= 96, "{f:?}");
    // Far down: the title bar stays above the panel.
    let t = title_point(&r.info(c, 1));
    r.drag(t, (600, 799));
    let f = r.info(c, 1).frame;
    assert!(f.y + 38 <= r.eng.work_area().bottom(), "{f:?}");
    // A tiny jiggle (< 4 px) does not move the window.
    let f0 = r.info(c, 1).frame;
    let t = title_point(&r.info(c, 1));
    r.drag(t, (t.0 + 2, t.1 + 1));
    assert_eq!(r.info(c, 1).frame, f0);
}

#[test]
fn resize_from_edges_respects_limits_and_paces_configures() {
    let mut r = Raw::new();
    let c = r.client();
    r.create_ex(c, 1, 300, 200, (200, 150), (600, 400), WindowFlags::RESIZABLE);
    r.show(c, 1, 300, 200, 0xFF00_0000);
    r.wait(300);
    r.take(c);
    let f = r.info(c, 1).frame;
    // Bottom-right corner far out: clamped to the max content size.
    r.move_to(f.right() - 1, f.bottom() - 1);
    assert_eq!(r.eng.cursor(), Some(CursorKind::ResizeNwse));
    r.button(true);
    for k in 1..=5 {
        r.move_to(f.right() - 1 + 200 * k, f.bottom() - 1 + 200 * k);
    }
    // The client never committed during the drag: exactly one configure was sent.
    let cfgs: Vec<_> = r.take(c).into_iter().filter(|e| matches!(e, Event::Configure { .. })).collect();
    assert_eq!(cfgs.len(), 1, "{cfgs:?}");
    assert!(matches!(cfgs[0], Event::Configure { states, .. } if states.has(WindowStates::RESIZING)));
    r.button(false);
    assert_eq!(r.info(c, 1).content.size(), Size::new(600, 400));
    assert_eq!(r.last_configure(c, 1), Some((600, 400)));
    // Left edge dragged far right: min width, right edge anchored.
    let f = r.info(c, 1).frame;
    r.move_to(f.x + 1, f.y + f.h / 2);
    assert_eq!(r.eng.cursor(), Some(CursorKind::ResizeEw));
    r.button(true);
    r.move_to(f.x + 900, f.y + f.h / 2);
    r.button(false);
    let g = r.info(c, 1);
    assert_eq!(g.content.w, 200);
    assert_eq!(g.frame.right(), f.right());
    // A commit acknowledges the configure and lets the next one through.
    r.show(c, 1, 200, 400, 0xFF00_0000);
    assert_eq!(r.last_configure(c, 1), Some((200, 400)));
}

#[test]
fn maximize_and_restore_geometry() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 500, 300);
    r.wait(300);
    let orig = r.info(c, 1).frame;
    let t = title_point(&r.info(c, 1));
    r.click(t.0, t.1);
    r.click(t.0, t.1); // double click
    r.wait(300);
    let w = r.info(c, 1);
    assert_eq!(w.mode, Mode::Maximized);
    let work = r.eng.work_area();
    assert_eq!(w.frame, work);
    assert_eq!(w.content, Rect::new(0, 38, work.w, work.h - 38));
    let ev = r.take(c);
    assert!(ev.iter().any(|e| matches!(e, Event::Configure { width, height, states, .. }
        if *width == work.w as u32 && *height == (work.h - 38) as u32 && states.has(WindowStates::MAXIMIZED))), "{ev:?}");
    // Maximized windows cannot be edge-resized; double-click restores.
    let t = title_point(&r.info(c, 1));
    r.click(t.0, t.1);
    r.click(t.0, t.1);
    r.wait(300);
    assert_eq!(r.info(c, 1).frame, orig);
    assert_eq!(r.info(c, 1).mode, Mode::Normal);
    // The protocol request does the same.
    r.req(c, Request::SetMaximized { window: 1, on: true });
    r.wait(300);
    assert_eq!(r.info(c, 1).frame, work);
    r.req(c, Request::SetMaximized { window: 1, on: false });
    r.wait(300);
    assert_eq!(r.info(c, 1).frame, orig);
}

#[test]
fn dragging_a_maximized_window_restores_it_under_the_pointer() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 500, 300);
    r.wait(300);
    let normal = r.info(c, 1).frame;
    r.req(c, Request::SetMaximized { window: 1, on: true });
    r.wait(300);
    r.drag((640, 15), (700, 200));
    let w = r.info(c, 1);
    assert_eq!(w.mode, Mode::Normal);
    assert_eq!(w.frame.size(), normal.size());
    assert!(w.frame.contains(Point::new(700, 200)));
}

#[test]
fn minimize_restore_and_focus_order() {
    let mut r = Raw::new();
    let a = r.client();
    let b = r.client();
    r.window(a, 1, 400, 300);
    r.window(b, 1, 400, 300);
    r.wait(300);
    assert!(r.info(b, 1).focused);
    // Minimize B with its title-bar button.
    let f = r.info(b, 1).frame;
    let min = (f.right() - 6 - 34 - 36 - 36 + 17, f.y + 19);
    r.click(min.0, min.1);
    r.wait(400);
    assert!(r.info(b, 1).minimized);
    assert!(r.info(a, 1).focused);
    assert!(r.take(b).contains(&Event::FocusOut { window: 1 }));
    // Clicking where B was now hits A (B takes no input while minimized).
    // Restore B from its taskbar button.
    let tb = r.eng.taskbar_button(b, 1).expect("taskbar button");
    r.click(tb.x + tb.w / 2, tb.y + tb.h / 2);
    r.wait(400);
    assert!(!r.info(b, 1).minimized && r.info(b, 1).focused);
    // Clicking the active window's taskbar button minimizes it.
    r.click(tb.x + tb.w / 2, tb.y + tb.h / 2);
    r.wait(400);
    assert!(r.info(b, 1).minimized);
    // Minimize request + Logo+Down.
    r.req(a, Request::Minimize { window: 1 });
    r.wait(400);
    assert!(r.info(a, 1).minimized);
    assert_eq!(r.eng.focused(), None);
}

#[test]
fn click_to_focus_raises_and_delivers_content_coordinates() {
    let mut r = Raw::new();
    let a = r.client();
    let b = r.client();
    r.window(a, 1, 500, 400);
    r.window(b, 1, 500, 400);
    r.wait(300);
    let wa = r.info(a, 1);
    let wb = r.info(b, 1);
    // A point inside A's content but outside B.
    let p = (wa.content.right() - 5, wa.content.y + 60);
    assert!(!wb.frame.contains(Point::new(p.0, p.1)));
    r.take(a);
    r.move_to(p.0, p.1);
    r.button(true);
    let (lx, ly) = (p.0 - wa.content.x, p.1 - wa.content.y);
    let ev = r.take(a);
    assert!(ev.contains(&Event::PointerEnter { window: 1, x: lx, y: ly }), "{ev:?}");
    assert!(ev.contains(&Event::FocusIn { window: 1 }));
    assert!(ev.iter().any(|e| matches!(e, Event::PointerButton { x, y, pressed: true, .. } if *x == lx && *y == ly)));
    let ids: Vec<ClientId> = r.eng.windows().iter().map(|w| w.client).collect();
    assert_eq!(ids.last(), Some(&a), "A raised to the top");
    // While the button is held, motion outside the window still goes to A (grab), in its
    // coordinates, even negative ones.
    let out = (wa.frame.right() + 30, wa.content.y - 10);
    r.move_to(out.0, out.1);
    let (ox, oy) = (out.0 - wa.content.x, out.1 - wa.content.y);
    let ev = r.take(a);
    assert!(ev.contains(&Event::PointerMotion { window: 1, x: ox, y: oy }), "{ev:?}");
    assert!(oy < 0 && ox > wa.content.w);
    r.button(false);
    let ev = r.take(a);
    assert!(ev.iter().any(|e| matches!(e, Event::PointerButton { pressed: false, x, y, .. } if *x == ox && *y == oy)), "{ev:?}");
    // Off the content (now over the desktop): Leave.
    assert!(ev.contains(&Event::PointerLeave { window: 1 }), "{ev:?}");
    // Scroll goes to the window under the pointer.
    r.move_to(wa.content.right() - 10, wa.content.y + 70);
    r.eng.pointer_scroll(r.now, 0, 48);
    r.drain();
    assert!(r.take(a).iter().any(|e| matches!(e, Event::Scroll { dy: 48, .. })));
}

#[test]
fn keyboard_goes_to_the_focused_window_with_layout_applied() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 300, 200);
    r.wait(300);
    r.take(c);
    r.key(KEY_LEFTSHIFT, true);
    r.tap(KEY_A);
    r.key(KEY_LEFTSHIFT, false);
    let keys: Vec<_> = r.take(c).into_iter().filter_map(|e| match e {
        Event::Key { key, state, text, .. } => Some((key, state, text)),
        _ => None,
    }).collect();
    assert_eq!(keys, vec![
        (Key::Shift, KeyState::Pressed, None),
        (Key::Char('a'), KeyState::Pressed, Some('A')),
        (Key::Char('a'), KeyState::Released, None),
        (Key::Shift, KeyState::Released, None),
    ]);
    // AZERTY at runtime.
    r.eng.set_layout(Layout::Fr);
    r.tap(KEY_Q); // the key labelled A on AZERTY
    assert!(r.take(c).iter().any(|e| matches!(e, Event::Key { key: Key::Char('a'), text: Some('a'), .. })));
    r.wait(100); // the panel's layout chip repaints
    // Engine-generated auto-repeat.
    r.key(KEY_A + 1, true); // 's'
    assert_eq!(r.eng.next_deadline().map(|d| d - r.now), Some(500));
    r.wait(600);
    r.key(KEY_A + 1, false);
    let reps = r.take(c).iter().filter(|e| matches!(e, Event::Key { state: KeyState::Repeat, text: Some('s'), .. })).count();
    assert!((2..=5).contains(&reps), "{reps} repeats");
    assert_eq!(r.eng.next_deadline().map(|d| d > r.now + 1000), Some(true), "only the clock remains");
}

#[test]
fn alt_tab_alt_f4_and_tiling_shortcuts() {
    let mut r = Raw::new();
    let a = r.client();
    let b = r.client();
    r.window(a, 1, 400, 300);
    r.window(b, 1, 400, 300);
    r.wait(300);
    // Alt+Tab: the previously focused window.
    r.key(KEY_LEFTALT, true);
    r.tap(KEY_TAB);
    assert!(r.eng.switcher_open());
    r.wait(50);
    r.key(KEY_LEFTALT, false);
    assert!(!r.eng.switcher_open());
    assert!(r.info(a, 1).focused);
    // The client saw Alt (so its modifier state stays consistent) but not Tab.
    let ev = r.take(a);
    assert!(!ev.iter().any(|e| matches!(e, Event::Key { key: Key::Tab, .. })));
    // Alt+Tab twice within one hold goes back to the same window; Escape cancels.
    r.key(KEY_LEFTALT, true);
    r.tap(KEY_TAB);
    r.tap(KEY_ESC);
    r.key(KEY_LEFTALT, false);
    assert!(r.info(a, 1).focused);
    // Alt+F4 asks the client to close.
    r.key(KEY_LEFTALT, true);
    r.tap(KEY_F4);
    r.key(KEY_LEFTALT, false);
    assert!(r.take(a).contains(&Event::CloseRequested { window: 1 }));
    // Logo+Left / Logo+Up / Logo+Down.
    r.key(KEY_LEFTMETA, true);
    r.tap(KEY_LEFT);
    r.wait(300);
    let work = r.eng.work_area();
    assert_eq!(r.info(a, 1).mode, Mode::TiledLeft);
    assert_eq!(r.info(a, 1).frame, Rect::new(0, 0, work.w / 2, work.h));
    r.tap(KEY_UP);
    r.wait(300);
    assert_eq!(r.info(a, 1).mode, Mode::Maximized);
    r.tap(KEY_DOWN);
    r.wait(300);
    assert_eq!(r.info(a, 1).mode, Mode::Normal);
    r.tap(KEY_DOWN);
    r.key(KEY_LEFTMETA, false);
    r.wait(300);
    assert!(r.info(a, 1).minimized);
    // The logo key was used with other keys: no launcher.
    assert!(!r.eng.launcher_open());
}

#[test]
fn snapping_to_screen_edges() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 400, 300);
    r.wait(300);
    let t = title_point(&r.info(c, 1));
    r.drag(t, (0, 400));
    r.wait(300);
    let w = r.info(c, 1);
    assert_eq!(w.mode, Mode::TiledLeft);
    let t = title_point(&w);
    r.drag(t, (900, 0));
    r.wait(300);
    assert_eq!(r.info(c, 1).mode, Mode::Maximized);
}

#[test]
fn fullscreen_covers_the_panel() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 400, 300);
    r.req(c, Request::SetFullscreen { window: 1, on: true });
    r.wait(300);
    let w = r.info(c, 1);
    assert_eq!(w.frame, Rect::new(0, 0, 1280, 800));
    assert_eq!(w.content, w.frame);
    // A click where the panel was goes to the window.
    r.take(c);
    r.click(30, 780);
    assert!(r.take(c).iter().any(|e| matches!(e, Event::PointerButton { x: 30, y: 780, .. })));
    assert!(!r.eng.launcher_open());
    r.key(KEY_LEFTALT, true);
    r.tap(KEY_F11);
    r.key(KEY_LEFTALT, false);
    assert_eq!(r.info(c, 1).mode, Mode::Normal);
}

#[test]
fn cursor_shapes_follow_the_pointer() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 400, 300);
    r.wait(300);
    let w = r.info(c, 1);
    r.req(c, Request::SetCursor { window: 1, shape: CursorShape::Text });
    r.move_to(w.content.x + 50, w.content.y + 50);
    assert_eq!(r.eng.take_cursor().flatten(), Some(CursorKind::Text));
    r.move_to(w.frame.x + 100, w.frame.y + 10);
    assert_eq!(r.eng.cursor(), Some(CursorKind::Arrow));
    r.move_to(w.frame.x + 100, w.frame.bottom());
    assert_eq!(r.eng.cursor(), Some(CursorKind::ResizeNs));
    r.move_to(w.frame.right(), w.frame.y);
    assert_eq!(r.eng.cursor(), Some(CursorKind::ResizeNesw));
    r.req(c, Request::SetCursor { window: 1, shape: CursorShape::Hidden });
    r.move_to(w.content.x + 60, w.content.y + 60);
    assert_eq!(r.eng.cursor(), None);
    assert_eq!(r.eng.take_cursor(), Some(None));
    assert_eq!(r.eng.take_cursor(), None, "reported once");
}

#[test]
fn launcher_filter_and_launch() {
    let mut r = Raw::new();
    r.tap(KEY_LEFTMETA);
    assert!(r.eng.launcher_open());
    r.tap(33); // f
    r.tap(23); // i
    r.tap(KEY_ENTER);
    assert_eq!(r.actions, vec![HostAction::Launch { command: "/bin/files".into() }]);
    r.wait(300);
    assert!(!r.eng.launcher_open());
    // Panel button + click outside closes it.
    let p = r.eng.work_area().bottom() + 8 + 24;
    r.click(30, p);
    r.wait(300);
    assert!(r.eng.launcher_open());
    r.click(1000, 200);
    r.wait(300);
    assert!(!r.eng.launcher_open());
    // Alt+F1 toggles.
    r.key(KEY_LEFTALT, true);
    r.tap(KEY_F1);
    r.key(KEY_LEFTALT, false);
    assert!(r.eng.launcher_open());
    r.tap(KEY_ESC);
    r.wait(300);
    assert!(!r.eng.launcher_open());
}

#[test]
fn quick_menu_power_and_theme() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 300, 200);
    r.wait(300);
    r.take(c);
    let s = r.eng.screen_size();
    let power = (s.w - 8 - 6 - 19, s.h - 8 - 24);
    r.click(power.0, power.1);
    assert!(r.eng.menu_open());
    // Keyboard: first item is the theme toggle.
    r.tap(KEY_DOWN);
    r.tap(KEY_ENTER);
    assert!(r.eng.dark());
    assert!(r.take(c).contains(&Event::ThemeChanged { dark: true }));
    // Last item: shut down.
    r.tap(KEY_UP);
    r.tap(KEY_ENTER);
    assert_eq!(r.actions.last(), Some(&HostAction::PowerOff));
    assert!(!r.eng.menu_open());
    // Layout chip on the panel cycles the layout.
    assert_eq!(r.eng.layout(), Layout::Us);
}

#[test]
fn dialogs_center_on_parent_and_follow_it() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 600, 400);
    r.req(c, Request::CreateWindow {
        window: 2,
        kind: yarixos_proto::WindowKind::Dialog,
        parent: 1,
        flags: WindowFlags::NONE,
        title: "Confirm".into(),
        width: 300,
        height: 120,
        min_width: 1,
        min_height: 1,
        max_width: 0,
        max_height: 0,
    });
    r.show(c, 2, 300, 120, 0xFFFF_FFFF);
    r.wait(300);
    let p = r.info(c, 1).frame;
    let d = r.info(c, 2).frame;
    assert!((p.x + p.w / 2 - (d.x + d.w / 2)).abs() <= 1 && (p.y + p.h / 2 - (d.y + d.h / 2)).abs() <= 1);
    // Clicking the parent raises it, and its dialog stays above.
    r.click(p.x + 10, p.y + 60);
    let order: Vec<u32> = r.eng.windows().iter().map(|w| w.id).collect();
    assert_eq!(order, vec![1, 2]);
    // Not resizable: no resize cursor on its edge.
    r.move_to(d.right(), d.y + d.h / 2);
    assert_eq!(r.eng.cursor(), Some(CursorKind::Arrow));
}

#[test]
fn clock_shows_uptime_or_wall_time_and_wakes_once_a_minute() {
    let mut r = Raw::new();
    r.wait(100);
    let d = r.eng.next_deadline().unwrap();
    assert_eq!(d % 60_000, 0);
    r.eng.set_wall_clock(r.now, Some(1_000_000_000_000 + 30_000));
    r.wait(100); // the clock face repaints
    let d = r.eng.next_deadline().unwrap();
    assert!(d > r.now && d <= r.now + 60_000);
    let mut quiet = Raw::with(Config { clock: false, ..Config::default() });
    quiet.wait(100);
    assert_eq!(quiet.eng.next_deadline(), None);
}

#[test]
fn window_mapped_under_a_still_pointer_gets_enter_and_cursor() {
    let mut r = Raw::new();
    let a = r.client();
    r.window(a, 1, 500, 400);
    r.wait(300);
    let ca = r.info(a, 1).content;
    r.move_to(ca.x + ca.w / 2, ca.y + ca.h / 2);
    r.req(a, Request::SetCursor { window: 1, shape: CursorShape::Text });
    assert_eq!(r.eng.cursor(), Some(CursorKind::Text));
    // A big centred window appears under the pointer, which does not move.
    let b = r.client();
    r.create_ex(b, 1, 1000, 650, (1, 1), (0, 0), WindowFlags::CENTERED);
    let (w, h) = r.last_configure(b, 1).unwrap();
    r.take(b);
    r.show(b, 1, w, h, 0xFF00_8000);
    r.wait(300);
    let cb = r.info(b, 1).content;
    assert!(cb.contains(r.eng.pointer()), "{cb:?}");
    assert_eq!(r.eng.cursor(), Some(CursorKind::Arrow), "the new window's cursor, not the covered one's");
    let ev = r.take(b);
    assert!(ev.iter().any(|e| matches!(e, Event::PointerEnter { window: 1, .. })), "{ev:?}");
    assert!(r.take(a).iter().any(|e| matches!(e, Event::PointerLeave { window: 1 })));
}

#[test]
fn frames_keep_their_grid_when_the_host_wakes_late() {
    // A host whose timer always fires 3 ms late must still get one frame per interval, not
    // one per interval + 3 ms (macOS coalesces QEMU timers like this).
    let mut r = Raw::new();
    let start = r.now;
    let mut t = start;
    let mut frames = 0;
    while t < start + 1000 {
        if r.eng.frame_due(t) {
            r.eng.render(t, &mut r.fb.canvas());
            frames += 1;
        }
        // Something changes every frame (an animation, a dragged window).
        r.eng.damage_all();
        t = r.eng.next_deadline().unwrap().max(t) + 3;
    }
    assert!((60..=63).contains(&frames), "{frames} frames in 1 s");
}

#[test]
fn desktop_context_menu_clamps_dismisses_and_launches_terminal_once() {
    let mut r = Raw::with(Config {
        apps: vec![AppEntry::new("Terminal", Icon::Terminal, "/bin/terminal")],
        ..Config::default()
    });
    let right_click = |r: &mut Raw, x, y| {
        r.move_to(x, y);
        for pressed in [true, false] {
            r.eng.pointer_button(r.now, yarixos_proto::Button::Right, pressed);
            r.drain();
        }
    };
    right_click(&mut r, 100, 100);
    assert!(r.eng.menu_open());
    r.tap(KEY_ESC);
    assert!(!r.eng.menu_open());

    right_click(&mut r, 100, 100);
    r.click(50, 50);
    assert!(!r.eng.menu_open());
    assert!(r.actions.is_empty());

    let screen = r.eng.screen_size();
    right_click(&mut r, screen.w - 1, 100);
    assert!(r.eng.menu_open());
    r.click(screen.w - 40, 125);
    assert!(!r.eng.menu_open());
    assert!(matches!(r.actions.as_slice(), [HostAction::Launch { command }] if command == "/bin/terminal"));
}

#[test]
fn network_arrows_open_monitor_network_view() {
    let mut r = Raw::new();
    r.click(1075, 768);
    assert_eq!(r.actions, vec![HostAction::Launch { command: "/bin/monitor --network".into() }]);
}

#[test]
fn speaker_drag_changes_volume_and_context_item_plays_preview() {
    let mut r = Raw::new();
    r.eng.set_audio_volume(Some(65));
    // 1280x800 desktop at 100%: start inside the speaker and drag beyond its track.
    r.move_to(980, 768);
    r.button(true);
    r.move_to(750, 768);
    r.move_to(1100, 768);
    r.button(false);
    assert!(r.actions.iter().any(|a| matches!(a, HostAction::SetVolume(0))));
    assert!(matches!(r.actions.last(), Some(HostAction::SetVolume(100))));
    r.actions.clear();
    r.move_to(950, 768);
    for pressed in [true, false] {
        r.eng.pointer_button(r.now, yarixos_proto::Button::Right, pressed);
    }
    assert!(r.eng.menu_open());
    r.click(845, 713);
    assert!(matches!(r.actions.as_slice(), [HostAction::TestSound]));
    assert!(!r.eng.menu_open());
}

#[test]
fn desktop_double_click_opens_home_or_the_selected_link() {
    let mut r = Raw::new();
    let link = "/data/home/Desktop/Project notes.ylink";
    r.eng.set_desktop_links(vec![AppEntry::new("Project notes", Icon::FileText, link)]);
    r.click(55, 40);
    assert!(r.actions.is_empty());
    r.click(55, 40);
    assert_eq!(r.actions.pop(), Some(HostAction::OpenDesktop(None)));
    r.click(55, 120);
    r.click(55, 120);
    assert_eq!(r.actions.pop(), Some(HostAction::OpenDesktop(Some(link.into()))));
}

#[test]
fn pinned_terminal_and_agent_control_their_own_windows() {
    let mut r = Raw::with(Config {
        apps: vec![AppEntry::new("Terminal", Icon::Terminal, "/bin/terminal"),
                   AppEntry::new("Agent", Icon::Star, "/bin/terminal /bin/agent")],
        ..Config::default()
    });
    r.eng.set_quick_launch(vec!["/bin/terminal".into(), "/bin/terminal /bin/agent".into()]);
    let mut windows = Vec::new();
    for command in ["/bin/terminal", "/bin/terminal /bin/agent"] {
        let c = r.eng.client_connected_for(Some(command.into())).unwrap();
        r.req(c, Request::Hello { version: yarixos_proto::VERSION, app_name: "Terminal".into(), icon: 0 });
        r.window(c, 1, 340, 200);
        windows.push(c);
    }
    r.wait(300);
    let terminal = r.eng.taskbar_button(windows[0], 1).unwrap();
    let agent = r.eng.taskbar_button(windows[1], 1).unwrap();
    assert_eq!(terminal.w, 34);
    assert!(terminal.right() <= agent.x);
    r.click(agent.x + 10, agent.y + 10);
    r.wait(300);
    assert!(r.info(windows[1], 1).minimized);
    r.click(agent.x + 10, agent.y + 10);
    r.wait(300);
    assert!(r.info(windows[1], 1).focused);
    assert!(!r.actions.iter().any(|a| matches!(a, HostAction::LaunchPinned(_))));
    r.eng.set_quick_launch(vec!["/bin/terminal".into()]);
    assert!(r.eng.taskbar_button(windows[1], 1).unwrap().w > agent.w);
}

#[test]
fn desktop_copy_updates_files_and_invalidates_an_older_cut() {
    let mut r = Raw::new();
    let files = r.client();
    r.req(files, Request::WatchFileClipboard);
    r.take(files);
    r.req(files, Request::SetFileClipboard { paths: "/data/old".into(), cut: true });
    r.take(files);
    let path = "/data/home/Desktop/New note.txt";
    r.eng.set_desktop_links(vec![AppEntry::new("New note.txt", Icon::File, path)]);
    r.eng.pointer_motion(r.now, 55, 120);
    for pressed in [true, false] {
        r.eng.pointer_button(r.now, yarixos_proto::Button::Right, pressed);
    }
    r.click(110, 144);
    assert!(r.take(files).contains(&Event::FileClipboard { paths: path.into(), cut: false }));
    r.req(files, Request::FinishFileCut { paths: "/data/old".into() });
    r.req(files, Request::GetClipboard);
    assert!(r.take(files).contains(&Event::Clipboard { text: path.into() }));
    r.req(files, Request::SetClipboard { text: "ordinary text".into() });
    assert!(r.take(files).contains(&Event::FileClipboard { paths: String::new(), cut: false }));
}

#[test]
fn clock_calendar_opens_on_single_click_and_launches_on_double_click() {
    let mut r = Raw::new();
    for (x, y) in [(1180, 768), (1120, 660)] {
        r.click(1180, 768);
        assert!(r.eng.menu_open());
        assert!(r.actions.is_empty());
        if y != 768 {
            r.click(x, y);
            assert!(r.eng.menu_open());
        }
        r.click(x, y);
        assert!(!r.eng.menu_open());
        assert_eq!(r.actions.pop(), Some(HostAction::Launch { command: "app:com.yarixos.calendar".into() }));
    }
    r.click(1180, 768);
    r.wait(500);
    r.click(1180, 768);
    assert!(!r.eng.menu_open());
    assert!(r.actions.is_empty());
}

#[test]
fn launcher_can_browse_back_and_open_an_app_beyond_the_first_page() {
    let apps = (0..16).map(|i| AppEntry::new(&format!("App {i}"), Icon::Grid, &format!("/bin/app{i}"))).collect();
    let mut r = Raw::with(Config { apps, ..Config::default() });
    r.click(35, 768);
    r.wait(200);
    r.click(85, 400); // Open Other apps.
    assert!(r.eng.launcher_open() && r.actions.is_empty());
    r.click(346, 703);
    r.click(237, 703);
    r.click(346, 703);
    r.click(85, 400);
    assert_eq!(r.actions, vec![HostAction::Launch { command: "/bin/app15".into() }]);
}

#[test]
fn category_navigation_keeps_the_menu_open_until_an_app_is_chosen() {
    for classic in [false, true] {
        let apps = vec![
            AppEntry::new("Editor", Icon::Edit, "/bin/editor"),
            AppEntry::new("Files", Icon::Folder, "/bin/files"),
        ];
        let mut r = Raw::with(Config { classic, apps, ..Config::default() });
        r.tap(KEY_LEFTMETA);
        r.wait(200);
        r.tap(KEY_ENTER); // Accessories
        r.tap(KEY_ESC);
        assert!(r.eng.launcher_open() && r.actions.is_empty());
        r.tap(if classic { KEY_DOWN } else { KEY_RIGHT }); // File managers
        r.tap(KEY_ENTER);
        r.tap(KEY_ENTER);
        assert_eq!(r.actions, vec![HostAction::Launch { command: "/bin/files".into() }]);
    }
}

#[test]
fn capture_keeps_relative_motion_and_releases_on_focus_change() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 400, 300);
    r.wait(300);
    r.req(c, Request::SetPointerCapture { window: 1, on: true });
    r.take(c);
    let origin = r.eng.pointer();
    r.eng.pointer_motion_relative(400, 2400, -700);
    r.eng.pointer_motion_relative(401, 300, 50);
    r.drain();
    assert_eq!(r.eng.pointer(), origin);
    assert_eq!(r.eng.cursor(), None);
    assert!(r.take(c).contains(&Event::PointerDelta { window: 1, dx: 2700, dy: -650 }));
    let other = r.client();
    r.window(other, 1, 300, 200);
    r.wait(300);
    r.take(c);
    r.req(c, Request::SetPointerCapture { window: 1, on: true });
    r.eng.pointer_motion_relative(800, 100, 50);
    r.drain();
    assert_ne!(r.eng.pointer(), origin);
    assert!(!r.take(c).iter().any(|e| matches!(e, Event::PointerDelta { .. })));
}

#[test]
fn vibe_racer_launches_from_the_same_folder_as_vibe_strike() {
    for classic in [false, true] {
        let apps = vec![
            AppEntry::new("Vibe Strike", Icon::Grid, "/bin/vibestrike"),
            AppEntry::new("Vibe Racer", Icon::Grid, "/bin/viberacer"),
        ];
        let mut r = Raw::with(Config { classic, apps, ..Config::default() });
        r.tap(KEY_LEFTMETA);
        r.wait(200);
        r.tap(KEY_ENTER);
        r.tap(if classic { KEY_DOWN } else { KEY_RIGHT });
        r.tap(KEY_ENTER);
        assert_eq!(r.actions, vec![HostAction::Launch { command: "/bin/viberacer".into() }]);
    }
}

#[test]
fn workspace_focus_tasks_and_quarter_tiles() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 400, 300);
    r.wait(300);
    r.key(KEY_LEFTMETA, true);
    r.tap(KEY_RIGHT);
    r.key(KEY_LEFTSHIFT, true);
    r.tap(KEY_DOWN);
    r.key(KEY_LEFTSHIFT, false);
    r.wait(300);
    let w = r.eng.work_area();
    assert_eq!(r.info(c, 1).frame, Rect::new(w.w/2, w.h/2, w.w-w.w/2, w.h-w.h/2));
    r.key(KEY_LEFTCTRL, true);
    r.tap(KEY_RIGHT);
    assert_eq!(r.eng.focused(), None);
    assert!(r.eng.taskbar_button(c, 1).is_none());
    r.window(c, 2, 400, 300);
    r.tap(KEY_LEFT);
    assert!(r.info(c, 1).focused);
    r.key(KEY_LEFTSHIFT, true);
    r.tap(KEY_RIGHT);
    assert!(r.info(c, 1).focused);
    assert!(r.eng.taskbar_button(c, 2).is_some());
    r.key(KEY_LEFTSHIFT, false);
    r.tap(KEY_LEFT);
    assert_eq!(r.eng.focused(), None);
}

#[test]
fn single_use_file_drop_and_shared_clipboard() {
    let mut r = Raw::new();
    let a = r.client();
    let b = r.client();
    r.window(a, 1, 400, 300);
    r.key(KEY_LEFTMETA, true);
    r.tap(KEY_LEFT);
    r.window(b, 2, 400, 300);
    r.tap(KEY_RIGHT);
    r.key(KEY_LEFTMETA, false);
    r.wait(300);
    r.take(b);
    r.req(b, Request::WatchFileClipboard);
    r.req(a, Request::SetFileClipboard { paths: "/data/one\0/data/two".into(), cut: false });
    r.req(b, Request::GetClipboard);
    assert!(r.take(b).contains(&Event::Clipboard { text: "/data/one\n/data/two".into() }));
    r.req(a, Request::SetClipboard { text: "Привет".into() });
    r.req(b, Request::GetClipboard);
    let events = r.take(b);
    assert!(events.contains(&Event::Clipboard { text: "Привет".into() }));
    assert!(events.contains(&Event::FileClipboard { paths: String::new(), cut: false }));
    let offer = Request::DropFile { path: "/data/test file".into() };
    r.req(a, offer.clone());
    r.drag((300, 200), (900, 200));
    r.req(a, offer.clone());
    r.req(a, offer);
    let drops: Vec<_> = r.take(b).into_iter().filter(|e| matches!(e, Event::FileDropped { .. })).collect();
    assert_eq!(drops, [Event::FileDropped { window: 2, path: "/data/test file".into() }]);
}

#[test]
fn background_dialog_does_not_steal_focus_and_moves_with_parent() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 600, 400);
    r.key(KEY_LEFTMETA, true);
    r.key(KEY_LEFTCTRL, true);
    r.tap(KEY_RIGHT);
    r.window(c, 3, 400, 300);
    r.req(c, Request::CreateWindow {
        window: 2,
        kind: yarixos_proto::WindowKind::Dialog,
        parent: 1,
        flags: WindowFlags::NONE,
        title: "Confirm".into(),
        width: 300,
        height: 120,
        min_width: 1,
        min_height: 1,
        max_width: 0,
        max_height: 0,
    });
    r.show(c, 2, 300, 120, 0xFFFF_FFFF);
    assert!(r.info(c, 3).focused);
    r.tap(KEY_LEFT);
    r.key(KEY_LEFTSHIFT, true);
    r.tap(KEY_RIGHT);
    r.key(KEY_LEFTSHIFT, false);
    assert!(r.eng.taskbar_button(c, 1).is_some());
    r.tap(KEY_LEFT);
    assert_eq!(r.eng.focused(), None);
}

#[test]
fn corner_drag_restores_original_frame() {
    let mut r = Raw::new();
    let c = r.client();
    r.window(c, 1, 400, 300);
    r.wait(300);
    let before = r.info(c, 1);
    r.drag(title_point(&before), (0, 0));
    r.wait(300);
    assert_eq!(r.info(c, 1).mode, Mode::Corner(false, false));
    r.key(KEY_LEFTMETA, true);
    r.tap(KEY_DOWN);
    r.key(KEY_LEFTMETA, false);
    r.wait(300);
    assert_eq!(r.info(c, 1).frame, before.frame);
}

#[test]
fn restore_placement_before_and_after_client_mapping() {
    let mut r = Raw::new();
    let a = r.client();
    let b = r.client();
    r.eng.place_client(a, 2);
    r.window(a, 1, 400, 300);
    assert_eq!(r.eng.client_workspace(a), Some(2));
    assert_eq!(r.eng.focused(), None);
    r.window(b, 2, 400, 300);
    assert!(r.info(b, 2).focused);
    r.eng.place_client(b, 3);
    assert_eq!(r.eng.focused(), None);
    r.eng.show_workspace(2);
    assert!(r.info(a, 1).focused);
    r.eng.show_workspace(3);
    assert!(r.info(b, 2).focused);
    r.eng.show_workspace(4);
    assert_eq!(r.eng.workspace(), 3);
}
