#![no_std]
#![no_main]
extern crate alloc;
mod combat;
mod levels;
mod scenery;
use levels::{LEVELS, Level};
use scenery::Scenery;
mod sound;
use combat::{Loadout, Mutant};
use yarixos_app::{
    Event,
    game::{GameWindow, GridHit, cast_grid},
};
use yarixos_gfx::{Canvas, Color, Point, Rect};
use yarixos_proto::{Button, Key, KeyState};
use yarixos_rt::Result;
yarixos_rt::entry!(main);
const DEFAULT_WIDTH: i32 = 1120;
const DEFAULT_HEIGHT: i32 = 700;
struct Game {
    map: usize,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    keys: [bool; 6],
    pitch: i32,
    alive: alloc::vec::Vec<bool>,
    health: i32,
    time: f32,
    mutants: alloc::vec::Vec<Mutant>,
    order: alloc::vec::Vec<(f32, usize, f32)>,
    gun: Loadout,
    held: bool,
    flash: f32,
    pain: f32,
    fire: bool,
    active: bool,
}
impl Game {
    fn level(&self) -> &'static Level {
        &LEVELS[self.map]
    }
    fn new(map: usize) -> Self {
        Self {
            map,
            x: 1.8,
            y: 3.5,
            dx: 1.,
            dy: 0.,
            keys: [false; 6],
            pitch: 0,
            alive: alloc::vec![true; LEVELS[map].routes.len()],
            health: 100,
            time: 0.,
            mutants: LEVELS[map]
                .routes
                .iter()
                .enumerate()
                .map(|(i, r)| Mutant::new(i, r))
                .collect(),
            order: alloc::vec::Vec::with_capacity(LEVELS[map].routes.len()),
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
        if self.level().pass(x, self.y) {
            self.x = x
        }
        let y = self.y + (self.dy * forward + self.dx * side) * speed;
        if self.level().pass(self.x, y) {
            self.y = y
        }
        self.advance_mutants(dt);
        self.gun.tick(dt);
        self.time += dt;
        self.flash = (self.flash - dt).max(0.);
        self.pain = (self.pain - dt).max(0.);
    }
    fn ray(&self, rx: f32, ry: f32) -> Option<GridHit> {
        cast_grid(
            [self.x, self.y],
            [rx, ry],
            self.level().rows.len() + self.level().rows[0].len(),
            |x, y| {
                let material = self.level().tile(x, y);
                (material != b'.').then_some(material)
            },
        )
    }
    fn render(
        &mut self,
        c: &mut Canvas,
        audio: &sound::Effects,
        depth: &mut [f32],
        scene: &mut Scenery,
    ) {
        let bounds = c.bounds();
        let (w, h) = (bounds.w, bounds.h);
        let focal = w as f32 * 2. / 3.;
        let pitch = self.pitch * h / 300;
        scene.landscape(self, c, depth, focal, h / 2 + pitch);
        self.order.clear();
        for i in 0..self.mutants.len() {
            if !self.alive[i] {
                continue;
            }
            let (x, y) = (self.mutants[i].x, self.mutants[i].y);
            let (a, b) = (x - self.x, y - self.y);
            self.order
                .push((a * self.dx + b * self.dy, i, -a * self.dy + b * self.dx));
        }
        self.order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut target = None;

        for &(d, i, lateral) in &self.order {
            if d < 0.12 {
                continue;
            }
            let size = (focal * 0.91 / d) as i32;
            let cx = w / 2 + (focal * lateral / d) as i32;
            let foot = h / 2 + pitch + (focal * 0.5 / d) as i32;
            let pose = self.mutants[i].pose(self.time, i);
            if scene.mutant(
                c,
                Rect::new(cx - size / 2, foot - size, size, size),
                depth,
                d,
                pose,
                Point::new(w / 2, h / 2),
            ) {
                target = Some(i);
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
        for mutant in &self.mutants {
            if let Some(b) = mutant.bolt {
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
        if target.is_some() {
            rect(c, x, y, 1, 1, 0xffc55b);
        }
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
fn run() -> Result<()> {
    let mut window = GameWindow::open(
        "Vibe Strike",
        LEVELS[0].title,
        DEFAULT_WIDTH as u32,
        DEFAULT_HEIGHT as u32,
    )?;
    let mut scene = Scenery::new();
    let mut g = Game::new(0);
    let audio = sound::Effects::new();
    let mut depth = alloc::vec::Vec::new();
    let font = yarixos_app::load_font("/fonts/Lato-Regular.ttf")?;
    let mut glyphs = yarixos_gfx::GlyphCache::new(65536);

    let mut ended = false;
    loop {
        while let Some(e) = window.poll()? {
            match e {
                Event::CloseRequested { .. } => {
                    window.capture(false)?;
                    return Ok(());
                }
                Event::FocusOut { .. } => {
                    g.active = false;
                    audio.focus(false);
                    g.keys = [false; 6];
                    g.fire = false;
                    g.held = false;
                }
                Event::FocusIn { .. } => {
                    window.capture(!ended)?;
                    g.active = true;
                    audio.focus(true);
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
                    if down
                        && (key == Key::Tab
                            || (ended && matches!(key, Key::Enter | Key::Char('r'))))
                    {
                        let advance = key == Key::Tab || (key == Key::Enter && g.count() == 0);
                        g = Game::new((g.map + advance as usize) % LEVELS.len());
                        ended = false;
                        window.capture(true)?;
                        window.redraw();
                        window.title(g.level().title)?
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
        let was_ended = ended;
        window.frame(!ended, |canvas, dt| {
            let bounds = canvas.bounds();
            if !ended && g.active {
                g.tick(dt);
                depth.resize(bounds.w as usize, 0.);
                g.render(canvas, &audio, &mut depth, &mut scene);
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
                            if g.map == 0 {
                                "Gorge cleared!"
                            } else {
                                "Block cleared!"
                            }
                        } else {
                            "Round lost"
                        },
                    ),
                    (
                        56,
                        20.,
                        if g.count() == 0 {
                            "Enter   Next map     R   Replay"
                        } else {
                            "Enter or R   Retry"
                        },
                    ),
                    (86, 16., "Esc   Exit     •     M   Music"),
                ] {
                    let style = yarixos_gfx::TextStyle::new(font, size, Color(0xffb6efdc));
                    yarixos_gfx::draw_text(
                        canvas,
                        &mut glyphs,
                        &style,
                        yarixos_gfx::Point::new(x, y + offset),
                        line,
                    );
                }
            }
        })?;
        if ended && !was_ended {
            window.capture(false)?;
            window.title(if g.count() == 0 {
                "Vibe Strike • Clear   Enter next map · R replay · Esc exit"
            } else {
                "Vibe Strike • Round lost   R to retry · Esc to exit"
            })?
        }
    }
}
