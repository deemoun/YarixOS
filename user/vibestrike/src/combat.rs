//! Depot patrols and dodgeable energy bolts. All routes follow open tile centers.
use super::{Game, pass};
const ROUTES: [&[(f32, f32)]; 5] = [
    &[(5.5, 3.5), (8.5, 3.5), (8.5, 5.5), (6.5, 5.5), (6.5, 3.5)],
    &[(12.5, 3.5), (14.5, 3.5), (14.5, 6.5), (12.5, 6.5)],
    &[(13.5, 7.5), (13.5, 3.5), (11.5, 3.5), (11.5, 7.5)],
    &[(7.5, 9.5), (7.5, 3.5), (6.5, 3.5), (6.5, 9.5)],
    &[
        (2.5, 8.5),
        (4.5, 8.5),
        (4.5, 5.5),
        (2.5, 5.5),
        (2.5, 3.5),
        (1.5, 3.5),
        (1.5, 5.5),
        (4.5, 5.5),
        (4.5, 8.5),
    ],
];
#[derive(Clone, Copy)]
pub struct Bolt {
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    life: f32,
}
pub struct Drone {
    pub x: f32,
    pub y: f32,
    next: usize,
    cooldown: f32,
    pub bolt: Option<Bolt>,
}
impl Drone {
    pub fn new(i: usize) -> Self {
        let (x, y) = ROUTES[i][0];
        Self {
            x,
            y,
            next: 1,
            cooldown: 2. + i as f32 * 0.4,
            bolt: None,
        }
    }
    fn patrol(&mut self, i: usize, dt: f32) {
        let route = ROUTES[i];
        let (tx, ty) = route[self.next];
        let step = dt * (0.95 + i as f32 * 0.09);
        self.x += (tx - self.x).clamp(-step, step);
        self.y += (ty - self.y).clamp(-step, step);
        if self.x == tx && self.y == ty {
            self.next = (self.next + 1) % route.len()
        }
    }
}
impl Game {
    pub fn advance_drones(&mut self, dt: f32) {
        for i in 0..self.drones.len() {
            if self.alive[i] {
                self.drones[i].patrol(i, dt);
                let d = &self.drones[i];
                let (ax, ay) = (d.x - self.x, d.y - self.y);
                let range = ax.abs().max(ay.abs());
                if range > 0.2
                    && range < 12.
                    && d.cooldown <= 0.
                    && d.bolt.is_none()
                    && self.ray(ax, ay).0 >= 1.
                {
                    let d = &mut self.drones[i];
                    d.bolt = Some(Bolt {
                        x: d.x,
                        y: d.y,
                        vx: -ax * 3. / range,
                        vy: -ay * 3. / range,
                        life: 5.,
                    });
                    d.cooldown = 4. + i as f32 * 0.25;
                }
                self.drones[i].cooldown -= dt;
            }
            if let Some(mut b) = self.drones[i].bolt {
                b.x += b.vx * dt;
                b.y += b.vy * dt;
                b.life -= dt;
                self.drones[i].bolt = if !pass(b.x, b.y) || b.life <= 0. {
                    None
                } else if (b.x - self.x).abs() < 0.25 && (b.y - self.y).abs() < 0.25 {
                    self.health = (self.health - 5).max(0);
                    self.pain = 0.25;
                    None
                } else {
                    Some(b)
                };
            }
        }
    }
}

pub struct Loadout {
    pub slot: usize,
    pub ammo: [u8; 2],
    pub reserve: [u8; 2],
    pub reload: f32,
    pub delay: f32,
}
impl Loadout {
    pub const CAP: [u8; 2] = [8, 20];
    pub fn new() -> Self {
        Self {
            slot: 0,
            ammo: Self::CAP,
            reserve: [32, 80],
            reload: 0.,
            delay: 0.,
        }
    }
    pub fn select(&mut self, slot: usize) {
        if slot != self.slot {
            self.reload = 0.;
            self.slot = slot;
        }
    }
    pub fn start_reload(&mut self) {
        if self.reload == 0.
            && self.ammo[self.slot] < Self::CAP[self.slot]
            && self.reserve[self.slot] > 0
        {
            self.reload = if self.slot == 0 { 0.85 } else { 1.3 };
        }
    }
    pub fn tick(&mut self, dt: f32) {
        self.delay = (self.delay - dt).max(0.);
        if self.reload > 0. {
            self.reload = (self.reload - dt).max(0.);
            if self.reload == 0. {
                let n = (Self::CAP[self.slot] - self.ammo[self.slot]).min(self.reserve[self.slot]);
                self.ammo[self.slot] += n;
                self.reserve[self.slot] -= n;
            }
        }
    }
    pub fn shoot(&mut self) -> bool {
        if self.reload > 0. || self.delay > 0. || self.ammo[self.slot] == 0 {
            return false;
        }
        self.ammo[self.slot] -= 1;
        self.delay = if self.slot == 0 { 0.22 } else { 0.12 };
        true
    }
}
