use std::time::Instant;

use anyhow::Result;
use glam::{Affine2, Vec2};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};
use tokotoko_core::{geom::Rect, pet::Ground, rig::Image};

use super::App;
use crate::{
    backend::{Frame, Origin},
    bubble::Bubble,
    social::Activity,
};

impl App {
    pub(super) fn draw(&mut self, now: Instant) -> Result<bool> {
        let Some(world) = &self.scene.world else {
            return Ok(false);
        };
        let feet = self.scene.pet.pos;
        // Recreating the surface would end Wayland's implicit pointer grab.
        let active = if self.scene.pet.ground == Ground::Held {
            self.backend
                .mapped_output()
                .and_then(|id| world.outputs.iter().find(|output| output.id == id))
        } else {
            None
        };
        let output = active.or_else(|| self.scene.output(world));
        let Some(output) = output else {
            self.target = None;
            return Ok(false);
        };
        if !self.scene.placed {
            self.target = None;
            return Ok(false);
        }
        let corner = feet - Vec2::from_array(self.rig.origin) * self.rig.scale - self.padding;
        let speech = self.scene.speech(now);
        let [x, y, w, h] = self.rig.hitbox.map(|value| value * self.rig.scale);
        let pet = Rect::new(x + self.padding.x, y + self.padding.y, w, h);
        let bubble = speech.and_then(|(line, _)| {
            Bubble::place(
                line,
                corner,
                feet.x - corner.x,
                self.logical_size,
                output.rect,
                pet,
            )
        });
        let company = self.scene.company(now);
        let flower = company.and_then(|(activity, leading, elapsed, other)| {
            if activity != Activity::Flower
                || leading && elapsed >= 2250
                || !leading && elapsed < 2250
            {
                return None;
            }
            let side = (other.pos.x - feet.x).signum();
            let reach = self.scene.reach;
            let hand = feet + Vec2::new(side * reach.x, -reach.y);
            if !leading {
                return Some((hand - corner).round());
            }
            let progress = (elapsed.saturating_sub(1350) as f32 / 900.0).min(1.0);
            let end = other.pos - Vec2::new(side * other.reach.x, other.reach.y);
            let arc = (std::f32::consts::PI * progress).sin() * 19.0;
            Some((hand.lerp(end, progress) - Vec2::Y * arc - corner).round())
        });
        self.target = Some((output.id, corner));
        let scale = self.output_scale(output.id).unwrap_or(120);
        let resized = self.buffer_scale != scale;
        if resized {
            let size = self
                .logical_size
                .map(|logical| ((u64::from(logical) * u64::from(scale) + 60) / 120).max(1) as u32);
            let ratio = Vec2::from_array(size.map(|value| value as f32))
                / Vec2::from_array(self.logical_size.map(|value| value as f32));
            self.renderer.resize(
                size,
                (self.rig.scale * ratio).to_array(),
                (self.padding * ratio).to_array(),
            )?;
            self.buffer_scale = scale;
        }

        let mut parts = self
            .rig
            .resolve(self.scene.animator.pose(), self.scene.pet.facing);
        let mut hitbox = self.scene.hitbox(&self.rig);
        let dance = company.and_then(|(activity, leading, elapsed, _)| {
            if activity != Activity::Dance || !(450..4200).contains(&elapsed) {
                return None;
            }
            let beat = (elapsed - 450) as f32 / 430.0 * std::f32::consts::PI;
            let sway = beat.sin() * if leading { 0.23 } else { -0.23 };
            let lift = -4.0 * beat.sin().abs() / self.rig.scale;
            Some((sway, lift))
        });
        if let Some((angle, lift)) = self
            .scene
            .flip_angle(now)
            .map(|angle| (angle, 0.0))
            .or(dance)
        {
            let pivot = hitbox.center();
            let center = pivot + Vec2::Y * lift;
            let transform = Affine2::from_scale_angle_translation(Vec2::ONE, angle, center)
                * Affine2::from_translation(-pivot);
            for part in &mut parts {
                part.transform = transform * part.transform;
            }
            let (sin, cos) = angle.sin_cos();
            let half = 0.5
                * Vec2::new(
                    hitbox.w * cos.abs() + hitbox.h * sin.abs(),
                    hitbox.w * sin.abs() + hitbox.h * cos.abs(),
                );
            hitbox = Rect::new(
                center.x - half.x,
                center.y - half.y,
                half.x * 2.0,
                half.y * 2.0,
            );
        }
        if let Some((_, variants_to_try)) = speech {
            for part in &mut parts {
                if let Image::Variants(variants) = &part.part.image {
                    if let Some((variant, image)) = variants_to_try.iter().find_map(|&variant| {
                        if variant == "open" && part.part.name != "eyes" {
                            return None;
                        }
                        variants.get(variant).map(|image| (variant, image))
                    }) {
                        part.image = image;
                        part.variant = Some(variant);
                        if variant == "open" {
                            let pivot = Vec2::from_array(part.part.pivot);
                            part.transform *= Affine2::from_scale_angle_translation(
                                Vec2::new(1.0, 1.3),
                                0.0,
                                Vec2::new(0.0, -pivot.y * 0.3),
                            );
                        }
                    }
                }
            }
        }
        let changed = resized
            || self.drawn.as_ref().is_none_or(|drawn| {
                drawn.len() != parts.len()
                    || drawn
                        .iter()
                        .zip(&parts)
                        .any(|((name, variant, transform), part)| {
                            name != &part.part.name
                                || variant.as_deref() != part.variant
                                || *transform != part.transform
                        })
            });
        if changed {
            self.drawn = Some(
                parts
                    .iter()
                    .map(|part| {
                        (
                            part.part.name.clone(),
                            part.variant.map(str::to_owned),
                            part.transform,
                        )
                    })
                    .collect(),
            );
        }
        let redraw = changed || bubble != self.bubble || flower != self.flower;
        if redraw {
            self.renderer.draw(&parts);
            if let Some(point) = flower {
                draw_flower(self.renderer.pixmap_mut(), self.logical_size, point);
            }
            if let Some(bubble) = bubble {
                bubble.draw(self.renderer.pixmap_mut(), self.logical_size);
            }
            self.bubble = bubble;
            self.flower = flower;
        }
        hitbox.x += self.padding.x / self.rig.scale;
        hitbox.y += self.padding.y / self.rig.scale;
        if !redraw && self.hitbox == Some(hitbox) {
            return Ok(false);
        }
        self.hitbox = Some(hitbox);
        Ok(true)
    }
    pub(super) fn present(&mut self, changed: bool) -> Result<()> {
        let placement = self.target.and_then(|(id, corner)| {
            let world = self.scene.world.as_ref()?;
            let display = world.monitor_info(id)?;
            let hitbox = self.hitbox?;
            #[cfg(target_os = "linux")]
            let origin = {
                let output = world.outputs.iter().find(|output| output.id == id)?;
                Origin {
                    display,
                    output_origin: Vec2::new(output.rect.x, output.rect.y),
                    global: corner,
                }
            };
            #[cfg(not(target_os = "linux"))]
            let origin = Origin {
                display,
                global: corner,
            };
            Some((origin, hitbox))
        });
        let Some((origin, hitbox)) = placement else {
            if self.backend.mapped_output().is_some() {
                self.scene.lose_pointer();
            }
            return self.backend.set_visible(false);
        };
        self.backend.set_visible(true)?;
        self.backend.present(
            changed.then(|| Frame {
                pixmap: self.renderer.pixmap(),
                canvas_scale: self.rig.scale,
                logical_size: self.logical_size,
            }),
            origin,
            hitbox,
        )
    }
}

fn draw_flower(frame: &mut Pixmap, size: [u32; 2], point: Vec2) {
    let transform = Transform::from_scale(
        frame.width() as f32 / size[0] as f32,
        frame.height() as f32 / size[1] as f32,
    );
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    let mut stem = PathBuilder::new();
    stem.move_to(point.x - 1.5, point.y);
    stem.line_to(point.x + 1.5, point.y);
    stem.line_to(point.x + 0.5, point.y + 6.0);
    stem.quad_to(point.x + 5.5, point.y + 3.0, point.x + 6.0, point.y + 4.0);
    stem.quad_to(point.x + 5.5, point.y + 8.0, point.x, point.y + 8.0);
    stem.line_to(point.x - 0.5, point.y + 11.0);
    stem.line_to(point.x - 3.0, point.y + 11.0);
    stem.close();
    if let Some(stem) = stem.finish() {
        paint.set_color_rgba8(48, 111, 55, 255);
        frame.fill_path(&stem, &paint, FillRule::Winding, transform, None);
    }

    let mut petals = PathBuilder::new();
    for index in 0..5 {
        let angle = index as f32 * std::f32::consts::TAU / 5.0;
        let (sin, cos) = angle.sin_cos();
        petals.push_circle(point.x + 4.0 * sin, point.y - 4.0 * cos, 3.4);
    }
    if let Some(petals) = petals.finish() {
        paint.set_color_rgba8(225, 79, 132, 255);
        frame.fill_path(&petals, &paint, FillRule::Winding, transform, None);
    }
    if let Some(center) = PathBuilder::from_circle(point.x, point.y, 2.5) {
        paint.set_color_rgba8(255, 209, 91, 255);
        frame.fill_path(&center, &paint, FillRule::Winding, transform, None);
    }
}
