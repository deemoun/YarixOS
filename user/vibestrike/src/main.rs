#![no_std]
#![no_main]
extern crate alloc;
mod combat;
mod sound;
use combat::{Drone, Loadout};
use yarixos_app::{Connection, Event, WindowOptions};
use yarixos_gfx::{Canvas, Color, Rect, Region};
use yarixos_proto::{Button, Key, KeyState};
use yarixos_rt::{Error, Result, time::Instant};
yarixos_rt::entry!(main);
const DEFAULT_WIDTH: i32 = 960;
const DEFAULT_HEIGHT: i32 = 600;
const MAP: [&[u8]; 11] = [
    b"################",
    b"#.....#........#",
    b"#.....#..CC....#",
    b"#..............#",
    b"#..CC....##....#",
    b"#........##....#",
    b"#....C.........#",
    b"###..C..CCC....#",
    b"#..............#",
    b"#..............#",
    b"################",
];
const DRONE: [&[u8]; 10] = [
    b"...22..22...",
    b"..23322332..",
    b".2333333332.",
    b"233111111332",
    b"233144441332",
    b".2333333332.",
    b"..22222222..",
    b"..35....53..",
    b".35......53.",
    b".2........2.",
];
fn tile(x: i32, y: i32) -> u8 {
    MAP.get(y as usize)
        .and_then(|r| r.get(x as usize))
        .copied()
        .unwrap_or(b'#')
}
fn pass(x: f32, y: f32) -> bool {
    [-0.18, 0.18].into_iter().all(|a| {
        [-0.18, 0.18]
            .into_iter()
            .all(|b| tile((x + a) as i32, (y + b) as i32) == b'.')
    })
}
struct Game {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    keys: [bool; 6],
    pitch: i32,
    alive: [bool; 5],
    health: i32,
    time: f32,
    drones: [Drone; 5],
    gun: Loadout,
    held: bool,
    flash: f32,
    pain: f32,
    fire: bool,
    active: bool,
}
impl Game {
    fn new() -> Self {
        Self {
            x: 1.8,
            y: 3.5,
            dx: 1.,
            dy: 0.,
            keys: [false; 6],
            pitch: 0,
            alive: [true; 5],
            health: 100,
            time: 0.,
            drones: core::array::from_fn(Drone::new),
            gun: Loadout::new(),
            held: false,
            flash: 0.,
            pain: 0.,
            fire: false,
            active: true,
        }
    }
    fn count(&self) -> usize {
        self.alive.iter().filter(|v| **v).count()
    }
    fn turn(&mut self, radians: f32) {
        // Half-angle rotation keeps the facing vector stable for large mouse deltas.
        let mut angle = radians % core::f32::consts::TAU;
        while angle.abs() > 0.00001 {
            let step = angle.clamp(-0.15, 0.15);
            let t = step * 0.5;
            let c = (1. - t * t) / (1. + t * t);
            let s = 2. * t / (1. + t * t);
            let (x, y) = (self.dx * c - self.dy * s, self.dy * c + self.dx * s);
            let norm = 1.5 - 0.5 * (x * x + y * y);
            self.dx = x * norm;
            self.dy = y * norm;
            angle -= step;
        }
    }
    fn tick(&mut self, dt: f32) {
        let k = |i: usize| self.keys[i] as i32 as f32;
        let forward = k(0) - k(1);
        let side = k(3) - k(2);
        let turn = (k(5) - k(4)) * dt * 2.;
        self.turn(turn);
        let speed = dt
            * 2.4
            * if forward != 0. && side != 0. {
                0.707
            } else {
                1.
            };
        let x = self.x + (self.dx * forward - self.dy * side) * speed;
        if pass(x, self.y) {
            self.x = x
        }
        let y = self.y + (self.dy * forward + self.dx * side) * speed;
        if pass(self.x, y) {
            self.y = y
        }
        self.advance_drones(dt);
        self.gun.tick(dt);
        self.time += dt;
        self.flash = (self.flash - dt).max(0.);
        self.pain = (self.pain - dt).max(0.);
    }
    fn ray(&self, rx: f32, ry: f32) -> (f32, bool, u8, f32) {
        let (mut x, mut y) = (self.x as i32, self.y as i32);
        let ax = 1. / rx.abs().max(0.00001);
        let ay = 1. / ry.abs().max(0.00001);
        let sx = if rx < 0. { -1 } else { 1 };
        let sy = if ry < 0. { -1 } else { 1 };
        let mut tx = (if sx < 0 {
            self.x - x as f32
        } else {
            x as f32 + 1. - self.x
        }) * ax;
        let mut ty = (if sy < 0 {
            self.y - y as f32
        } else {
            y as f32 + 1. - self.y
        }) * ay;
        loop {
            let side = ty < tx;
            let d = if side {
                y += sy;
                let d = ty;
                ty += ay;
                d
            } else {
                x += sx;
                let d = tx;
                tx += ax;
                d
            };
            let material = tile(x, y);
            if material != b'.' {
                let u = if side {
                    self.x + d * rx
                } else {
                    self.y + d * ry
                };
                return (d, side, material, u - u as i32 as f32);
            }
        }
    }
    fn render(&mut self, c: &mut Canvas, audio: &sound::Effects, depth: &mut [f32]) {
        let bounds = c.bounds();
        let (w, h) = (bounds.w, bounds.h);
        let focal = w as f32 * 2. / 3.;
        let pitch = self.pitch * h / 300;
        for y in 0..h {
            let a = if y < h / 2 + pitch {
                let v = (y * 40 / h) as u32;
                0x456979 + v * 0x010101
            } else {
                let v = ((y - h / 2 - pitch) * 42 / h) as u32;
                0x443d36 + v * 0x010101
            };
            rect(c, 0, y, w, 1, a)
        }
        for (col, dep) in depth.iter_mut().enumerate() {
            let offset = (col as f32 - w as f32 / 2.) / focal;
            let (d, side, mat, u) =
                self.ray(self.dx - self.dy * offset, self.dy + self.dx * offset);
            *dep = d;
            let height = (focal / d.max(0.05)) as i32;
            let top = (h - height) / 2 + pitch;
            let base = if mat == b'C' { 0xa77340 } else { 0xbbad8c };
            let shade = if side { 0.68 } else { 0.90 };
            let light = shade / (1. + 0.055 * d);
            let tint = |factor: f32| {
                let f = factor * light;
                ((((base >> 16) as f32 * f) as u32) << 16)
                    | ((((base >> 8 & 255) as f32 * f) as u32) << 8)
                    | (((base & 255) as f32 * f) as u32)
            };
            rect(
                c,
                col as i32,
                top,
                1,
                height,
                tint(if u < 0.025 || u > 0.975 { 0.60 } else { 1. }),
            );
            for v in if mat == b'C' {
                [0.08, u, 0.92]
            } else {
                [0.14, 0.78, 0.81]
            } {
                rect(
                    c,
                    col as i32,
                    top + (v * height as f32) as i32,
                    1,
                    (height / 45).max(1),
                    tint(0.65),
                );
            }
        }
        let mut order = core::array::from_fn::<_, 5, _>(|i| {
            let (x, y) = (self.drones[i].x, self.drones[i].y);
            let (a, b) = (x - self.x, y - self.y);
            (a * self.dx + b * self.dy, i, -a * self.dy + b * self.dx)
        });
        order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut target = None;

        for (d, i, lateral) in order {
            if !self.alive[i] || d < 0.12 {
                continue;
            }
            let size = (focal * 0.6875 / d) as i32;
            let cx = w / 2 + (focal * lateral / d) as i32;
            let left = cx - size / 2;
            let top = h / 2 + pitch - size / 2
                + (((self.time * 3. + i as f32) % 2. - 1.).abs() * size as f32 * 0.09) as i32;
            for x in left.max(0)..(left + size).min(w) {
                if depth[x as usize] <= d {
                    continue;
                }
                let sx = ((x - left) * 12 / size) as usize;
                for (row, line) in DRONE.iter().enumerate() {
                    let pixel = line[sx];
                    if pixel == b'.' {
                        continue;
                    }
                    let y1 = top + row as i32 * size / 10;
                    let y2 = top + (row as i32 + 1) * size / 10;
                    let color = match pixel {
                        b'1' => 0x28282e,
                        b'2' => 0x3b4147,
                        b'3' => 0x909899,
                        b'4' => 0xff4c29,
                        _ => 0xfebd53,
                    };
                    rect(c, x, y1, 1, y2 - y1, color);
                    if x == (w / 2) && (y1..y2).contains(&(h / 2)) {
                        target = Some(i)
                    }
                }
            }
        }
        if self.health > 0 && (self.fire || (self.held && self.gun.slot == 1)) && self.gun.shoot() {
            audio.fire(target.is_some());
            self.flash = 0.14;
            if let Some(i) = target {
                self.alive[i] = false
            }
        }
        self.fire = false;
        for drone in &self.drones {
            if let Some(b) = drone.bolt {
                let ax = b.x - self.x;
                let ay = b.y - self.y;
                let z = ax * self.dx + ay * self.dy;
                if z > 0.12 {
                    let x = w / 2 + (focal * (-ax * self.dy + ay * self.dx) / z) as i32;
                    let radius = (5. / z).clamp(1., 10.) as i32;
                    for col in (x - radius).max(0)..=(x + radius).min(w - 1) {
                        if depth[col as usize] > z {
                            rect(c, col, h / 2 + pitch - radius, 1, radius * 2 + 1, 0xff397e);
                        }
                    }
                }
            }
        }
        let (x, y) = (w / 2, h / 2);
        let col = if self.flash > 0. { 0xffce53 } else { 0x97ffd1 };
        rect(c, x - 8, y, 6, 1, col);
        rect(c, x + 3, y, 6, 1, col);
        rect(c, x, y - 8, 1, 6, col);
        rect(c, x, y + 3, 1, 6, col);
        rect(c, w / 2 + 30, h - 29, 36, 29, 0x282f38);
        rect(c, w / 2 + 34, h - 38, 19, 24, 0x485860);
        if self.gun.slot == 1 {
            rect(c, w / 2 + 42, h - 50, 12, 28, 0x39433b);
            rect(c, w / 2 + 52, h - 28, 33, 15, 0x657452);
        }
        draw_ammo(c, &self.gun, h);
        if self.flash > 0.07 {
            rect(c, w / 2 + 38, h - 48, 10, 12, 0xffd25d)
        }
        rect(c, 9, h - 15, 104, 9, 0x23262b);
        rect(
            c,
            11,
            h - 13,
            self.health,
            5,
            if self.pain > 0. { 0xff563b } else { 0x69e3b9 },
        );
        for i in 0..self.count() {
            rect(c, w - 15 - i as i32 * 12, h - 15, 8, 8, 0xffa34d)
        }
    }
}
fn draw_ammo(c: &mut Canvas, gun: &Loadout, h: i32) {
    const DIGITS: [u16; 10] = [
        0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717,
    ];
    let color = if gun.reload > 0. { 0xffc55b } else { 0xe4e7dc };
    let mut x = 128;
    for n in [gun.ammo[gun.slot], gun.reserve[gun.slot]] {
        for digit in [n / 10, n % 10] {
            let bits = DIGITS[digit as usize];
            for row in 0..5 {
                for col in 0..3 {
                    if bits & (1 << (14 - row * 3 - col)) != 0 {
                        rect(c, x + col * 2, h - 18 + row * 2, 2, 2, color);
                    }
                }
            }
            x += 8;
        }
        x += 8;
    }
    rect(c, 146, h - 14, 3, 2, color);
}
fn rect(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, color: u32) {
    if w > 0 && h > 0 {
        c.fill_rect_copy(Rect::new(x, y, w, h), Color(0xff000000 | color))
    }
}
fn main() -> i32 {
    if let Err(e) = run() {
        yarixos_rt::println!("vibestrike: {e}");
        1
    } else {
        0
    }
}
const TITLE: &str =
    "Vibe Strike • Depot   1 Pistol · 2 Rifle · R Reload · F11 Fullscreen · M Music";
fn run() -> Result<()> {
    let mut conn = Connection::connect("Vibe Strike", None)?;
    let mut win = conn.create_window(
        &WindowOptions::new(TITLE, DEFAULT_WIDTH as u32, DEFAULT_HEIGHT as u32).centered(),
    )?;
    let mut g = Game::new();
    let audio = sound::Effects::new();
    let mut depth = alloc::vec::Vec::new();
    let font = yarixos_app::load_font("/fonts/Lato-Regular.ttf")?;
    let mut glyphs = yarixos_gfx::GlyphCache::new(65536);

    let window = win.id();

    let mut last = Instant::now();
    let mut ended = false;
    loop {
        while let Some(e) = conn.poll()? {
            win.handle(&e);
            match e {
                Event::CloseRequested { .. }
                | Event::Key {
                    key: Key::Escape, ..
                } => return Ok(()),
                Event::FocusOut { .. } => {
                    g.active = false;
                    audio.focus(false);
                    g.keys = [false; 6];
                    g.fire = false;
                    g.held = false;
                }
                Event::FocusIn { .. } => {
                    conn.send(&yarixos_proto::Request::SetPointerCapture { window, on: !ended })?;
                    g.active = true;
                    audio.focus(true);
                    last = Instant::now()
                }
                Event::PointerDelta { dx, dy, .. } if g.active && !ended => {
                    g.turn(dx as f32 * 0.004);
                    g.pitch = g.pitch.saturating_sub(dy).clamp(-110, 110);
                }
                Event::PointerButton {
                    button: Button::Left,
                    pressed,
                    ..
                } if g.active && !ended => {
                    g.held = pressed;
                    g.fire |= pressed;
                }
                Event::Key { key, state, .. } => {
                    let down = state == KeyState::Pressed;
                    if down && key == Key::Char('m') {
                        audio.toggle_music();
                    }
                    if down && !ended {
                        match key {
                            Key::Char('1') => g.gun.select(0),
                            Key::Char('2') => g.gun.select(1),
                            Key::Char('r') => g.gun.start_reload(),
                            _ => {}
                        }
                    }
                    if key == Key::F(11) && down && !ended {
                        let fullscreen = !win.states().has(yarixos_proto::WindowStates::FULLSCREEN);
                        conn.send(&yarixos_proto::Request::SetFullscreen {
                            window,
                            on: fullscreen,
                        })?;
                    }
                    if matches!(key, Key::Enter | Key::Char('r')) && down && ended {
                        g = Game::new();
                        ended = false;
                        conn.send(&yarixos_proto::Request::SetPointerCapture { window, on: true })?;
                        win.set_title(&mut conn, TITLE)?
                    }
                    if let Some(i) = [
                        Key::Char('w'),
                        Key::Char('s'),
                        Key::Char('a'),
                        Key::Char('d'),
                        Key::Left,
                        Key::Right,
                    ]
                    .iter()
                    .position(|k| *k == key)
                    {
                        g.keys[i] = state != KeyState::Released
                    }
                }
                _ => {}
            }
        }
        let resized = win.apply_configure(&mut conn)?.is_some();
        if ((!ended && g.active) || resized) && win.visible() && win.can_draw() {
            let dt = last.elapsed().as_secs_f32().min(0.075);
            last = Instant::now();
            let mut canvas = win.canvas().ok_or(Error::INVALID)?;
            let bounds = canvas.bounds();
            if !ended && g.active {
                g.tick(dt);
                depth.resize(bounds.w as usize, 0.);
                g.render(&mut canvas, &audio, &mut depth);
            }
            let finished = !ended && (g.count() == 0 || g.health == 0);
            ended |= finished;
            if ended {
                canvas.fill_rect_copy(bounds, Color(0xff17272c));
                let x = (bounds.w / 2 - 140).max(10);
                let y = bounds.h / 2 - 45;
                for (offset, size, line) in [
                    (
                        0,
                        38.,
                        if g.count() == 0 {
                            "Depot cleared!"
                        } else {
                            "Round lost"
                        },
                    ),
                    (56, 20., "Enter or R   Play again"),
                    (86, 16., "Esc   Exit     •     M   Music"),
                ] {
                    let style = yarixos_gfx::TextStyle::new(font, size, Color(0xffb6efdc));
                    yarixos_gfx::draw_text(
                        &mut canvas,
                        &mut glyphs,
                        &style,
                        yarixos_gfx::Point::new(x, y + offset),
                        line,
                    );
                }
            }
            win.commit(&mut conn, &Region::from_rect(bounds))?;
            if finished {
                conn.send(&yarixos_proto::Request::SetPointerCapture { window, on: false })?;
                win.set_title(
                    &mut conn,
                    if g.count() == 0 {
                        "Vibe Strike • Depot cleared!   R to replay · Esc to exit"
                    } else {
                        "Vibe Strike • Round lost   R to retry · Esc to exit"
                    },
                )?
            }
        }
        conn.wait(None, &mut [])?;
    }
}
