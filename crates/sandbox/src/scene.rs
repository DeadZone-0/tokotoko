use std::time::{Duration, Instant};

use glam::Vec2;
use tiny_skia::{Color, Paint, Pixmap, PixmapPaint, Transform};
use tokotoko_core::{
    anim::{Animator, Kinematics},
    brain::{Brain, Mode},
    config::Config,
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
    pub manual: bool,
    floor: bool,
    brain: Brain,
    events: Vec<PetEvent>,
    landing: f32,
    pub debug: bool,
    pub marks: bool,
    pub animation_mode: &'static str,
    pub paused: bool,
    pub mode: Option<usize>,
    pub animator: Animator,
}

enum Grab {
    Window(Vec2),
    Pet { offset: Vec2, start: Instant },
}

impl Scene {
    pub(crate) fn new(size: Vec2, config: &Config) -> Self {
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
        pet.tuning = config.tuning;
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
            manual: false,
            floor: config.floor,
            brain: Brain::new(0, config.behaviour),
            events: Vec::new(),
            landing: 0.0,
            debug: false,
            marks: false,
            animation_mode: "idle",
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

pub(crate) fn step_simulation(
    scene: &mut Scene,
    rig: &Rig,
    experimental_humanoid: bool,
    next_step: &mut Instant,
    now: Instant,
) {
    if *next_step > now {
        return;
    }
    let (output, ledges) = build_world(scene.size, &scene.windows, scene.floor);
    let dt = STEP.as_secs_f32();
    scene.brain.react_to_pointer = rig.humanoid.is_none();
    let experimental_humanoid = experimental_humanoid && rig.humanoid.is_some();
    *next_step = (*next_step).max(now - 11 * STEP);
    while *next_step <= now {
        let (intent, mode) = if scene.manual {
            (manual_intent(scene), Mode::Idle)
        } else {
            scene
                .brain
                .decide(dt, &mut scene.pet, &ledges, scene.cursor, &scene.events)
        };
        scene.events = scene
            .pet
            .step(dt, &ledges, std::slice::from_ref(&output), intent);

        let velocity = match scene.grab {
            Some(Grab::Pet { start, .. }) if experimental_humanoid => scene
                .pet
                .held_velocity(now.duration_since(start).as_secs_f64())
                .clamp_length_max(500.0),
            _ => scene.pet.vel,
        };
        let mut motion = Kinematics {
            velocity,
            pointer_from_feet: scene.cursor.map(|cursor| cursor - scene.pet.pos),
            facing_left: matches!(scene.pet.facing, Facing::Left),
            experimental_humanoid,
            ..Kinematics::default()
        };
        for event in &scene.events {
            if let PetEvent::Landed { impact } = *event {
                motion.landing_speed = impact;
                scene.landing = 0.18;
            }
        }
        let mode = match scene.pet.ground {
            Ground::Held => Mode::Held,
            Ground::Air => {
                motion.vertical_acceleration = scene.pet.tuning.gravity;
                scene.landing = 0.0;
                if matches!(mode, Mode::Startled | Mode::Play) {
                    mode
                } else {
                    Mode::Fall
                }
            }
            Ground::Ledge { .. } if !scene.manual => mode,
            Ground::Ledge { .. } if scene.landing > 0.0 => Mode::Landing,
            Ground::Ledge { .. } if scene.pet.vel.x == 0.0 => Mode::Idle,
            Ground::Ledge { .. } if scene.run => Mode::Run,
            Ground::Ledge { .. } => Mode::Walk,
        };
        let pose = scene.mode.map_or(mode.as_str(), |index| MODES[index]);
        scene.animation_mode = pose;
        scene.animator.update(dt, rig, pose, &motion);
        scene.landing = (scene.landing - dt).max(0.0);
        *next_step += STEP;
    }
}

fn manual_intent(scene: &mut Scene) -> Intent {
    let walk = i8::from(scene.right) - i8::from(scene.left);
    let speed = if scene.run {
        scene.pet.tuning.run_speed
    } else {
        scene.pet.tuning.walk_speed
    };
    let speed = speed * f32::from(walk);
    let jump = if std::mem::take(&mut scene.jump) {
        Some(Vec2::new(speed, -480.0))
    } else if scene.events.contains(&PetEvent::AtEdge { dir: walk }) {
        Some(Vec2::new(speed, 0.0))
    } else {
        None
    };
    Intent {
        walk,
        run: scene.run,
        jump,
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

fn build_world(size: Vec2, surfaces: &[Surface], floor: bool) -> (Output, Vec<Ledge>) {
    let output = Output {
        id: 1,
        rect: Rect::new(0.0, 0.0, size.x, size.y),
        work: Rect::new(0.0, 0.0, size.x, (size.y - 36.0).max(0.0)),
    };
    let mut ledges = ledges(surfaces, std::slice::from_ref(&output), 1.0);
    if !floor {
        ledges.retain(|ledge| ledge.surface.is_some());
    }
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
    let (output, ledges) = build_world(scene.size, &scene.windows, scene.floor);
    let floor = output.work.bottom();
    frame.fill(Color::from_rgba8(235, 239, 242, 255));
    if scene.floor {
        fill(
            frame,
            Rect::new(0.0, floor, scene.size.x, 1.0),
            [103, 122, 136],
            scale,
        );
    }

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
    let parts = rig.resolve(pose, scene.pet.facing);
    let pet = renderer.draw(&parts);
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
    if scene.marks {
        crate::marks::draw_marks(frame, &parts, rig, pose, scene.pet.facing, corner, scale);
    }
}

pub(crate) fn fill(frame: &mut Pixmap, rect: Rect, [r, g, b]: [u8; 3], scale: f32) {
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
