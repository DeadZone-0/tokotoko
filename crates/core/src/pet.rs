use std::collections::VecDeque;

use glam::Vec2;
use serde::Deserialize;

use crate::{geom::Output, ledge::Ledge, rig::Facing};

const THROW_WINDOW: f64 = 0.1;

#[derive(Clone, Copy, Deserialize)]
#[serde(default)]
pub struct Tuning {
    pub gravity: f32,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub max_fall_speed: f32,
    pub edge_margin: f32,
    pub snap_down: f32,
    pub snap_up: f32,
    pub wall_bounce: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            gravity: 1400.0,
            walk_speed: 100.0,
            run_speed: 220.0,
            max_fall_speed: 1100.0,
            edge_margin: 2.0,
            snap_down: 1.0,
            snap_up: 2.0,
            wall_bounce: 0.4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ground {
    Ledge { surface: Option<u64>, rel_x: f32 },
    Air,
    Held,
}

#[derive(Default)]
pub struct Intent {
    pub walk: i8,
    pub run: bool,
    pub jump: Option<Vec2>,
}

#[derive(Debug, PartialEq)]
pub enum PetEvent {
    Landed { impact: f32 },
    AtEdge { dir: i8 },
    HitWall,
}

pub struct Pet {
    pub pos: Vec2,
    pub vel: Vec2,
    pub facing: Facing,
    pub ground: Ground,
    pub tuning: Tuning,
    samples: VecDeque<(f64, Vec2)>,
}

impl Pet {
    pub fn new(pos: Vec2) -> Self {
        Self {
            pos,
            vel: Vec2::ZERO,
            facing: Facing::Right,
            ground: Ground::Air,
            tuning: Tuning::default(),
            samples: VecDeque::new(),
        }
    }

    pub fn set_held(&mut self, pos: Vec2) {
        if self.ground != Ground::Held {
            self.samples.clear();
        }
        self.ground = Ground::Held;
        self.pos = pos;
        self.vel = Vec2::ZERO;
    }

    pub fn sample_held(&mut self, pos: Vec2, time: f64) {
        self.set_held(pos);
        if !time.is_finite() || self.samples.back().is_some_and(|&(last, _)| time < last) {
            return;
        }
        if let Some(last) = self.samples.back_mut().filter(|last| last.0 == time) {
            last.1 = pos;
        } else {
            self.samples.push_back((time, pos));
        }
        while self
            .samples
            .get(1)
            .is_some_and(|sample| sample.0 <= time - THROW_WINDOW)
        {
            self.samples.pop_front();
        }
    }

    pub fn held_velocity(&self, time: f64) -> Vec2 {
        let Some(&(first, _)) = self.samples.front() else {
            return Vec2::ZERO;
        };
        let start = first.max(time - THROW_WINDOW);
        if self.ground != Ground::Held || !time.is_finite() || time <= start {
            return Vec2::ZERO;
        }
        let mut before = self.samples[0];
        for after in self
            .samples
            .iter()
            .copied()
            .skip(1)
            .chain([(time, self.pos)])
        {
            if after.0 > start {
                let fraction = ((start - before.0) / (after.0 - before.0)) as f32;
                return (self.pos - before.1.lerp(after.1, fraction)) / (time - start) as f32;
            }
            before = after;
        }
        Vec2::ZERO
    }

    pub fn release(&mut self, time: f64) {
        if self.ground != Ground::Held {
            return;
        }
        let time = self
            .samples
            .back()
            .map_or(time, |sample| time.max(sample.0));
        self.vel = self.held_velocity(time);
        self.samples.clear();
        self.ground = Ground::Air;
    }

    pub fn step(
        &mut self,
        dt: f32,
        ledges: &[Ledge],
        outputs: &[Output],
        intent: Intent,
    ) -> Vec<PetEvent> {
        let mut events = Vec::new();
        if self.ground == Ground::Held || !dt.is_finite() || dt <= 0.0 {
            return events;
        }

        if matches!(self.ground, Ground::Ledge { .. }) {
            if let Some((ledge, pos)) = self.support(ledges) {
                let surface = ledge.surface;
                self.pos = pos;
                if let Some(jump) = intent.jump {
                    self.vel = jump;
                } else {
                    let dir = intent.walk.clamp(-1, 1);
                    let speed = if intent.run {
                        self.tuning.run_speed
                    } else {
                        self.tuning.walk_speed
                    };
                    self.vel = Vec2::new(f32::from(dir) * speed, 0.0);
                    self.turn();
                    let wanted = self.pos.x + self.vel.x * dt;
                    let [left, right] = wall_bounds(self.pos, outputs);
                    let wall_x = wanted.clamp(left, right);
                    let x = wall_x.clamp(ledge.x0, ledge.x1);
                    self.pos.x = x;
                    self.ground = Ground::Ledge {
                        surface,
                        rel_x: x - ledge.origin_x,
                    };
                    if x != wall_x {
                        self.vel.x = 0.0;
                        events.push(PetEvent::AtEdge { dir });
                    } else if wanted != wall_x {
                        self.vel.x *= -self.tuning.wall_bounce;
                        events.push(PetEvent::HitWall);
                    }
                    return events;
                }
            }
            self.ground = Ground::Air;
        }

        self.turn();
        let start = self.pos;
        self.vel.y = (self.vel.y + self.tuning.gravity * dt).min(self.tuning.max_fall_speed);
        let wanted = start + self.vel * dt;
        let [left, right] = wall_bounds(start, outputs);
        let next_x = wanted.x.clamp(left, right);
        let hit = wanted.x != next_x;
        self.pos = Vec2::new(next_x, wanted.y);

        if wanted.y >= start.y {
            let landing = ledges
                .iter()
                .filter_map(|ledge| {
                    if ledge.y < start.y || ledge.y > wanted.y {
                        return None;
                    }
                    let dy = wanted.y - start.y;
                    let fraction = if dy > 0.0 {
                        (ledge.y - start.y) / dy
                    } else {
                        0.0
                    };
                    let x = start.x + (wanted.x - start.x) * fraction;
                    let bounded = x.clamp(left, right);
                    if fraction == 0.0
                        && ((bounded == ledge.x0 && next_x < bounded)
                            || (bounded == ledge.x1 && next_x > bounded))
                    {
                        return None;
                    }
                    (ledge.x0 <= bounded && bounded <= ledge.x1).then_some((
                        ledge,
                        bounded,
                        x != bounded,
                    ))
                })
                .min_by(|a, b| a.0.y.total_cmp(&b.0.y))
                .or_else(|| {
                    ledges
                        .iter()
                        .filter(|ledge| ledge.x0 <= next_x && next_x <= ledge.x1)
                        .filter(|ledge| {
                            let dy = ledge.y - wanted.y;
                            -self.tuning.snap_up <= dy && dy <= self.tuning.snap_down
                        })
                        .min_by(|a, b| a.y.total_cmp(&b.y))
                        .map(|ledge| (ledge, next_x, hit))
                });
            if let Some((ledge, x, hit)) = landing {
                self.pos = Vec2::new(x, ledge.y);
                self.ground = Ground::Ledge {
                    surface: ledge.surface,
                    rel_x: x - ledge.origin_x,
                };
                events.push(PetEvent::Landed { impact: self.vel.y });
                self.vel.y = 0.0;
                if hit {
                    self.vel.x *= -self.tuning.wall_bounce;
                    events.push(PetEvent::HitWall);
                }
                return events;
            }
        }

        if hit {
            self.vel.x *= -self.tuning.wall_bounce;
            events.push(PetEvent::HitWall);
        }
        events
    }

    pub(crate) fn support<'a>(&self, ledges: &'a [Ledge]) -> Option<(&'a Ledge, Vec2)> {
        let Ground::Ledge { surface, rel_x } = self.ground else {
            return None;
        };
        ledges
            .iter()
            .filter(|ledge| ledge.surface == surface)
            .filter_map(|ledge| {
                let x = if surface.is_some() {
                    ledge.origin_x + rel_x
                } else {
                    self.pos.x
                };
                let bounded = x.clamp(ledge.x0, ledge.x1);
                let distance = (x - bounded).abs();
                (distance <= self.tuning.edge_margin).then_some((ledge, bounded, distance))
            })
            .min_by(|(a, _, da), (b, _, db)| {
                da.total_cmp(db).then_with(|| {
                    (a.y - self.pos.y)
                        .abs()
                        .total_cmp(&(b.y - self.pos.y).abs())
                })
            })
            .map(|(ledge, x, _)| (ledge, Vec2::new(x, ledge.y)))
    }

    fn turn(&mut self) {
        if self.vel.x < 0.0 {
            self.facing = Facing::Left;
        } else if self.vel.x > 0.0 {
            self.facing = Facing::Right;
        }
    }
}

fn wall_bounds(start: Vec2, outputs: &[Output]) -> [f32; 2] {
    let nearest = outputs.iter().min_by(|a, b| {
        let distance = |output: &Output| {
            let rect = output.rect;
            let closest = start.clamp(
                Vec2::new(rect.x, rect.y),
                Vec2::new(rect.right(), rect.bottom()),
            );
            start.distance_squared(closest)
        };
        distance(a).total_cmp(&distance(b))
    });
    nearest.map_or([f32::NEG_INFINITY, f32::INFINITY], |output| {
        [output.rect.x, output.rect.right()]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geom::{Rect, Surface},
        ledge::ledges,
    };

    const OUTPUT: Output = Output {
        id: 1,
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: 300.0,
            h: 300.0,
        },
        work: Rect {
            x: 0.0,
            y: 0.0,
            w: 300.0,
            h: 300.0,
        },
    };

    fn world(x: f32, y: f32) -> Vec<Ledge> {
        ledges(
            &[Surface {
                id: 7,
                rect: Rect::new(x, y, 100.0, 100.0),
                z: 0,
            }],
            &[OUTPUT],
            1.0,
        )
    }

    #[test]
    fn sweep_hits_highest_crossed_ledge() {
        let mut ledges = world(50.0, 100.0);
        ledges.insert(
            0,
            Ledge {
                surface: Some(8),
                origin_x: 50.0,
                x0: 50.0,
                x1: 150.0,
                y: 150.0,
            },
        );
        for (x, y, vx, vy, dt, landing_x) in [
            (65.0, 80.0, 0.0, 80.0, 0.1, 65.0),
            (65.0, 10.0, 0.0, 900.0, 0.2, 65.0),
            (70.0, 10.0, 825.0, 900.0, 0.2, 137.5),
        ] {
            let mut pet = Pet::new(Vec2::new(x, y));
            pet.vel = Vec2::new(vx, vy);
            let events = pet.step(dt, &ledges, &[OUTPUT], Intent::default());
            assert!(matches!(events.as_slice(), [PetEvent::Landed { impact }] if *impact > vy));
            assert_eq!(pet.pos, Vec2::new(landing_x, 100.0));
            assert_eq!(
                pet.ground,
                Ground::Ledge {
                    surface: Some(7),
                    rel_x: landing_x - 50.0
                }
            );
        }
    }

    #[test]
    fn follows_surface_and_falls_after_losing_support() {
        let mut pet = Pet::new(Vec2::new(70.0, 100.0));
        pet.ground = Ground::Ledge {
            surface: Some(7),
            rel_x: 20.0,
        };
        let mut moved = world(90.0, 160.0);
        moved[0].x0 += 15.0;
        pet.step(0.1, &moved, &[OUTPUT], Intent::default());
        assert_eq!(pet.pos, Vec2::new(110.0, 160.0));
        pet.vel.x = 40.0;
        pet.step(0.1, &[], &[OUTPUT], Intent::default());
        assert_eq!(pet.ground, Ground::Air);
        assert_eq!(pet.pos, Vec2::new(114.0, 174.0));
        assert_eq!(pet.vel.x, 40.0);
    }

    #[test]
    fn stops_at_edge_and_bounces_at_wall() {
        let mut pet = Pet::new(Vec2::new(148.0, 100.0));
        pet.ground = Ground::Ledge {
            surface: Some(7),
            rel_x: 98.0,
        };
        let events = pet.step(
            0.1,
            &world(50.0, 100.0),
            &[OUTPUT],
            Intent {
                walk: 1,
                ..Intent::default()
            },
        );
        assert_eq!(events, [PetEvent::AtEdge { dir: 1 }]);
        assert_eq!(pet.pos.x, 150.0);

        for (x, speed, bound) in [(5.0, -100.0, 0.0), (295.0, 100.0, 300.0)] {
            let mut pet = Pet::new(Vec2::new(x, 100.0));
            pet.vel.x = speed;
            assert_eq!(
                pet.step(0.1, &[], &[OUTPUT], Intent::default()),
                [PetEvent::HitWall]
            );
            assert_eq!(pet.pos.x, bound);
            assert_eq!(pet.vel.x, -speed * pet.tuning.wall_bounce);
        }
    }

    #[test]
    fn airborne_pet_leaves_ledge_corner() {
        let ledges = world(50.0, 100.0);
        for (x, vx) in [(50.0, -100.0), (150.0, 100.0)] {
            let mut pet = Pet::new(Vec2::new(x, 100.0));
            pet.vel.x = vx;
            assert!(pet
                .step(0.01, &ledges, &[OUTPUT], Intent::default())
                .is_empty());
            assert_eq!(pet.ground, Ground::Air);
            assert!(pet.pos.y > 100.0);
        }
    }

    #[test]
    fn throw_uses_recent_pointer_motion() {
        for (released, expected) in [(0.2, 200.0), (0.25, 100.0), (0.4, 0.0)] {
            let mut pet = Pet::new(Vec2::ZERO);
            for (time, x) in [(0.0, -100.0), (0.1, 10.0), (0.2, 30.0)] {
                pet.sample_held(Vec2::new(x, 20.0), time);
            }
            assert!((pet.held_velocity(released).x - expected).abs() < 0.001);
            pet.release(released);
            assert!((pet.vel.x - expected).abs() < 0.001);
            assert_eq!(pet.vel.y, 0.0);
            assert_eq!(pet.ground, Ground::Air);
        }
    }
}
