use std::time::{Duration, Instant};

use glam::Vec2;
use tiny_skia::{Color, Paint, Pixmap, PixmapPaint, Transform};
use tokotoko_core::{
    anim::{Animator, Kinematics},
    geom::{Output, Rect, Surface},
    ledge::{ledges, Ledge},
    pet::{Ground, Intent, Pet, PetEvent},
    rig::{Facing, PoseState, Rig},
};
use tokotoko_render::Renderer;

pub(crate) const MODES: [&str; 7] = ["idle", "walk", "run", "sit", "sleep", "fall", "held"];
pub(crate) const STEP: Duration = Duration::from_nanos(8_333_333);

pub(crate) struct Scene {
    pub size: Vec2,
    windows: [Surface; 4],
    pub cursor: Option<Vec2>,
    grab: Option<Grab>,
    pub pet: Pet,
    pub left: bool,
    pub right: bool,
    pub run: bool,
    pub jump: bool,
    landing: f32,
    pub debug: bool,
    pub paused: bool,
    pub mode: Option<usize>,
    pub animator: Animator,
}

enum Grab {
    Window(Vec2),
    Pet { offset: Vec2, start: Instant },
}

impl Scene {
    pub(crate) fn new(size: Vec2) -> Self {
        let windows = [
            [0.08, 0.20, 0.34, 0.38],
            [0.32, 0.32, 0.31, 0.33],
            [0.58, 0.15, 0.34, 0.38],
            [0.64, 0.53, 0.28, 0.26],
        ];
        let windows = std::array::from_fn(|index| {
            let [x, y, w, h] = windows[index];
            Surface {
                id: index as u64 + 1,
                rect: Rect::new(x * size.x, y * size.y, w * size.x, h * size.y),
                z: index as u32,
            }
        });
        let first = windows[0].rect;
        let mut pet = Pet::new(Vec2::new(first.center().x, first.y));
        pet.ground = Ground::Ledge {
            surface: Some(windows[0].id),
            rel_x: first.w * 0.5,
        };
        Self {
            size,
            windows,
            cursor: None,
            grab: None,
            pet,
            left: false,
            right: false,
            run: false,
            jump: false,
            landing: 0.0,
            debug: false,
            paused: false,
            mode: None,
            animator: Animator::default(),
        }
    }

    pub(crate) fn move_cursor(&mut self, cursor: Vec2, now: Instant) {
        self.cursor = Some(cursor);
        match self.grab {
            Some(Grab::Window(grab)) => {
                let rect = &mut self.windows[3].rect;
                let limit = (self.size - Vec2::new(rect.w, rect.h)).max(Vec2::ZERO);
                let origin = (cursor - grab).clamp(Vec2::ZERO, limit);
                rect.x = origin.x;
                rect.y = origin.y;
            }
            Some(Grab::Pet { offset, start }) => {
                self.pet
                    .sample_held(cursor + offset, now.duration_since(start).as_secs_f64());
            }
            None => {}
        }
    }

    pub(crate) fn press(&mut self, rig: &Rig, now: Instant) {
        let Some(cursor) = self.cursor else { return };
        if pet_bounds(&self.pet, rig, self.animator.pose()).contains(cursor) {
            self.mode = None;
            self.landing = 0.0;
            self.grab = Some(Grab::Pet {
                offset: self.pet.pos - cursor,
                start: now,
            });
            self.pet.sample_held(self.pet.pos, 0.0);
            return;
        }
        let Some(index) = self
            .windows
            .iter()
            .rposition(|window| window.rect.contains(cursor))
        else {
            return;
        };
        self.windows[index..].rotate_left(1);
        for (z, window) in self.windows.iter_mut().enumerate() {
            window.z = z as u32;
        }
        let rect = self.windows[3].rect;
        self.grab = Some(Grab::Window(cursor - Vec2::new(rect.x, rect.y)));
    }

    pub(crate) fn release(&mut self, now: Instant) {
        if let Some(Grab::Pet { start, .. }) = self.grab.take() {
            self.pet.release(now.duration_since(start).as_secs_f64());
        }
    }

    pub(crate) fn resize(&mut self, size: Vec2) {
        self.size = size;
        for window in &mut self.windows {
            let rect = &mut window.rect;
            rect.x = rect.x.min((size.x - rect.w).max(0.0));
            rect.y = rect.y.min((size.y - rect.h).max(0.0));
        }
    }
}

pub(crate) fn step_simulation(scene: &mut Scene, rig: &Rig, next_step: &mut Instant, now: Instant) {
    if *next_step > now {
        return;
    }
    let (output, ledges) = build_world(scene.size, &scene.windows);
    let dt = STEP.as_secs_f32();
    *next_step = (*next_step).max(now - 11 * STEP);
    while *next_step <= now {
        let walk = i8::from(scene.right) - i8::from(scene.left);
        let speed = if scene.run {
            scene.pet.tuning.run_speed
        } else {
            scene.pet.tuning.walk_speed
        };
        let jump =
            std::mem::take(&mut scene.jump).then(|| Vec2::new(f32::from(walk) * speed, -480.0));
        let intent = Intent {
            walk,
            run: scene.run,
            jump,
        };
        let mut motion = Kinematics::default();
        for event in scene
            .pet
            .step(dt, &ledges, std::slice::from_ref(&output), intent)
        {
            match event {
                PetEvent::Landed { impact } => {
                    motion.landing_speed = impact;
                    scene.landing = 0.18;
                }
                PetEvent::AtEdge { dir } => {
                    scene.pet.ground = Ground::Air;
                    scene.pet.vel.x = f32::from(dir) * speed;
                }
                PetEvent::HitWall => {}
            }
        }
        motion.velocity = scene.pet.vel;
        if scene.pet.ground == Ground::Air {
            motion.vertical_acceleration = scene.pet.tuning.gravity;
            scene.landing = 0.0;
        }
        let mode = scene.mode.map_or_else(
            || match scene.pet.ground {
                Ground::Held => "held",
                Ground::Air => "fall",
                Ground::Ledge { .. } if scene.landing > 0.0 => "landing",
                Ground::Ledge { .. } if scene.pet.vel.x == 0.0 => "idle",
                Ground::Ledge { .. } if scene.run => "run",
                Ground::Ledge { .. } => "walk",
            },
            |index| MODES[index],
        );

        scene.animator.update(dt, rig, mode, &motion);
        scene.landing = (scene.landing - dt).max(0.0);
        *next_step += STEP;
    }
}

fn pet_bounds(pet: &Pet, rig: &Rig, pose: &PoseState) -> Rect {
    let [x, y, w, h] = rig.hitbox;
    let [origin_x, origin_y] = rig.origin;
    let x = match pet.facing {
        Facing::Right => x - origin_x,
        Facing::Left => origin_x - (x + w),
    };
    let scale = pose.squash * rig.scale;
    Rect::new(
        pet.pos.x + x * scale.x,
        pet.pos.y + (y - origin_y) * scale.y,
        w * scale.x,
        h * scale.y,
    )
}

fn build_world(size: Vec2, surfaces: &[Surface]) -> (Output, Vec<Ledge>) {
    let output = Output {
        id: 1,
        rect: Rect::new(0.0, 0.0, size.x, size.y),
        work: Rect::new(0.0, 0.0, size.x, (size.y - 36.0).max(0.0)),
    };
    let ledges = ledges(surfaces, std::slice::from_ref(&output), 1.0);
    (output, ledges)
}

pub(crate) fn draw_scene(
    frame: &mut Pixmap,
    scene: &Scene,
    rig: &Rig,
    pose: &PoseState,
    renderer: &mut Renderer,
    scale: f32,
) {
    let (output, ledges) = build_world(scene.size, &scene.windows);
    let floor = output.work.bottom();
    frame.fill(Color::from_rgba8(235, 239, 242, 255));
    fill(
        frame,
        Rect::new(0.0, floor, scene.size.x, 1.0),
        [103, 122, 136],
        scale,
    );

    let colors = [
        [207, 221, 233],
        [219, 231, 215],
        [230, 218, 225],
        [230, 224, 207],
    ];
    for window in &scene.windows {
        let rect = window.rect;
        fill(frame, rect, [91, 109, 125], scale);
        fill(
            frame,
            Rect::new(rect.x + 1.0, rect.y + 1.0, rect.w - 2.0, rect.h - 2.0),
            colors[(window.id - 1) as usize],
            scale,
        );
        fill(
            frame,
            Rect::new(rect.x + 1.0, rect.y + 22.0, rect.w - 2.0, 1.0),
            [91, 109, 125],
            scale,
        );
    }

    let feet = scene.pet.pos;
    let corner = feet - Vec2::from_array(rig.origin) * rig.scale;
    let pet = renderer.draw(&rig.resolve(pose, scene.pet.facing));
    let paint = PixmapPaint {
        quality: match rig.filter {
            tokotoko_core::rig::Filter::Nearest => tiny_skia::FilterQuality::Nearest,
            tokotoko_core::rig::Filter::Smooth => tiny_skia::FilterQuality::Bilinear,
        },
        ..PixmapPaint::default()
    };
    frame.draw_pixmap(
        0,
        0,
        pet.as_ref(),
        &paint,
        Transform::from_row(scale, 0.0, 0.0, scale, corner.x * scale, corner.y * scale),
        None,
    );

    if scene.debug {
        for ledge in ledges {
            fill(
                frame,
                Rect::new(ledge.x0, ledge.y - 1.0, ledge.x1 - ledge.x0, 2.0),
                [0, 135, 131],
                scale,
            );
        }
        let Rect { x, y, w, h } = pet_bounds(&scene.pet, rig, pose);
        for edge in [
            Rect::new(x, y, w, 1.0),
            Rect::new(x, y + h, w, 1.0),
            Rect::new(x, y, 1.0, h),
            Rect::new(x + w, y, 1.0, h + 1.0),
        ] {
            fill(frame, edge, [192, 48, 78], scale);
        }
        fill(
            frame,
            Rect::new(feet.x - 2.0, feet.y - 2.0, 5.0, 5.0),
            [192, 48, 78],
            scale,
        );
    }
}

fn fill(frame: &mut Pixmap, rect: Rect, [r, g, b]: [u8; 3], scale: f32) {
    if let Some(rect) = tiny_skia::Rect::from_xywh(
        rect.x * scale,
        rect.y * scale,
        rect.w * scale,
        rect.h * scale,
    ) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, 255);
        frame.fill_rect(rect, &paint, Transform::identity(), None);
    }
}
