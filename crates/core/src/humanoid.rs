use glam::Vec2;
use serde::Deserialize;

use crate::{
    anim::{Kinematics, Spring},
    rig::{Pose, Rig},
};

#[derive(Deserialize)]
pub struct Humanoid {
    pub head: String,
    pub torso: String,
    pub eye_y: f32,
}

#[derive(Default)]
pub(crate) struct HumanoidMotion {
    glance: Spring,
    carry: Spring,
}

impl HumanoidMotion {
    pub(crate) fn apply(
        &mut self,
        dt: f32,
        rig: &Rig,
        mode: &str,
        motion: &Kinematics,
        pose: &mut Pose,
    ) {
        let Some(humanoid) = &rig.humanoid else {
            return;
        };
        let side = if motion.facing_left { -1.0 } else { 1.0 };
        self.glance.target = if matches!(mode, "idle" | "walk" | "curious") {
            motion
                .pointer_from_feet
                .filter(|pos| pos.is_finite())
                .map_or(0.0, |pos| {
                    let eye = Vec2::new(0.0, (humanoid.eye_y - rig.origin[1]) * rig.scale);
                    let delta = pos - eye;
                    let proximity = (1.0 - delta.length() / 110.0).max(0.0);
                    (delta.y * 0.18 + delta.x * side * 0.06).clamp(-9.0, 9.0) * proximity
                })
        } else {
            0.0
        };
        self.carry.target = if mode == "held" && motion.velocity.x.is_finite() {
            (-motion.velocity.x * side * 0.026).clamp(-11.0, 11.0)
        } else {
            0.0
        };
        self.glance.step(dt);
        self.carry.step(dt);
        pose.entry(humanoid.head.clone()).or_default().rot += self.glance.value;
        pose.entry(humanoid.torso.clone()).or_default().rot += self.carry.value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::Animator;

    #[test]
    fn humanoid_glances_without_turning_the_torso() {
        let rig = Rig::from_toml(
            r#"
            name = "test"
            canvas = [60, 100]
            origin = [30, 90]
            scale = 1
            filter = "smooth"
            hitbox = [0, 0, 60, 100]
            humanoid = { head = "head", torso = "torso", eye_y = 20 }

            [[parts]]
            name = "torso"
            image = "torso.png"
            pivot = [0, 0]
            attach = [30, 60]
            z = 0

            [[parts]]
            name = "head"
            parent = "torso"
            image = "head.png"
            pivot = [0, 0]
            attach = [0, 0]
            z = 1
        "#,
        )
        .expect("valid rig");
        let mut animator = Animator::default();
        let mut motion = Kinematics {
            pointer_from_feet: Some(Vec2::new(21.0, -48.0)),
            ..Kinematics::default()
        };
        assert!(animator.update(0.5, &rig, "idle", &motion).parts.is_empty());
        motion.experimental_humanoid = true;
        let idle = animator.update(0.5, &rig, "idle", &motion);
        assert_eq!(idle.parts["torso"].rot, 0.0);
        assert!((0.0..9.0).contains(&idle.parts["head"].rot) && idle.parts["head"].rot > 1.0);

        motion.velocity.x = 10_000.0;
        let held = animator.update(0.5, &rig, "held", &motion);
        assert!((-11.1..-9.0).contains(&held.parts["torso"].rot));
        assert!(held.parts["head"].rot.abs() < 0.1);
    }
}
