use std::collections::{BTreeMap, HashMap};

use anyhow::{bail, Result};
use glam::{Affine2, Vec2};
use serde::Deserialize;

use crate::{
    anim::{Drive, DriveKind},
    geom::Rect,
    humanoid::Humanoid,
};

#[derive(Deserialize)]
#[serde(remote = "Self")]
pub struct Rig {
    pub name: String,
    #[serde(alias = "canvas_size")]
    pub canvas: [f32; 2],
    pub origin: [f32; 2],
    pub scale: f32,
    pub filter: Filter,
    pub hitbox: [f32; 4],
    pub humanoid: Option<Humanoid>,
    parts: Vec<Part>,
    #[serde(default)]
    pub poses: BTreeMap<String, Pose>,
    #[serde(default)]
    pub modes: BTreeMap<String, String>,
    #[serde(default)]
    pub drives: BTreeMap<String, Drive>,
    #[serde(skip)]
    parents: Vec<Option<usize>>,
    #[serde(skip)]
    order: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    Nearest,
    Smooth,
}

#[derive(Deserialize)]
pub struct Part {
    pub name: String,
    pub parent: Option<String>,
    pub image: Image,
    pub pivot: [f32; 2],
    pub attach: [f32; 2],
    pub z: i32,
    #[serde(default, alias = "base_rotation")]
    pub rot: f32,
    #[serde(default = "flip_with_facing")]
    pub flip_with_facing: bool,
    #[serde(default = "visible")]
    pub visible: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Image {
    File(String),
    Variants(BTreeMap<String, String>),
}

impl Image {
    pub fn files(&self) -> impl Iterator<Item = (Option<&str>, &str)> {
        let (file, variants) = match self {
            Self::File(file) => (Some((None, file.as_str())), None),
            Self::Variants(variants) => (None, Some(variants)),
        };
        file.into_iter().chain(
            variants
                .into_iter()
                .flatten()
                .map(|(name, file)| (Some(name.as_str()), file.as_str())),
        )
    }
}

pub type Pose = BTreeMap<String, PartPose>;
pub struct PoseState {
    pub parts: Pose,
    pub squash: Vec2,
}

impl Default for PoseState {
    fn default() -> Self {
        Self {
            parts: Pose::new(),
            squash: Vec2::ONE,
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(default)]
pub struct PartPose {
    pub rot: f32,
    pub offset: [f32; 2],
    pub scale: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub variant: Option<String>,
    pub visible: Option<bool>,
    pub entry: Option<VariantEntry>,
}

#[derive(Clone, Deserialize)]
pub struct VariantEntry {
    pub fps: f32,
    pub variants: Vec<String>,
}

impl Default for PartPose {
    fn default() -> Self {
        Self {
            rot: 0.0,
            offset: [0.0, 0.0],
            scale: 1.0,
            scale_x: 1.0,
            scale_y: 1.0,
            variant: None,
            visible: None,
            entry: None,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Facing {
    Right,
    Left,
}

pub struct DrawPart<'a> {
    pub part: &'a Part,
    pub transform: Affine2,
    pub image: &'a str,
    pub variant: Option<&'a str>,
}

fn flip_with_facing() -> bool {
    true
}

fn visible() -> bool {
    true
}

impl Rig {
    pub fn from_toml(input: &str) -> Result<Self> {
        let mut rig = Self::deserialize(toml::Deserializer::parse(input)?)?;
        rig.validate()?;

        for mode in [
            "idle", "walk", "run", "sit", "sleep", "fall", "held", "startled", "curious", "landing",
        ] {
            rig.modes
                .entry(mode.to_owned())
                .or_insert_with(|| mode.to_owned());
        }
        for (mode, fallback) in [
            ("play", "startled"),
            ("groom", "sit"),
            ("lookout", "curious"),
            ("greet", "curious"),
            ("commit", "lookout"),
            ("back_off", "lookout"),
        ] {
            if !rig.modes.contains_key(mode) {
                let pose = if rig.poses.contains_key(mode) {
                    mode.to_owned()
                } else {
                    rig.modes
                        .get(fallback)
                        .cloned()
                        .unwrap_or_else(|| fallback.to_owned())
                };
                rig.modes.insert(mode.to_owned(), pose);
            }
        }
        Ok(rig)
    }

    fn validate(&mut self) -> Result<()> {
        let [w, h] = self.canvas;
        let canvas = Rect::new(0.0, 0.0, w, h);
        if w <= 0.0 || h <= 0.0 || !w.is_finite() || !h.is_finite() {
            bail!("canvas dimensions must be positive and finite");
        }
        if !canvas.contains(Vec2::from_array(self.origin)) {
            bail!("origin must be inside the canvas");
        }
        let [x, y, w, h] = self.hitbox;
        if !(w >= 0.0
            && h >= 0.0
            && canvas.contains(Vec2::new(x, y))
            && canvas.contains(Vec2::new(x + w, y + h)))
        {
            bail!("hitbox must be inside the canvas");
        }

        let mut names = HashMap::with_capacity(self.parts.len());
        for (index, part) in self.parts.iter().enumerate() {
            if names.insert(part.name.as_str(), index).is_some() {
                bail!("duplicate part '{}'", part.name);
            }
            if matches!(&part.image, Image::Variants(variants) if variants.is_empty()) {
                bail!("part '{}' has no image variants", part.name);
            }
        }

        if let Some(humanoid) = &self.humanoid {
            for name in [&humanoid.head, &humanoid.torso] {
                if !names.contains_key(name.as_str()) {
                    bail!("humanoid refers to unknown part '{name}'");
                }
            }
            if !(0.0..=self.canvas[1]).contains(&humanoid.eye_y) {
                bail!("humanoid eye_y must be inside the canvas");
            }
        }

        for (pose, entries) in &self.poses {
            for (part, entry) in entries {
                let Some(&index) = names.get(part.as_str()) else {
                    bail!("pose '{pose}' refers to unknown part '{part}'");
                };
                let frames = if let Some(sequence) = &entry.entry {
                    if !sequence.fps.is_finite()
                        || sequence.fps <= 0.0
                        || sequence.variants.is_empty()
                    {
                        bail!(
                            "pose '{pose}' needs entry frames and a positive fps for part '{part}'"
                        );
                    }
                    sequence.variants.as_slice()
                } else {
                    &[]
                };
                for variant in entry.variant.iter().chain(frames) {
                    if !matches!(&self.parts[index].image, Image::Variants(variants) if variants.contains_key(variant))
                    {
                        bail!(
                            "pose '{pose}' refers to unknown variant '{variant}' for part '{part}'"
                        );
                    }
                }
            }
        }

        for (name, drive) in &self.drives {
            if !names.contains_key(drive.part.as_str()) {
                bail!("drive '{name}' refers to unknown part '{}'", drive.part);
            }
            if matches!(&drive.kind, DriveKind::Keyframes(frames) if !frames.is_valid()) {
                bail!("drive '{name}' needs finite keyframes and a positive frequency");
            }
        }

        for part in &self.parts {
            let parent = match part.parent.as_deref() {
                Some(name) => {
                    let Some(&index) = names.get(name) else {
                        bail!("part '{}' has unknown parent '{name}'", part.name);
                    };
                    Some(index)
                }
                None => None,
            };
            self.parents.push(parent);
        }

        let mut seen = vec![None; self.parts.len()];
        let mut path = Vec::new();
        for start in 0..self.parts.len() {
            let mut next = Some(start);
            while let Some(index) = next {
                match seen[index] {
                    Some(owner) if owner == start => {
                        bail!("parent cycle at part '{}'", self.parts[index].name);
                    }
                    Some(_) => break,
                    None => {
                        seen[index] = Some(start);
                        path.push(index);
                        next = self.parents[index];
                    }
                }
            }
            self.order.extend(path.drain(..).rev());
        }
        Ok(())
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    pub fn resolve(&self, pose: &PoseState, facing: Facing) -> Vec<DrawPart<'_>> {
        let neutral = PartPose::default();
        let mut transforms = vec![None; self.parts.len()];
        let mut draws = Vec::with_capacity(self.parts.len());
        let mirror = Affine2::from_scale_angle_translation(
            Vec2::new(-1.0, 1.0),
            0.0,
            Vec2::new(2.0 * self.origin[0], 0.0),
        );

        let origin = Vec2::from_array(self.origin);
        let squash =
            Affine2::from_scale_angle_translation(pose.squash, 0.0, origin - pose.squash * origin);

        for &index in &self.order {
            let part = &self.parts[index];
            let entry = pose.parts.get(&part.name).unwrap_or(&neutral);
            if !entry.visible.unwrap_or(part.visible) {
                continue;
            }
            let pivot = Vec2::from_array(part.pivot);
            let attach = Vec2::from_array(part.attach) + Vec2::from_array(entry.offset);
            let local = Affine2::from_scale_angle_translation(
                entry.scale * Vec2::new(entry.scale_x, entry.scale_y),
                (part.rot + entry.rot).to_radians(),
                attach,
            ) * Affine2::from_translation(-pivot);

            // A root's attachment is in canvas coordinates.
            let right = match self.parents[index] {
                Some(parent) => {
                    let Some(transform) = transforms[parent] else {
                        continue;
                    };
                    transform * local
                }
                None => local,
            };
            transforms[index] = Some(right);
            let transform = match facing {
                Facing::Right => right,
                Facing::Left if part.flip_with_facing => mirror * right,
                Facing::Left => {
                    let anchor = right.transform_point2(pivot);
                    Affine2 {
                        translation: right.translation + (mirror.transform_point2(anchor) - anchor),
                        ..right
                    }
                }
            };

            let (variant, image) = match &part.image {
                Image::File(file) => (None, file.as_str()),
                Image::Variants(variants) => {
                    let (name, file) = entry
                        .variant
                        .as_ref()
                        .and_then(|name| variants.get_key_value(name))
                        .or_else(|| variants.get_key_value("default"))
                        .or_else(|| variants.get_key_value("open"))
                        .or_else(|| variants.first_key_value())
                        .expect("validated image variants");
                    (Some(name.as_str()), file.as_str())
                }
            };

            draws.push((
                index,
                DrawPart {
                    part,
                    transform: squash * transform,
                    image,
                    variant,
                },
            ));
        }

        draws.sort_unstable_by_key(|(index, draw)| (draw.part.z, *index));
        draws.into_iter().map(|(_, draw)| draw).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIG: &str = r#"
        name = "test"
        canvas = [32, 24]
        origin = [16, 22]
        scale = 1
        filter = "nearest"
        hitbox = [0, 0, 32, 24]

        [[parts]]
        name = "leaf"
        parent = "joint"
        image = "leaf.png"
        pivot = [0, 0]
        attach = [2, 1]
        z = 0

        [[parts]]
        name = "joint"
        parent = "root"
        image = { open = "open.png", closed = "closed.png" }
        pivot = [1, 0]
        attach = [3, 1]
        z = 1
        flip_with_facing = false

        [[parts]]
        name = "root"
        image = "root.png"
        pivot = [1, 1]
        attach = [10, 10]
        z = -1
        rot = 90

        [poses.bent.joint]
        rot = -90
        offset = [1, 0]
        scale = 2
        variant = "closed"

        [modes]
        sit = "bent"
    "#;

    #[test]
    fn chain_and_facing() {
        let rig = Rig::from_toml(RIG).expect("valid rig");
        let pose = PoseState {
            parts: rig.poses["bent"].clone(),
            ..PoseState::default()
        };
        for (facing, expected) in [
            (Facing::Right, [[10.0, 10.0], [14.0, 15.0], [12.0, 13.0]]),
            (Facing::Left, [[22.0, 10.0], [18.0, 15.0], [24.0, 13.0]]),
        ] {
            let draws = rig.resolve(&pose, facing);
            let names: Vec<_> = draws.iter().map(|draw| draw.part.name.as_str()).collect();
            assert_eq!(names, ["root", "leaf", "joint"]);
            let points = [Vec2::ONE, Vec2::X, Vec2::new(2.0, 0.0)];
            for ((draw, point), expected) in draws.iter().zip(points).zip(expected) {
                let actual = draw.transform.transform_point2(point);
                assert!(
                    actual.abs_diff_eq(Vec2::from_array(expected), 0.0001),
                    "{} mapped {point} to {actual}, expected {expected:?}",
                    draw.part.name
                );
            }
        }
        assert_eq!(rig.modes["walk"], "walk");
        assert_eq!(rig.modes["sit"], "bent");
    }

    #[test]
    fn image_variants() {
        let rig = Rig::from_toml(RIG).expect("valid rig");
        let mut pose = PoseState::default();
        for (requested, variant, file) in [
            (None, "open", "open.png"),
            (Some("closed"), "closed", "closed.png"),
            (Some("missing"), "open", "open.png"),
        ] {
            pose.parts.insert(
                "joint".to_owned(),
                PartPose {
                    variant: requested.map(str::to_owned),
                    ..PartPose::default()
                },
            );
            let draws = rig.resolve(&pose, Facing::Right);
            assert_eq!((draws[2].variant, draws[2].image), (Some(variant), file));
            assert_eq!((draws[0].variant, draws[0].image), (None, "root.png"));
        }
    }

    #[test]
    fn invalid_rigs() {
        for (from, to, expected) in [
            (
                "name = \"root\"",
                "name = \"root\"\nparent = \"leaf\"",
                "parent cycle",
            ),
            (
                "parent = \"root\"",
                "parent = \"missing\"",
                "unknown parent 'missing'",
            ),
            (
                "name = \"leaf\"",
                "name = \"joint\"",
                "duplicate part 'joint'",
            ),
            (
                "poses.bent.joint",
                "poses.bent.missing",
                "unknown part 'missing'",
            ),
            (
                "variant = \"closed\"",
                "variant = \"missing\"",
                "unknown variant 'missing'",
            ),
            (
                "hitbox = [0, 0, 32, 24]",
                "hitbox = [0, 0, 33, 24]",
                "hitbox must be inside",
            ),
        ] {
            let error = Rig::from_toml(&RIG.replacen(from, to, 1))
                .err()
                .expect("invalid rig");
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
