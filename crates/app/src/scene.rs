use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use glam::Vec2;
use tokotoko_core::{
    anim::{Animator, Kinematics},
    brain::{Brain, Mode},
    config::Config,
    geom::{Output, Rect},
    ledge::{ledges, Ledge},
    pet::{Ground, Intent, Pet, PetEvent},
    rig::{Facing, Rig},
};
use tokotoko_hyprland::{ipc::World, overlay::PointerEvent};

const LEFT_BUTTON: u32 = 0x110;
const DRAG_DISTANCE: f32 = 4.0;
const CLICK_TIME: Duration = Duration::from_millis(300);
const HAPPY_TIME: Duration = Duration::from_millis(600);

pub(crate) struct Scene {
    pub pet: Pet,
    pub mode: Mode,
    pub animator: Animator,
    pub world: Option<World>,
    ledges: Vec<Ledge>,
    brain: Brain,
    events: Vec<PetEvent>,
    pointer: Option<Vec2>,
    press: Option<Press>,
    happy_until: Option<Instant>,
    hop: bool,
    pub placed: bool,
}

struct Press {
    position: Vec2,
    offset: Vec2,
    started: Instant,
}

impl Scene {
    pub(crate) fn new(config: &Config, rig: &Rig) -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos() as u64);
        let mut brain = Brain::new(seed, config.behaviour);
        brain.react_to_pointer = rig.humanoid.is_none();
        let mut pet = Pet::new(Vec2::ZERO);
        pet.tuning = config.tuning;
        Self {
            pet,
            mode: Mode::Idle,
            animator: Animator::default(),
            world: None,
            ledges: Vec::new(),
            brain,
            events: Vec::new(),
            pointer: None,
            press: None,
            happy_until: None,
            hop: false,
            placed: false,
        }
    }

    pub(crate) fn set_world(&mut self, world: World, floor: bool) {
        if self.world.as_ref() == Some(&world) {
            return;
        }
        let previous_world = self.world.take();
        if self.placed {
            if let Some((old, previous)) = previous_world.as_ref().and_then(|world| {
                let output = self.output(world)?;
                Some((output, world.monitor_info(output.id)?))
            }) {
                let replacement = world.outputs.iter().find_map(|output| {
                    let info = world.monitor_info(output.id)?;
                    (info.name == previous.name).then_some((output, info))
                });
                if let Some((output, info)) = replacement {
                    if output.rect != old.rect {
                        self.lose_pointer();
                        let local = self.pet.pos - Vec2::new(old.rect.x, old.rect.y);
                        self.pet.pos = (Vec2::new(output.rect.x, output.rect.y) + local).clamp(
                            Vec2::new(output.rect.x, output.rect.y),
                            Vec2::new(output.rect.right(), output.work.bottom()),
                        );
                    }
                    if info.workspace != previous.workspace {
                        self.lose_pointer();
                        if matches!(
                            self.pet.ground,
                            Ground::Ledge {
                                surface: Some(_),
                                ..
                            }
                        ) {
                            self.pet.ground = Ground::Air;
                        }
                        self.events.clear();
                    }
                } else if let Some(output) = world.outputs.iter().min_by(|a, b| {
                    self.pet
                        .pos
                        .distance_squared(a.rect.center())
                        .total_cmp(&self.pet.pos.distance_squared(b.rect.center()))
                }) {
                    self.lose_pointer();
                    self.pet.pos = self.pet.pos.clamp(
                        Vec2::new(output.rect.x, output.rect.y),
                        Vec2::new(output.rect.right(), output.work.bottom()),
                    );
                    self.pet.ground = Ground::Air;
                    self.pet.vel = Vec2::ZERO;
                    self.events.clear();
                }
            }
        }
        self.ledges = ledges(&world.surfaces, &world.outputs, 1.0);
        if !floor {
            self.ledges.retain(|ledge| ledge.surface.is_some());
        }
        self.world = Some(world);
    }

    pub(crate) fn output<'a>(&self, world: &'a World) -> Option<&'a Output> {
        let feet = self.pet.pos;
        world
            .outputs
            .iter()
            .find(|output| output.rect.contains(feet))
            .or_else(|| {
                world
                    .outputs
                    .iter()
                    .filter(|output| {
                        feet.x >= output.rect.x
                            && feet.x <= output.rect.right()
                            && feet.y < output.rect.y
                    })
                    .min_by(|a, b| a.rect.y.total_cmp(&b.rect.y))
            })
    }

    pub(crate) fn hidden(&self) -> bool {
        self.world.as_ref().is_some_and(|world| {
            self.output(world)
                .and_then(|output| world.monitor_info(output.id))
                .is_some_and(|monitor| monitor.fullscreen)
        })
    }

    pub(crate) fn step(&mut self, dt: f32, rig: &Rig, experimental_humanoid: bool) {
        let Some(world) = &self.world else { return };
        if self.hidden() {
            return;
        }
        let feet = self.pet.pos;
        let outside = world.outputs.iter().all(|output| {
            let rect = output.rect;
            feet.x < rect.x || feet.x > rect.right() || feet.y > rect.bottom()
        });
        if (!self.placed || outside) && self.pet.ground != Ground::Held {
            let height = (rig.origin[1] - rig.hitbox[1]) * rig.scale;
            let visible = |ledge: &&Ledge| {
                let feet = Vec2::new((ledge.x0 + ledge.x1) * 0.5, ledge.y);
                world
                    .outputs
                    .iter()
                    .any(|output| output.rect.contains(feet) && feet.y - output.rect.y >= height)
            };
            let Some(ledge) = self
                .ledges
                .iter()
                .filter(visible)
                .find(|ledge| ledge.surface.is_some())
                .or_else(|| self.ledges.iter().find(visible))
                .or_else(|| self.ledges.first())
            else {
                self.placed = false;
                return;
            };
            let x = (ledge.x0 + ledge.x1) * 0.5;
            self.pet.pos = Vec2::new(x, ledge.y);
            self.pet.vel = Vec2::ZERO;
            self.pet.ground = Ground::Ledge {
                surface: ledge.surface,
                rel_x: x - ledge.origin_x,
            };
            self.placed = true;
        }

        let (mut intent, mode) =
            self.brain
                .decide(dt, &mut self.pet, &self.ledges, self.pointer, &self.events);
        if self.press.is_some() {
            intent = Intent::default();
        }
        if std::mem::take(&mut self.hop) {
            let up = (2.0 * self.pet.tuning.gravity * 12.0).sqrt();
            if self.pet.ground == Ground::Air {
                self.pet.vel.y = -up;
            } else {
                intent.jump = Some(Vec2::new(0.0, -up));
            }
        }
        self.events = self.pet.step(dt, &self.ledges, &world.outputs, intent);

        let next_mode = match self.pet.ground {
            Ground::Held => Mode::Held,
            Ground::Air if mode != Mode::Startled => Mode::Fall,
            _ => mode,
        };
        if next_mode != self.mode {
            log::debug!("mode {}", next_mode.as_str());
            self.mode = next_mode;
        }
        let motion = Kinematics {
            velocity: self.pet.vel,
            vertical_acceleration: if self.pet.ground == Ground::Air {
                self.pet.tuning.gravity
            } else {
                0.0
            },
            landing_speed: self
                .events
                .iter()
                .find_map(|event| match event {
                    PetEvent::Landed { impact } => Some(*impact),
                    _ => None,
                })
                .unwrap_or(0.0),
            pointer_from_feet: self.pointer.map(|pointer| pointer - self.pet.pos),
            facing_left: matches!(self.pet.facing, Facing::Left),
            experimental_humanoid: experimental_humanoid && rig.humanoid.is_some(),
        };
        self.animator.update(dt, rig, self.mode.as_str(), &motion);
    }

    pub(crate) fn pointer(&mut self, event: PointerEvent, origin: Option<Vec2>, rig: &Rig) {
        let global = |position| origin.map(|origin| origin + position * rig.scale);
        match event {
            PointerEvent::Leave { .. } => self.lose_pointer(),
            PointerEvent::Enter { position } => {
                self.pointer = global(position);
                if self.pointer.is_some() {
                    self.brain.wake_for_pointer();
                }
            }
            PointerEvent::Motion { position, .. } => {
                if self.press.is_none() {
                    self.pointer = global(position);
                }
            }
            PointerEvent::Button {
                position,
                button: LEFT_BUTTON,
                pressed,
                ..
            } => {
                let Some(position_global) = global(position) else {
                    return;
                };
                if pressed {
                    self.pointer = Some(position_global);
                    self.press = Some(Press {
                        position: position_global,
                        offset: (Vec2::from_array(rig.origin) - position) * rig.scale,
                        started: Instant::now(),
                    });
                } else {
                    if let Some(press) = self.press.take() {
                        let elapsed = press.started.elapsed();
                        if self.pet.ground == Ground::Held {
                            self.pet.release(elapsed.as_secs_f64());
                            self.pet.vel = self
                                .pet
                                .vel
                                .clamp_length_max(self.pet.tuning.max_fall_speed);
                        } else if elapsed <= CLICK_TIME {
                            self.happy_until = Some(Instant::now() + HAPPY_TIME);
                            self.hop = true;
                        }
                    }
                }
            }
            PointerEvent::Button { .. } => {}
        }
    }

    pub(crate) fn press_started(&self) -> Option<Instant> {
        Some(self.press.as_ref()?.started)
    }

    pub(crate) fn drag_to(&mut self, position: Vec2, sampled: Instant) {
        let Some(press) = &self.press else { return };
        let Some(elapsed) = sampled.checked_duration_since(press.started) else {
            return;
        };
        self.pointer = Some(position);
        if self.pet.ground != Ground::Held && position.distance(press.position) >= DRAG_DISTANCE {
            self.pet.sample_held(press.position + press.offset, 0.0);
        }
        if self.pet.ground == Ground::Held {
            self.pet
                .sample_held(position + press.offset, elapsed.as_secs_f64());
        }
    }

    pub(crate) fn lose_pointer(&mut self) {
        self.pointer = None;
        self.press = None;
        if self.pet.ground == Ground::Held {
            self.pet.release(0.0);
            self.pet.vel = Vec2::ZERO;
        }
    }

    pub(crate) fn happy(&self, now: Instant) -> bool {
        self.happy_until.is_some_and(|until| now < until)
    }

    pub(crate) fn hitbox(&self, rig: &Rig) -> Rect {
        let [x, y, w, h] = rig.hitbox;
        let origin = Vec2::from_array(rig.origin);
        let x = if matches!(self.pet.facing, Facing::Left) {
            2.0 * origin.x - x - w
        } else {
            x
        };
        let squash = self.animator.pose().squash;
        let min = origin + (Vec2::new(x, y) - origin) * squash;
        Rect::new(min.x, min.y, w * squash.x, h * squash.y)
    }
}
