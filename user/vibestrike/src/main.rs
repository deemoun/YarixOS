#![no_std]
#![no_main]
extern crate alloc;
mod combat;
mod hud;
mod levels;
mod menu;
use menu::{MAPS, MODES, Menu, Options, SCALES};
use yarixos_app::game::{GridCamera, WorldBuffer};
use yarixos_rt::time::Instant;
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
    mode: usize,
    score: [u8; 2],
    respawn: alloc::vec::Vec<f32>,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    keys: [bool; 6],
    pitch: f32,
    duck_keys: [bool; 2],
    duck: f32,
    zooming: bool,
    zoom: f32,
    alive: alloc::vec::Vec<bool>,
    health: i32,
    time: f32,
    mutants: alloc::vec::Vec<Mutant>,
    order: alloc::vec::Vec<(f32, usize, f32)>,
    gun: Loadout,
    held: bool,
    flash: f32,
    draw_in: f32,
    pain: f32,
    fire: bool,
    active: bool,
}
impl Game {
    fn level(&self) -> &'static Level {
        &LEVELS[self.map]
    }
    fn new(o: Options) -> Self {
        let map = o.map;
        let routes = if o.mode == 2 {
            &[][..]
        } else {
            LEVELS[map].routes
        };
        Self {
            map,
            mode: o.mode,
            score: [0; 2],
            respawn: alloc::vec![0.;routes.len()],
            x: 1.8,
            y: 3.5,
            dx: 1.,
            dy: 0.,
            keys: [false; 6],
            pitch: 0.,
            duck_keys: [false; 2],
            duck: 0.,
            zooming: false,
            zoom: 1.,
            alive: alloc::vec![true; routes.len()],
            health: 100,
            time: 0.,
            mutants: routes
                .iter()
                .enumerate()
                .map(|(i, r)| Mutant::new(i, r))
                .collect(),
            order: alloc::vec::Vec::with_capacity(routes.len()),
            gun: Loadout::new(),
            held: false,
            flash: 0.,
            draw_in: 1.,
            pain: 0.,
            fire: false,
            active: true,
        }
    }
    fn eye(&self) -> f32 {
        0.5 - 0.19 * self.duck
    }
    fn clear_input(&mut self) {
        self.duck_keys = [false; 2];
        self.zooming = false;
        self.zoom = 1.;
        self.duck = 0.;
        self.keys = [false; 6];
        self.fire = false;
        self.held = false;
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
    fn won(&self) -> bool {
        match self.mode {
            0 => self.count() == 0,
            1 => self.score[0] >= 10,
            _ => false,
        }
    }
    fn finished(&self) -> bool {
        self.won() || self.score[1] >= 10 || self.health == 0
    }
    fn tick(&mut self, dt: f32) {
        if self.mode == 1 {
            for i in 0..self.alive.len() {
                if !self.alive[i] {
                    self.respawn[i] -= dt;
                    if self.respawn[i] <= 0. {
                        self.mutants[i] = Mutant::new(i, self.level().routes[i]);
                        self.alive[i] = true;
                    }
                }
            }
        }
        let step = dt * 6.;
        let stance = if self.duck_keys.contains(&true) {
            1.
        } else {
            0.
        };
        self.duck += (stance - self.duck).clamp(-step, step);
        let zoom = if self.zooming { 1.5 } else { 1. };
        self.zoom += (zoom - self.zoom).clamp(-step, step);
        let k = |i: usize| self.keys[i] as i32 as f32;
        let forward = k(0) - k(1);
        let side = k(3) - k(2);
        let turn = (k(5) - k(4)) * dt * 2.;
        self.turn(turn / self.zoom);
        let speed = dt
            * 2.4
            * (1. - 0.55 * self.duck)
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
        if self.mode == 1 && self.health == 0 {
            self.score[1] += 1;
            if self.score[1] < 10 {
                self.x = 1.8;
                self.y = 3.5;
                self.dx = 1.;
                self.dy = 0.;
                self.pitch = 0.;
                self.health = 100;
                self.gun = Loadout::new();
                self.draw_in = 1.;
                self.clear_input();
                for m in &mut self.mutants {
                    m.bolt = None;
                }
            }
        }
        self.gun.tick(dt);
        self.draw_in = (self.draw_in - dt * 5.).max(0.);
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
    ) -> bool {
        let bounds = c.bounds();
        let (w, h) = (bounds.w, bounds.h);
        let focal = w as f32 * 2. / 3. * self.zoom;
        let pitch = (self.pitch * h as f32 * self.zoom / 300.) as i32;
        scene.landscape(self, c, depth, focal, h / 2 + pitch);
        let camera = GridCamera {
            origin: [self.x, self.y],
            forward: [self.dx, self.dy],
        };
        self.order.clear();
        for i in 0..self.mutants.len() {
            if !self.alive[i] {
                continue;
            }
            let (x, y) = (self.mutants[i].x, self.mutants[i].y);
            let (z, side) = camera.project([x, y]);
            self.order.push((z, i, side));
        }
        self.order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut target = None;

        for &(d, i, lateral) in &self.order {
            if d < 0.12 {
                continue;
            }
            let size = (focal * 0.91 / d) as i32;
            let cx = w / 2 + (focal * lateral / d) as i32;
            let foot = h / 2 + pitch + (focal * self.eye() / d) as i32;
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
        if self.mode != 2
            && !self.finished()
            && (self.fire || (self.held && self.gun.slot == 1))
            && self.gun.shoot()
        {
            audio.fire(target.is_some());
            self.flash = 0.14;
            if let Some(i) = target {
                self.alive[i] = false;
                if self.mode == 1 {
                    self.respawn[i] = 3.;
                    self.score[0] += 1;
                }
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
                    let radius = (5. * self.zoom / z).clamp(1., 15.) as i32;
                    let cy = h / 2 + pitch + ((self.eye() - 0.5) * focal / z) as i32;
                    for col in (x - radius).max(0)..=(x + radius).min(w - 1) {
                        if depth[col as usize] > z {
                            rect(c, col, cy - radius, 1, radius * 2 + 1, 0xff397e);
                        }
                    }
                }
            }
        }
        target.is_some()
    }
    fn overlay(&self, c: &mut Canvas, hands: &hud::Hands, target: bool) {
        let b = c.bounds();
        let (x, y) = (b.w / 2, b.h / 2);
        if target {
            rect(c, x, y, 1, 1, 0xffc55b);
        }
        let col = if self.flash > 0. { 0xffce53 } else { 0x97ffd1 };
        rect(c, x - 8, y, 6, 1, col);
        rect(c, x + 3, y, 6, 1, col);
        rect(c, x, y - 8, 1, 6, col);
        rect(c, x, y + 3, 1, 6, col);
        if self.mode != 2 {
            hands.draw(c, self);
        }
        hud::draw(c, self);
    }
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
    let options = Options::load();
    let writer = menu::Writer::new()?;
    let mut menu = Menu {
        row: 0,
        options,
        size: (DEFAULT_WIDTH, DEFAULT_HEIGHT),
    };
    let mut window = GameWindow::open(
        "Vibe Strike",
        "Vibe Strike   /   Match setup",
        DEFAULT_WIDTH as u32,
        DEFAULT_HEIGHT as u32,
    )?;
    let mut scene = Scenery::new();
    let hands = hud::Hands::new();
    let mut g = Game::new(options);
    let audio = sound::Effects::new();
    if options.mute {
        audio.toggle_music();
    }
    let mut depth = alloc::vec::Vec::new();
    let mut world = WorldBuffer::default();
    let font = yarixos_app::load_font("/fonts/Lato-Regular.ttf")?;
    let mut glyphs = yarixos_gfx::GlyphCache::new(65536);
    let mut setup = true;
    let mut resume = false;
    let mut ended = false;
    let mut sample = Instant::now();
    let mut frames = 0u32;
    let mut perf = alloc::string::String::new();
    let mut score = alloc::string::String::new();
    let mut previous = [255; 2];
    loop {
        while let Some(e) = window.poll_with_escape()? {
            match e {
                Event::CloseRequested { .. } => {
                    window.capture(false)?;
                    return Ok(());
                }
                Event::FocusOut { .. } => {
                    g.active = false;
                    audio.focus(false);
                    g.clear_input();
                    continue;
                }
                Event::FocusIn { .. } => {
                    g.active = true;
                    window.capture(!setup && !ended)?;
                    audio.focus(!setup || !resume);
                    sample = Instant::now();
                    frames = 0;
                    continue;
                }
                _ => {}
            }
            if !g.active {
                continue;
            }
            if setup {
                let old = menu.options;
                let mut activate = false;
                match e {
                    Event::PointerMotion { x, y, .. } => {
                        if let Some(row) = menu.hit(x, y) {
                            if row != menu.row {
                                menu.row = row;
                                window.redraw()
                            }
                        }
                        continue;
                    }
                    Event::PointerButton {
                        button: Button::Left,
                        pressed: true,
                        x,
                        y,
                        ..
                    } => {
                        let Some(row) = menu.hit(x, y) else { continue };
                        menu.row = row;
                        activate = true
                    }
                    Event::Key {
                        key,
                        state: KeyState::Pressed,
                        ..
                    } => match key {
                        Key::Up => menu.row = (menu.row + 8) % 9,
                        Key::Down | Key::Tab => menu.row = (menu.row + 1) % 9,
                        Key::Left => menu.change(2),
                        Key::Right => menu.change(1),
                        Key::Escape if !resume => return Ok(()),
                        Key::Enter => activate = true,
                        Key::Escape | Key::Char('p') if resume => {
                            menu.row = 0;
                            activate = true
                        }
                        Key::Char('f') => menu.options.slow ^= true,
                        Key::Char('m') => menu.options.mute ^= true,
                        _ => continue,
                    },
                    _ => continue,
                }
                if activate {
                    match menu.row {
                        menu::QUIT => return Ok(()),
                        7 if !resume => window.toggle_fullscreen()?,
                        0 | 7 => {
                            if !resume || menu.row == 7 {
                                g = Game::new(menu.options);
                                previous = [255; 2];
                            } else {
                                menu.options.map = g.map;
                                menu.options.mode = g.mode;
                            }
                            setup = false;
                            ended = false;
                            resume = true;
                            audio.focus(true);
                            window.set_fps(if menu.options.slow { 30 } else { 60 });
                            window.capture(true)?;
                            window.title(g.level().title)?;
                            sample = Instant::now();
                            frames = 0;
                            perf.clear();
                        }
                        _ => menu.change(1),
                    }
                }
                if old.mute != menu.options.mute {
                    audio.toggle_music()
                }
                if old != menu.options || !setup {
                    writer.queue(menu.options)
                }
                window.redraw();
                continue;
            }
            match e {
                Event::PointerDelta { dx, dy, .. } if !ended => {
                    g.turn(dx as f32 * 0.004 / g.zoom);
                    g.pitch = (g.pitch - dy as f32 / g.zoom).clamp(-110., 110.);
                }
                Event::PointerButton {
                    button: Button::Right,
                    pressed,
                    ..
                } if !ended => g.zooming = pressed,
                Event::PointerButton {
                    button: Button::Left,
                    pressed,
                    ..
                } if !ended => {
                    g.held = pressed;
                    g.fire |= pressed;
                }
                Event::Key { key, state, .. } => {
                    let down = state == KeyState::Pressed;
                    if matches!(key, Key::Ctrl | Key::Char('c')) {
                        g.duck_keys[usize::from(key != Key::Ctrl)] = state != KeyState::Released;
                    }
                    if down && matches!(key, Key::Char('p') | Key::Escape) {
                        setup = true;
                        resume = !ended;
                        menu.row = 0;
                        g.clear_input();
                        audio.focus(ended);
                        window.capture(false)?;
                        window.title("Vibe Strike   /   Match setup")?;
                        window.redraw();
                        continue;
                    }
                    if down && key == Key::Char('m') {
                        audio.toggle_music();
                        menu.options.mute ^= true;
                        writer.queue(menu.options);
                    }
                    if down && !ended {
                        let old = g.gun.slot;
                        match key {
                            Key::Char('1') => g.gun.select(0),
                            Key::Char('2') => g.gun.select(1),
                            Key::Char('r') => g.gun.start_reload(),
                            _ => {}
                        }
                        if old != g.gun.slot {
                            g.draw_in = 1.;
                            g.flash = 0.;
                        }
                    }
                    if down
                        && (key == Key::Tab
                            || (ended && matches!(key, Key::Enter | Key::Char('r'))))
                    {
                        if key == Key::Tab || (key == Key::Enter && g.won()) {
                            menu.options.map = (g.map + 1) % LEVELS.len();
                        }
                        g = Game::new(menu.options);
                        ended = false;
                        previous = [255; 2];
                        window.capture(true)?;
                        window.redraw();
                        window.title(g.level().title)?;
                    }
                    let key = match key {
                        Key::Up => Key::Char('w'),
                        Key::Down => Key::Char('s'),
                        other => other,
                    };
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
        window.frame(!setup && !ended, |canvas, dt| {
            if setup {
                menu.draw(canvas, font, &mut glyphs, resume);
                return;
            }
            let b = canvas.bounds();
            if !ended {
                g.tick(dt);
                let mut target = false;
                world.draw(canvas, SCALES[menu.options.scale], |c| {
                    depth.resize(c.bounds().w as usize, 0.);
                    target = g.render(c, &audio, &mut depth, &mut scene);
                });
                g.overlay(canvas, &hands, target);
                ended = g.finished();
            }
            let mut text = |c: &mut Canvas, x, y, size, line: &str| {
                yarixos_gfx::draw_text(
                    c,
                    &mut glyphs,
                    &yarixos_gfx::TextStyle::new(font, size, Color(0xffffd882)),
                    Point::new(x, y),
                    line,
                );
            };
            if ended {
                canvas.fill_rect_copy(b, Color(0xff17272c));
                let (x, y) = (b.w / 2 - 170, b.h / 2 - 50);
                text(
                    canvas,
                    x,
                    y,
                    36.,
                    if g.won() { "Victory" } else { "Round lost" },
                );
                text(canvas, x, y + 37, 19., MAPS[g.map]);
                text(
                    canvas,
                    x,
                    y + 76,
                    18.,
                    if g.won() {
                        "Enter   Next map     R   Replay"
                    } else {
                        "Enter or R   Retry"
                    },
                );
                text(canvas, x, y + 107, 17., "P or Esc   Match setup");
            }
            if g.mode == 1 {
                if previous != g.score {
                    previous = g.score;
                    score = alloc::format!(
                        "YOU   {}     /     {}   BOTS      •      FIRST TO 10",
                        g.score[0],
                        g.score[1]
                    );
                }
                rect(canvas, b.w / 2 - 150, 10, 300, 29, 0x19201e);
                text(canvas, b.w / 2 - 136, 30, 16., &score);
            } else if g.mode == 2 {
                text(canvas, b.w / 2 - 65, 30, 17., MODES[g.mode]);
            }
            if menu.options.stats && !ended {
                frames += 1;
                let ms = sample.elapsed().as_millis() as u32;
                if ms >= 500 {
                    perf = alloc::format!("{} FPS    {} ms", frames * 1000 / ms, ms / frames);
                    sample = Instant::now();
                    frames = 0;
                }
                rect(canvas, b.w - 163, 10, 151, 29, 0x19201e);
                text(canvas, b.w - 152, 30, 16., &perf);
            }
        })?;
        if ended && !was_ended {
            window.capture(false)?;
            window.title("Vibe Strike   /   P   Match setup     R   Replay")?;
        }
    }
}
