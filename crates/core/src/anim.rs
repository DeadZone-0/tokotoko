use std::{collections::BTreeMap, f32::consts::PI};

use glam::Vec2;
use serde::Deserialize;

use crate::{
    humanoid::HumanoidMotion,
    rig::{PartPose, Pose, PoseState, Rig},
};

pub struct Spring {
    pub value: f32,
    pub vel: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Default for Spring {
    fn default() -> Self {
        Self {
            value: 0.0,
            vel: 0.0,
            target: 0.0,
            stiffness: 180.0,
            damping: 24.0,
        }
    }
}

impl Spring {
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite()
            || dt <= 0.0
            || !self.stiffness.is_finite()
            || self.stiffness < 0.0
            || !self.damping.is_finite()
            || self.damping < 0.0
        {
            return;
        }

        let rate = self.stiffness.sqrt().max(self.damping);
        let max_step = (1.0_f32 / 120.0).min(0.5 / rate);
        let dt = dt.min(240.0 * max_step);
        let steps = (dt / max_step).ceil() as u32;
        let step = dt / steps.max(1) as f32;
        let stiffness = self.stiffness * step;
        let damping = self.damping * step;
        for _ in 0..steps {
            self.vel += (self.target - self.value) * stiffness - self.vel * damping;
            self.value += self.vel * step;
        }
    }
}

#[derive(Deserialize)]
pub struct Wave {
    pub freq: f32,
    pub amp: f32,
    pub phase: f32,
    #[serde(default)]
    pub positive_half: bool,
}

impl Wave {
    pub fn sample(&self, time: f64) -> f32 {
        let angle = std::f64::consts::TAU * f64::from(self.freq) * time + f64::from(self.phase);
        let sample = angle.sin() as f32;
        self.amp
            * if self.positive_half {
                sample.max(0.0)
            } else {
                sample
            }
    }
}

fn ease_in_out_sine(t: f32) -> f32 {
    (1.0 - (PI * t).cos()) * 0.5
}

fn ease_out_back(t: f32) -> f32 {
    let x = t - 1.0;
    1.0 + x * x * (2.70158 * x + 1.70158)
}

fn ease_out_quad(t: f32) -> f32 {
    t * (2.0 - t)
}

#[derive(Default)]
pub struct SquashStretch {
    spring: Spring,
}

impl SquashStretch {
    pub fn step(&mut self, dt: f32, impact_speed: f32, vertical_acceleration: f32) -> Vec2 {
        let impact = ease_out_quad((impact_speed / 800.0).clamp(0.0, 1.0));
        self.spring.value -= 0.35 * impact;
        self.spring.target = (vertical_acceleration / 6000.0).clamp(-0.15, 0.15);
        self.spring.step(dt);
        let y = 1.0 + self.spring.value.clamp(-0.45, 0.45);
        Vec2::new(y.recip(), y)
    }
}

#[derive(Deserialize)]
pub struct Drive {
    pub part: String,
    pub channel: Channel,
    #[serde(flatten)]
    pub kind: DriveKind,
    #[serde(default)]
    pub active_in: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Rot,
    OffsetX,
    OffsetY,
    ScaleX,
    ScaleY,
}

#[derive(Deserialize)]
#[serde(tag = "kind", content = "params", rename_all = "snake_case")]
pub enum DriveKind {
    Sine(Wave),
    Keyframes(Keyframes),
    Follow {
        #[serde(default)]
        source: FollowSource,
        gain: f32,
        stiffness: f32,
        damping: f32,
    },
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowSource {
    #[default]
    VelocityX,
    ForwardSpeed,
    VelocityY,
}

#[derive(Deserialize)]
pub struct Keyframes {
    freq: f32,
    #[serde(default)]
    phase: f32,
    values: Vec<f32>,
}

impl Keyframes {
    pub(crate) fn is_valid(&self) -> bool {
        self.freq.is_finite()
            && self.freq > 0.0
            && self.phase.is_finite()
            && self.values.len() >= 2
            && self.values.iter().all(|value| value.is_finite())
    }

    fn sample(&self, time: f64) -> f32 {
        let cycle = time * f64::from(self.freq) + f64::from(self.phase) / std::f64::consts::TAU;
        let length = self.values.len();
        let position = cycle.rem_euclid(1.0) * length as f64;
        let index = (position as usize).min(length - 1);
        let start = self.values[index];
        let end = self.values[(index + 1) % length];
        start + (end - start) * (position - index as f64) as f32
    }
}

#[derive(Default)]
pub struct Kinematics {
    pub velocity: Vec2,
    pub vertical_acceleration: f32,
    pub landing_speed: f32,
    pub pointer_from_feet: Option<Vec2>,
    pub facing_left: bool,
    pub experimental_humanoid: bool,
}

pub struct Animator {
    pub blend_duration: f32,
    pose: PoseState,
    base: Pose,
    previous: Pose,
    mode: Option<String>,
    elapsed: f32,
    time: f64,
    follows: BTreeMap<String, Spring>,
    drive_weights: BTreeMap<String, f32>,
    squash: SquashStretch,
    humanoid: HumanoidMotion,
}

impl Default for Animator {
    fn default() -> Self {
        Self {
            blend_duration: 0.15,
            pose: PoseState::default(),
            base: Pose::new(),
            previous: Pose::new(),
            mode: None,
            elapsed: 0.0,
            time: 0.0,
            follows: BTreeMap::new(),
            drive_weights: BTreeMap::new(),
            squash: SquashStretch::default(),
            humanoid: HumanoidMotion::default(),
        }
    }
}

impl Animator {
    pub fn pose(&self) -> &PoseState {
        &self.pose
    }

    pub fn update(
        &mut self,
        dt: f32,
        rig: &Rig,
        mode: &str,
        kinematics: &Kinematics,
    ) -> &PoseState {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let neutral = Pose::new();
        let target = rig
            .modes
            .get(mode)
            .and_then(|name| rig.poses.get(name))
            .unwrap_or(&neutral);

        let first_update = self.mode.is_none();
        if self.mode.as_deref() != Some(mode) {
            self.elapsed = if first_update {
                target.values().filter_map(|part| part.entry.as_ref()).fold(
                    self.blend_duration,
                    |elapsed, sequence| {
                        elapsed.max(
                            self.blend_duration.max(0.0) * 0.5
                                + (sequence.variants.len() as f32 + 1.0) / sequence.fps,
                        )
                    },
                )
            } else {
                0.0
            };
            self.previous = std::mem::take(&mut self.base);
            self.mode = Some(mode.to_owned());
        }
        self.elapsed += dt;
        let t = if self.blend_duration > 0.0 {
            self.elapsed / self.blend_duration
        } else {
            1.0
        };
        let ease = if mode == "landing" {
            ease_out_back
        } else {
            ease_in_out_sine
        };
        self.base = blend(&self.previous, target, t, ease);
        self.pose.parts.clone_from(&self.base);
        if t >= 0.5 {
            let seconds = self.elapsed - self.blend_duration.max(0.0) * 0.5;
            for (name, entry) in target {
                let Some(sequence) = &entry.entry else {
                    continue;
                };
                let previous = self
                    .previous
                    .get(name)
                    .and_then(|part| part.variant.as_ref());
                if previous.is_some() && previous == entry.variant.as_ref() {
                    continue;
                }
                if let Some(frame) = sequence.variants.get((seconds * sequence.fps) as usize) {
                    self.pose.parts.entry(name.clone()).or_default().variant = Some(frame.clone());
                }
            }
        }

        self.time += f64::from(dt);
        self.follows.retain(|name, _| rig.drives.contains_key(name));
        self.drive_weights
            .retain(|name, _| rig.drives.contains_key(name));
        let fade_step = if self.blend_duration > 0.0 {
            dt / self.blend_duration
        } else {
            1.0
        };
        for (name, drive) in &rig.drives {
            let active =
                drive.active_in.is_empty() || drive.active_in.iter().any(|entry| entry == mode);
            let weight = self
                .drive_weights
                .entry(name.clone())
                .or_insert(if first_update && active { 1.0 } else { 0.0 });
            if active {
                *weight = (*weight + fade_step).min(1.0);
            } else {
                *weight = (*weight - fade_step).max(0.0);
            }
            let value = match &drive.kind {
                DriveKind::Sine(wave) => wave.sample(self.time),
                DriveKind::Keyframes(frames) => frames.sample(self.time),
                DriveKind::Follow {
                    source,
                    gain,
                    stiffness,
                    damping,
                } => {
                    let spring = self.follows.entry(name.clone()).or_default();
                    spring.stiffness = *stiffness;
                    spring.damping = *damping;
                    let speed = match source {
                        FollowSource::VelocityX => kinematics.velocity.x,
                        FollowSource::ForwardSpeed if kinematics.facing_left => {
                            -kinematics.velocity.x
                        }
                        FollowSource::ForwardSpeed => kinematics.velocity.x,
                        FollowSource::VelocityY => kinematics.velocity.y,
                    };
                    spring.target = if active && speed.is_finite() {
                        speed * gain
                    } else {
                        0.0
                    };
                    spring.step(dt);
                    spring.value
                }
            };
            if *weight > 0.0 {
                let part = self.pose.parts.entry(drive.part.clone()).or_default();
                let channel = match drive.channel {
                    Channel::Rot => &mut part.rot,
                    Channel::OffsetX => &mut part.offset[0],
                    Channel::OffsetY => &mut part.offset[1],
                    Channel::ScaleX => &mut part.scale_x,
                    Channel::ScaleY => &mut part.scale_y,
                };
                *channel += value * *weight;
            }
        }

        if kinematics.experimental_humanoid {
            self.humanoid
                .apply(dt, rig, mode, kinematics, &mut self.pose.parts);
        }

        self.pose.squash = self.squash.step(
            dt,
            kinematics.landing_speed,
            kinematics.vertical_acceleration,
        );
        &self.pose
    }
}

fn blend(from: &Pose, to: &Pose, t: f32, ease: fn(f32) -> f32) -> Pose {
    if t <= 0.0 {
        return from.clone();
    }
    if t >= 1.0 {
        return to.clone();
    }

    let neutral = PartPose::default();
    let weight = ease(t);
    let lerp = |a: f32, b: f32| a + (b - a) * weight;
    from.keys()
        .chain(to.keys().filter(|part| !from.contains_key(*part)))
        .map(|part| {
            let a = from.get(part).unwrap_or(&neutral);
            let b = to.get(part).unwrap_or(&neutral);
            let variant = if t < 0.5 { &a.variant } else { &b.variant };
            (
                part.clone(),
                PartPose {
                    rot: lerp(a.rot, b.rot),
                    offset: [
                        lerp(a.offset[0], b.offset[0]),
                        lerp(a.offset[1], b.offset[1]),
                    ],
                    scale: lerp(a.scale, b.scale),
                    scale_x: lerp(a.scale_x, b.scale_x),
                    scale_y: lerp(a.scale_y, b.scale_y),
                    variant: variant.clone(),
                    visible: if t < 0.5 { a.visible } else { b.visible },
                    entry: None,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::Facing;

    const RIG: &str = r#"
        name = "test"
        canvas = [32, 24]
        origin = [16, 22]
        scale = 1
        filter = "nearest"
        hitbox = [0, 0, 32, 24]

        [[parts]]
        name = "body"
        image = "body.png"
        pivot = [0, 0]
        attach = [16, 22]
        z = 0

        [poses.idle.body]
        rot = 10

        [poses.walk.body]
        rot = 30

        [drives.sway]
        part = "body"
        channel = "offset_y"
        kind = "sine"
        params = { freq = 1, amp = 2, phase = 0 }
        active_in = ["run"]

        [drives.lag]
        part = "body"
        channel = "scale_x"
        kind = "follow"
        params = { gain = 0.01, stiffness = 180, damping = 24 }
        active_in = ["run"]
    "#;

    #[test]
    fn spring_settles() {
        for (dt, steps, stiffness, damping) in [
            (0.01, 90, 180.0, 24.0),
            (0.1, 9, 180.0, 24.0),
            (10.0, 1, 180.0, 24.0),
            (10.0, 1, 90_000.0, 600.0),
        ] {
            let mut spring = Spring {
                target: 1.0,
                stiffness,
                damping,
                ..Spring::default()
            };
            for _ in 0..steps {
                spring.step(dt);
                assert!(spring.value.abs() < 2.0);
            }
            assert!((spring.value - 1.0).abs() < 0.001);
            assert!(spring.vel.abs() < 0.01);
        }
    }

    #[test]
    fn squash_preserves_area() {
        let mut squash = SquashStretch::default();
        for (impact, acceleration, compressed) in
            [(500.0, 0.0, true), (0.0, 0.0, true), (0.0, 1000.0, false)]
        {
            let scale = squash.step(0.1, impact, acceleration);
            assert!((scale.x * scale.y - 1.0).abs() <= f32::EPSILON);
            assert_eq!(scale.y < 1.0, compressed);
        }
        assert!(squash.step(1.0, 0.0, 0.0).abs_diff_eq(Vec2::ONE, 0.001));
    }

    #[test]
    fn animator_blend_and_drives() {
        let rig = Rig::from_toml(RIG).expect("valid rig");
        let mut anim = Animator::default();
        let mut motion = Kinematics::default();
        for (mode, dt, expected) in [
            ("idle", 0.0, 10.0),
            ("walk", 0.0, 10.0),
            ("walk", 0.075, 20.0),
            ("walk", 0.075, 30.0),
        ] {
            let pose = anim.update(dt, &rig, mode, &motion);
            assert_eq!(pose.parts["body"].rot, expected);
            assert_eq!(pose.parts["body"].scale_x, 1.0);
        }

        motion.velocity.x = 100.0;
        let pose = anim.update(0.15, &rig, "run", &motion);
        let body = &pose.parts["body"];
        assert!(body.scale_x > 1.0 && body.scale_x < 2.0);
        assert!(body.offset[1] > 1.0);
        let draw = &rig.resolve(pose, Facing::Right)[0];
        assert_eq!(draw.transform.matrix2.x_axis.x, body.scale_x);
        let bad = RIG.replace("part = \"body\"", "part = \"missing\"");
        assert!(Rig::from_toml(&bad).is_err());
    }

    #[test]
    fn lift_leaves_half_the_cycle_flat() {
        let wave = Wave {
            freq: 1.0,
            amp: -4.0,
            phase: 0.0,
            positive_half: true,
        };
        for (time, expected) in [(0.0, 0.0), (0.25, -4.0), (0.75, 0.0)] {
            assert_eq!(wave.sample(time), expected);
        }
    }

    #[test]
    fn active_drive_fades_after_mode_change() {
        let rig = Rig::from_toml(RIG).expect("valid rig");
        let motion = Kinematics::default();
        let mut animator = Animator::default();
        for (mode, dt, weight, time) in [
            ("run", 0.25, 1.0, 0.25_f32),
            ("idle", 0.0, 1.0, 0.25),
            ("idle", 0.075, 0.5, 0.325),
            ("idle", 0.075, 0.0, 0.4),
        ] {
            let pose = animator.update(dt, &rig, mode, &motion);
            let actual = pose.parts["body"].offset[1];
            let expected = weight * 2.0 * (2.0 * PI * time).sin();
            assert!((actual - expected).abs() < 0.0001);
        }
    }

    #[test]
    fn keyframes_interpolate_across_loop_boundary() {
        let frames = Keyframes {
            freq: 1.0,
            phase: 0.0,
            values: vec![0.0, 10.0, 0.0, -10.0],
        };
        for (time, expected) in [(0.125, 5.0), (0.875, -5.0), (1.0, 0.0)] {
            assert_eq!(frames.sample(time), expected);
        }
    }

    #[test]
    fn pose_entry_replaces_the_standing_parts() {
        let input = RIG.replace("[poses.idle.body]", r#"
            [[parts]]
            name = "child"
            parent = "body"
            image = "child.png"
            pivot = [0, 0]
            attach = [0, 0]
            z = 1

            [[parts]]
            name = "seat"
            visible = false
            image = { crouch = "crouch.png", lower = "lower.png", seated = "seated.png" }
            pivot = [0, 0]
            attach = [0, 0]
            z = 2

            [poses.sit]
            body = { visible = false }
            seat = { visible = true, variant = "seated", entry = { fps = 10, variants = ["crouch", "lower"] } }

            [poses.idle.body]
        "#);
        let rig = Rig::from_toml(&input).expect("valid rig");
        let motion = Kinematics::default();
        let mut animator = Animator::default();
        for (mode, dt, count, image) in [
            ("idle", 0.0, 2, "body.png"),
            ("sit", 0.04, 2, "body.png"),
            ("sit", 0.06, 1, "crouch.png"),
            ("sit", 0.10, 1, "lower.png"),
            ("sit", 0.10, 1, "seated.png"),
        ] {
            let draws = rig.resolve(animator.update(dt, &rig, mode, &motion), Facing::Right);
            assert_eq!(draws.len(), count);
            assert_eq!(draws[0].image, image);
        }
        let mut animator = Animator::default();
        let static_pose = animator.update(0.0, &rig, "sit", &motion);
        assert_eq!(
            rig.resolve(static_pose, Facing::Right)[0].image,
            "seated.png"
        );
    }
}
