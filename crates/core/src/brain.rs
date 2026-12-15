use glam::Vec2;

use crate::{
    config::Behaviour,
    ledge::Ledge,
    pet::{Ground, Intent, Pet, PetEvent, Tuning},
    rig::Facing,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Walk,
    Run,
    Sit,
    Sleep,
    Fall,
    Held,
    Startled,
    Curious,
    Landing,
    Play,
    Groom,
    Lookout,
    Commit,
    BackOff,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Sit => "sit",
            Self::Sleep => "sleep",
            Self::Fall => "fall",
            Self::Held => "held",
            Self::Startled => "startled",
            Self::Curious => "curious",
            Self::Landing => "landing",
            Self::Play => "play",
            Self::Groom => "groom",
            Self::Lookout => "lookout",
            Self::Commit => "commit",
            Self::BackOff => "back_off",
        }
    }
}

pub struct Brain {
    pub react_to_pointer: bool,
    rng: fastrand::Rng,
    config: Behaviour,
    mode: Mode,
    remaining: f32,
    idle_elapsed: f32,
    dir: i8,
    previous_pointer: Option<Vec2>,
    pointer_near: bool,
    startle_wait: f32,
    ledge_jump: Option<(Vec2, Vec2)>,
}

impl Brain {
    pub fn new(seed: u64, config: Behaviour) -> Self {
        let mut brain = Self {
            react_to_pointer: true,
            rng: fastrand::Rng::with_seed(seed),
            config,
            mode: Mode::Idle,
            remaining: 0.0,
            idle_elapsed: 0.0,
            dir: 1,
            previous_pointer: None,
            pointer_near: false,
            startle_wait: 0.0,
            ledge_jump: None,
        };
        brain.idle();
        brain
    }

    pub fn wake(&mut self) {
        if self.mode == Mode::Sleep {
            self.idle_elapsed = 0.0;
            self.pointer_near = false;
            self.idle();
        }
    }

    pub fn decide(
        &mut self,
        dt: f32,
        pet: &mut Pet,
        ledges: &[Ledge],
        pointer: Option<Vec2>,
        events: &[PetEvent],
    ) -> (Intent, Mode) {
        if !dt.is_finite() || dt <= 0.0 {
            return (Intent::default(), self.mode);
        }
        let movement = pointer
            .zip(self.previous_pointer)
            .map_or(0.0, |(a, b)| a.distance(b));
        self.previous_pointer = pointer;
        self.remaining -= dt;
        self.startle_wait = (self.startle_wait - dt).max(0.0);
        let mut intent = Intent::default();

        if pet.ground == Ground::Held {
            self.mode = Mode::Held;
            self.idle_elapsed = 0.0;
            return (intent, self.mode);
        }
        let Some((support, feet)) = pet.support(ledges) else {
            if !matches!(self.mode, Mode::Startled | Mode::Play) || self.remaining <= 0.0 {
                self.mode = Mode::Fall;
            }
            self.idle_elapsed = 0.0;
            return (intent, self.mode);
        };

        if events.iter().any(|event| {
            matches!(
                event, PetEvent::Landed { impact } if *impact >= self.config.hard_landing_speed
            )
        }) {
            self.mode = Mode::Landing;
            self.remaining = self.config.landing_seconds;
        } else if matches!(self.mode, Mode::Fall | Mode::Held | Mode::Play)
            || (matches!(self.mode, Mode::Landing | Mode::Startled) && self.remaining <= 0.0)
        {
            self.idle();
        }
        if matches!(self.mode, Mode::Landing | Mode::Startled) {
            return (intent, self.mode);
        }

        let distance = pointer.map_or(f32::INFINITY, |pos| feet.distance(pos));
        let near = distance <= self.config.curious_radius;
        let approached = near && !self.pointer_near;
        self.pointer_near = near;
        let moved = movement > 0.5;
        if self.mode == Mode::Sleep {
            if self.remaining > 0.0 && (!near || !moved) {
                return (intent, self.mode);
            }
            self.idle_elapsed = 0.0;
            self.idle();
        }

        if self.react_to_pointer
            && self.startle_wait == 0.0
            && moved
            && distance <= self.config.startle_radius
            && movement / dt >= self.config.startle_speed
            && self.config.startle_height > 0.0
        {
            self.mode = Mode::Startled;
            self.remaining = self.config.startled_seconds;
            self.startle_wait = self.config.startle_cooldown;
            self.idle_elapsed = 0.0;
            let up = (2.0 * pet.tuning.gravity * self.config.startle_height).sqrt();
            if up.is_finite() && up > pet.tuning.gravity * dt {
                intent.jump = Some(Vec2::new(0.0, -up));
            }
            return (intent, self.mode);
        }

        if self.mode == Mode::Curious && (!self.react_to_pointer || !near || self.remaining <= 0.0)
        {
            self.idle();
        }
        if matches!(self.mode, Mode::Idle | Mode::Sit | Mode::Curious) {
            self.idle_elapsed += dt;
            if self.idle_elapsed >= self.config.sleep_after_idle {
                self.mode = Mode::Sleep;
                self.remaining = self.config.nap_seconds;
                return (intent, self.mode);
            }
        }
        if self.react_to_pointer
            && near
            && self.mode != Mode::Curious
            && (approached || moved)
            && self.config.curious_seconds > 0.0
        {
            self.mode = Mode::Curious;
            self.remaining = self.config.curious_seconds;
        }
        if let Some(pointer) = pointer.filter(|_| self.mode == Mode::Curious) {
            if pointer.x != feet.x {
                pet.facing = if pointer.x < feet.x {
                    Facing::Left
                } else {
                    Facing::Right
                };
            }
            return (intent, self.mode);
        }

        if matches!(self.mode, Mode::Lookout | Mode::Commit | Mode::BackOff) {
            if self.remaining > 0.0 {
                return (intent, self.mode);
            }
            match self.mode {
                Mode::Lookout => {
                    let edge = if self.dir > 0 { support.x1 } else { support.x0 };
                    if self.ledge_jump.is_none() && (feet.x - edge).abs() <= pet.tuning.edge_margin
                    {
                        self.ledge_jump = self
                            .leave_edge(dt, feet, ledges, &pet.tuning, pet.tuning.walk_speed)
                            .and_then(|velocity| {
                                Some((
                                    velocity,
                                    project_landing(dt, feet, velocity, ledges, &pet.tuning)?,
                                ))
                            });
                    }
                    self.mode = if self.ledge_jump.is_some() {
                        Mode::Commit
                    } else {
                        Mode::BackOff
                    };
                    self.remaining = 0.65;
                }
                Mode::Commit => {
                    let jump = self.ledge_jump.take().filter(|(velocity, target)| {
                        project_landing(dt, feet, *velocity, ledges, &pet.tuning)
                            .is_some_and(|landing| landing.distance_squared(*target) <= 100.0)
                    });
                    if let Some((velocity, _)) = jump {
                        intent.jump = Some(velocity);
                        self.mode = Mode::Play;
                        self.remaining = 1.0;
                    } else {
                        self.mode = Mode::BackOff;
                        self.remaining = 0.65;
                    }
                }
                _ => {
                    self.dir = -self.dir;
                    self.mode = Mode::Walk;
                    self.remaining = self.config.walk_seconds;
                }
            }
            return (intent, self.mode);
        }

        if self.remaining <= 0.0 {
            if self.mode == Mode::Idle {
                let weights = self.config.weights;
                if weights.hop > 0.0 && self.rng.u8(0..3) == 0 {
                    if let Some((velocity, landing)) =
                        self.climb(dt, feet, support, ledges, &pet.tuning)
                    {
                        self.dir = if velocity.x < 0.0 { -1 } else { 1 };
                        pet.facing = if self.dir < 0 {
                            Facing::Left
                        } else {
                            Facing::Right
                        };
                        self.ledge_jump = Some((velocity, landing));
                        self.mode = Mode::Lookout;
                        self.remaining = self.span([0.9, 1.8]);
                        return (intent, self.mode);
                    }
                }
                let up = (2.0 * pet.tuning.gravity * 18.0).sqrt();
                let play = if feet.x - support.x0 >= 6.0
                    && support.x1 - feet.x >= 6.0
                    && up.is_finite()
                    && up > pet.tuning.gravity * dt
                {
                    weights.play
                } else {
                    0.0
                };
                match self.pick(&[weights.walk, weights.run, weights.sit, play, weights.groom]) {
                    Some(0) => self.start_walk(Mode::Walk, self.config.walk_seconds),
                    Some(1) => self.start_walk(Mode::Run, self.config.run_seconds),
                    Some(2) => {
                        self.mode = Mode::Sit;
                        self.remaining = self.span(self.config.sit_seconds);
                    }
                    Some(3) => {
                        self.mode = Mode::Play;
                        self.remaining = 0.6;
                        self.idle_elapsed = 0.0;
                        intent.jump = Some(Vec2::new(0.0, -up));
                        return (intent, self.mode);
                    }
                    Some(_) => {
                        self.mode = Mode::Groom;
                        self.remaining = 1.1;
                    }
                    None => self.idle(),
                }
            } else {
                self.idle();
            }
        }

        if matches!(self.mode, Mode::Walk | Mode::Run) {
            intent.run = self.mode == Mode::Run;
            for event in events {
                match *event {
                    PetEvent::AtEdge { dir } if dir == self.dir => {
                        let edge = if dir > 0 { support.x1 } else { support.x0 };
                        if (feet.x - edge).abs() <= pet.tuning.edge_margin {
                            pet.facing = if dir < 0 { Facing::Left } else { Facing::Right };
                            self.mode = Mode::Lookout;
                            self.ledge_jump = None;
                            self.remaining = self.span([0.9, 1.8]);
                            return (Intent::default(), self.mode);
                        }
                        self.dir = -dir;
                        break;
                    }
                    PetEvent::HitWall => {
                        self.dir = -self.dir;
                        break;
                    }
                    _ => {}
                }
            }
            intent.walk = self.dir;
        }
        (intent, self.mode)
    }

    fn climb(
        &self,
        dt: f32,
        feet: Vec2,
        support: &Ledge,
        ledges: &[Ledge],
        tuning: &Tuning,
    ) -> Option<(Vec2, Vec2)> {
        ledges
            .iter()
            .filter_map(|ledge| {
                let rise = feet.y - ledge.y;
                let left = (ledge.x0 + 3.0).max(support.x0);
                let right = (ledge.x1 - 3.0).min(support.x1);
                if rise < 12.0 || left > right {
                    return None;
                }
                let target = Vec2::new(feet.x.clamp(left, right), ledge.y);
                let velocity = hop_velocity(target - feet, dt, tuning, &self.config)?;
                let landing = project_landing(dt, feet, velocity, ledges, tuning)?;
                (landing.y == ledge.y
                    && ledge.x0.max(support.x0) <= landing.x
                    && landing.x <= ledge.x1.min(support.x1))
                .then_some((velocity, landing))
            })
            .min_by(|(_, a), (_, b)| {
                feet.distance_squared(*a)
                    .total_cmp(&feet.distance_squared(*b))
            })
    }

    fn leave_edge(
        &mut self,
        dt: f32,
        feet: Vec2,
        ledges: &[Ledge],
        tuning: &Tuning,
        speed: f32,
    ) -> Option<Vec2> {
        let direction = f32::from(self.dir);
        let tuning_speed = speed * direction;
        let weights = self.config.weights;
        let drop = Vec2::new(tuning_speed, 0.0);
        let can_drop = weights.drop > 0.0
            && project_landing(dt, feet, drop, ledges, tuning)
                .is_some_and(|pos| pos.y - feet.y > tuning.snap_down);
        let mut hop = None;
        if weights.hop > 0.0 {
            let mut candidates: Vec<_> = ledges
                .iter()
                .filter_map(|ledge| {
                    let inset = ((ledge.x1 - ledge.x0) * 0.25).min(8.0);
                    let x = (feet.x + 12.0 * direction).clamp(ledge.x0 + inset, ledge.x1 - inset);
                    let delta = Vec2::new(x, ledge.y) - feet;
                    if delta.x * direction <= 2.0
                        || (ledge.y == feet.y && ledge.x0 <= feet.x && feet.x <= ledge.x1)
                    {
                        return None;
                    }
                    let jump = hop_velocity(delta, dt, tuning, &self.config)?;
                    Some((delta.length_squared(), ledge, jump))
                })
                .collect();
            candidates.sort_unstable_by(|(a, _, _), (b, _, _)| a.total_cmp(b));
            hop = candidates.into_iter().find_map(|(_, ledge, jump)| {
                let landing = project_landing(dt, feet, jump, ledges, tuning)?;
                (landing.y == ledge.y && ledge.x0 <= landing.x && landing.x <= ledge.x1)
                    .then_some(jump)
            });
        }
        match self.pick(&[
            weights.turn,
            if can_drop { weights.drop } else { 0.0 },
            if hop.is_some() { weights.hop } else { 0.0 },
        ]) {
            Some(1) => Some(drop),
            Some(2) => hop,
            _ => None,
        }
    }

    fn start_walk(&mut self, mode: Mode, duration: f32) {
        self.mode = mode;
        self.remaining = duration;
        self.dir = if self.rng.bool() { 1 } else { -1 };
        self.idle_elapsed = 0.0;
    }

    fn idle(&mut self) {
        self.mode = Mode::Idle;
        self.remaining = self.span(self.config.idle_seconds);
    }

    fn span(&mut self, [low, high]: [f32; 2]) -> f32 {
        low + self.rng.f32() * (high - low)
    }

    fn pick(&mut self, weights: &[f32]) -> Option<usize> {
        let total: f64 = weights.iter().copied().map(f64::from).sum();
        let mut roll = self.rng.f64() * total;
        for (index, weight) in weights.iter().copied().map(f64::from).enumerate() {
            if roll < weight {
                return Some(index);
            }
            roll -= weight;
        }
        None
    }
}

fn project_landing(
    dt: f32,
    start: Vec2,
    velocity: Vec2,
    ledges: &[Ledge],
    tuning: &Tuning,
) -> Option<Vec2> {
    let mut pet = Pet::new(start);
    pet.tuning = *tuning;
    pet.vel = velocity;
    let steps = (2.0 / dt).ceil().min(480.0) as u32;
    for _ in 0..steps {
        pet.step(dt, ledges, &[], Intent::default());
        if matches!(pet.ground, Ground::Ledge { .. }) {
            return Some(pet.pos);
        }
    }
    None
}

fn hop_velocity(delta: Vec2, dt: f32, tuning: &Tuning, config: &Behaviour) -> Option<Vec2> {
    if !delta.is_finite()
        || delta.x.abs() > config.hop_range
        || delta.y.abs() > config.hop_height
        || tuning.gravity <= 0.0
        || tuning.run_speed <= 0.0
    {
        return None;
    }
    let rise = (-delta.y).max(0.0);
    let apex = (rise + 8.0)
        .max(config.hop_height * 0.4)
        .min(config.hop_height);
    let gravity = tuning.gravity;
    let up = (2.0 * apex * gravity).sqrt();
    let down = (2.0 * (apex + delta.y) * gravity).sqrt();
    let time = ((up + down) / gravity).max(delta.x.abs() / tuning.run_speed);
    let up = gravity * time * 0.5 - delta.y / time;
    let down = gravity * time - up;
    if up * up > 2.0 * gravity * config.hop_height + 0.01 || down > tuning.max_fall_speed {
        return None;
    }

    // Semi-implicit Euler adds half a gravity step to the average vertical speed.
    let velocity = Vec2::new(delta.x / time, -up - gravity * dt * 0.5);
    velocity.is_finite().then_some(velocity)
}

#[cfg(test)]
#[path = "brain_tests.rs"]
mod tests;
