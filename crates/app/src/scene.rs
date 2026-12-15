use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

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

use crate::{
    peers::Peer,
    reactions::{Cue, Shake},
    social::{self, Activity, Social},
};

const LEFT_BUTTON: u32 = 0x110;
const RIGHT_BUTTON: u32 = 0x111;
const DRAG_DISTANCE: f32 = 4.0;
const CLICK_TIME: Duration = Duration::from_millis(300);

pub(crate) struct Scene {
    pub pet: Pet,
    pub mode: Mode,
    pub animator: Animator,
    pub world: Option<World>,
    pub peer: Option<Peer>,
    social: Social,
    pub reach: Vec2,
    ledges: Vec<Ledge>,
    brain: Brain,
    events: Vec<PetEvent>,
    pointer: Option<Vec2>,
    press: Option<Press>,
    speech: Option<(Cue, Instant, &'static str)>,
    speech_turn: usize,
    last_quip: Option<Instant>,
    last_greet: Option<Instant>,
    last_lookout: Option<Instant>,
    shake: Shake,
    hop: Option<(f32, Instant)>,
    airborne_from: Option<f32>,
    flip: Option<(Instant, f32)>,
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
            peer: None,
            social: Social::default(),
            reach: Vec2::new(rig.hitbox[2] * 0.30, (rig.origin[1] - rig.hitbox[1]) * 0.46)
                * rig.scale,
            ledges: Vec::new(),
            brain,
            events: Vec::new(),
            pointer: None,
            press: None,
            speech: None,
            speech_turn: 0,
            last_quip: None,
            last_greet: None,
            last_lookout: None,
            shake: Shake::default(),
            hop: None,
            airborne_from: None,
            flip: None,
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
                        self.shake = Shake::default();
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
        if let Ground::Ledge {
            surface: Some(id), ..
        } = self.pet.ground
        {
            let now = Instant::now();
            if let Some(window) = world.surfaces.iter().find(|window| window.id == id) {
                let position = Vec2::new(window.rect.x, window.rect.y);
                let previous = previous_world
                    .as_ref()
                    .and_then(|world| world.surfaces.iter().find(|window| window.id == id))
                    .map(|window| Vec2::new(window.rect.x, window.rect.y));
                if self.mode == Mode::Sleep
                    && previous.is_some_and(|point| position.distance_squared(point) >= 36.0)
                {
                    self.brain.wake();
                }
                if self.shake.observe(id, position, previous, now)
                    && self.cue(now) != Some(Cue::Shake)
                {
                    self.say(Cue::Shake, now);
                    self.brain.wake();
                }
            } else if self.cue(now) != Some(Cue::LostPerch) {
                self.say(Cue::LostPerch, now);
            }
        } else {
            self.shake = Shake::default();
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
        let now = Instant::now();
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
            let mut x = (ledge.x0 + ledge.x1) * 0.5;
            if let Some(peer) = self.peer {
                let space = ((self.reach.x + peer.reach.x) / 0.6 + 8.0).max(56.0);
                if (peer.pos.x - x).abs() < space && (peer.pos.y - ledge.y).abs() < 6.0 {
                    let left = (peer.pos.x - space).clamp(ledge.x0, ledge.x1);
                    let right = (peer.pos.x + space).clamp(ledge.x0, ledge.x1);
                    x = if peer.pos.x - left >= right - peer.pos.x {
                        left
                    } else {
                        right
                    };
                }
            }
            self.pet.pos = Vec2::new(x, ledge.y);
            self.pet.vel = Vec2::ZERO;
            self.pet.ground = Ground::Ledge {
                surface: ledge.surface,
                rel_x: x - ledge.origin_x,
            };
            self.placed = true;
        }

        let presence = self.presence(now);
        let peer = self.peer.filter(|peer| {
            let space = ((presence.reach.x + peer.reach.x) / 0.6 + 2.0).max(28.0);
            presence.perch.is_some()
                && presence.perch == peer.perch
                && (space..=105.0).contains(&(peer.pos.x - self.pet.pos.x).abs())
                && (peer.pos.y - self.pet.pos.y).abs() <= 6.0
        });
        self.social.update(social::clock(), presence.id, peer);
        let partner =
            peer.filter(|peer| self.social.plan.is_some_and(|plan| plan.partner == peer.id));
        let (mut intent, mode) = if let Some(peer) = partner {
            self.brain.wake();
            self.pet.facing = if peer.pos.x < self.pet.pos.x {
                Facing::Left
            } else {
                Facing::Right
            };
            (Intent::default(), Mode::Idle)
        } else {
            self.brain
                .decide(dt, &mut self.pet, &self.ledges, self.pointer, &self.events)
        };
        if self.press.is_some() || self.hop.is_some() || self.cue(now) == Some(Cue::Shake) {
            intent = Intent::default();
        }
        let hop = self.hop.filter(|&(_, ready)| now >= ready);
        if let Some((height, _)) = hop {
            self.hop = None;
            self.airborne_from = Some(self.pet.pos.y);
            let up = (2.0 * self.pet.tuning.gravity * height).sqrt();
            if self.cue(now) == Some(Cue::Trick) {
                self.flip = Some((now, (1.65 * up / self.pet.tuning.gravity).clamp(0.12, 0.7)));
            }
            if self.pet.ground == Ground::Air {
                self.pet.vel.y = -up;
            } else {
                intent.jump = Some(Vec2::new(0.0, -up));
            }
        } else if mode == Mode::Play && intent.jump.is_some() {
            self.airborne_from = Some(self.pet.pos.y);
        }
        let was_grounded = matches!(self.pet.ground, Ground::Ledge { .. });
        let stepped_off = was_grounded && hop.is_none() && intent.jump.is_none();
        let world = self.world.as_ref().expect("world during step");
        self.events = self.pet.step(dt, &self.ledges, &world.outputs, intent);
        if self.pet.ground != Ground::Air
            || self
                .airborne_from
                .is_some_and(|start| self.pet.pos.y > start + 12.0)
        {
            self.airborne_from = None;
            self.flip = None;
        } else if self
            .airborne_from
            .is_some_and(|start| start - self.pet.pos.y >= 4.0)
        {
            if matches!(self.cue(now), Some(Cue::Pat | Cue::Trick)) {
                self.say(Cue::Whee, now);
            } else if mode == Mode::Play {
                self.quip(Cue::Whee, now);
            }
        }
        let airtime = self.airborne_from.is_some();
        let impact = self
            .events
            .iter()
            .find_map(|event| match event {
                PetEvent::Landed { impact } => Some(*impact),
                _ => None,
            })
            .unwrap_or(0.0);
        if stepped_off && self.pet.ground == Ground::Air && self.cue(now) != Some(Cue::LostPerch) {
            self.say(Cue::Fall, now);
        } else if impact >= 180.0
            && self.speech.is_none_or(|(cue, started, _)| {
                !matches!(
                    cue,
                    Cue::LostPerch | Cue::Fall | Cue::Whee | Cue::Trick | Cue::Toss
                ) || now - started >= Duration::from_millis(450)
            })
        {
            self.say(Cue::Land, now);
        }

        let next_mode = match self.pet.ground {
            Ground::Held => Mode::Held,
            Ground::Air if airtime => Mode::Play,
            Ground::Air if !matches!(mode, Mode::Startled | Mode::Play) => Mode::Fall,
            _ => mode,
        };
        if next_mode != self.mode {
            log::debug!("mode {}", next_mode.as_str());
            self.mode = next_mode;
            match next_mode {
                Mode::Groom => self.quip(Cue::Groom, now),
                Mode::Lookout
                    if self.press.is_none()
                        && !matches!(self.cue(now), Some(Cue::Shake | Cue::LostPerch)) =>
                {
                    if self
                        .last_lookout
                        .is_none_or(|last| now - last >= Duration::from_secs(6))
                    {
                        self.last_lookout = Some(now);
                        self.say(Cue::Lookout, now);
                    }
                }
                Mode::Commit if self.cue(now) == Some(Cue::Lookout) => self.say(Cue::JumpYes, now),
                Mode::BackOff if matches!(self.cue(now), Some(Cue::Lookout | Cue::JumpYes)) => {
                    self.say(Cue::JumpNo, now)
                }
                _ => {}
            }
        }
        let motion = Kinematics {
            velocity: self.pet.vel,
            vertical_acceleration: if self.pet.ground == Ground::Air {
                self.pet.tuning.gravity
            } else {
                0.0
            },
            landing_speed: impact,
            pointer_from_feet: self.pointer.map(|pointer| pointer - self.pet.pos),
            facing_left: matches!(self.pet.facing, Facing::Left),
            experimental_humanoid: experimental_humanoid && rig.humanoid.is_some(),
        };
        let company = self.company(now).map(|(activity, _, _, _)| activity);
        let pose = match (self.pet.ground, self.cue(now), company) {
            (Ground::Ledge { .. }, _, _) if self.hop.is_some() => "landing",
            (Ground::Ledge { .. }, Some(Cue::Shake), _) => "startled",
            (_, _, Some(Activity::Sit)) => "sit",
            (_, _, Some(Activity::Flower)) => "greet",
            (_, _, Some(Activity::Dance)) => "play",
            (Ground::Ledge { .. }, Some(Cue::Greet), _)
                if matches!(self.mode, Mode::Idle | Mode::Curious | Mode::Sit) =>
            {
                "greet"
            }
            _ => self.mode.as_str(),
        };
        self.animator.update(dt, rig, pose, &motion);
    }

    pub(crate) fn pointer(
        &mut self,
        event: PointerEvent,
        origin: Option<Vec2>,
        rig: &Rig,
        padding: Vec2,
    ) {
        let global = |position| origin.map(|origin| origin + position * rig.scale);
        match event {
            PointerEvent::Leave { .. } => self.lose_pointer(),
            PointerEvent::Enter { position } => {
                self.pointer = global(position);
                if self.pointer.is_some() {
                    self.brain.wake();
                    let now = Instant::now();
                    if self.social.plan.is_none()
                        && self.cue(now).is_none()
                        && self
                            .last_greet
                            .is_none_or(|last| now - last >= Duration::from_secs(6))
                    {
                        self.last_greet = Some(now);
                        self.say(Cue::Greet, now);
                    }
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
                    self.hop = None;
                    self.airborne_from = None;
                    self.flip = None;
                    self.pointer = Some(position_global);
                    self.press = Some(Press {
                        position: position_global,
                        offset: (Vec2::from_array(rig.origin) - position) * rig.scale + padding,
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
                            if self.pet.vel.length_squared() >= 80.0 * 80.0 {
                                self.say(Cue::Toss, Instant::now());
                            }
                        } else if elapsed <= CLICK_TIME {
                            let now = Instant::now();
                            self.say(Cue::Pat, now);
                            self.hop = Some((12.0, now + Duration::from_millis(150)));
                        }
                    }
                }
            }
            PointerEvent::Button {
                button: RIGHT_BUTTON,
                pressed: true,
                ..
            } if self.press.is_none() && matches!(self.pet.ground, Ground::Ledge { .. }) => {
                self.brain.wake();
                let now = Instant::now();
                self.say(Cue::Trick, now);
                self.hop = Some((34.0, now + Duration::from_millis(180)));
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
        let grabbed =
            self.pet.ground != Ground::Held && position.distance(press.position) >= DRAG_DISTANCE;
        if grabbed {
            self.pet.sample_held(press.position + press.offset, 0.0);
        }
        if self.pet.ground == Ground::Held {
            self.pet
                .sample_held(position + press.offset, elapsed.as_secs_f64());
        }
        if grabbed {
            self.say(Cue::Held, sampled);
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

    fn say(&mut self, cue: Cue, now: Instant) {
        let line = cue.text(self.speech_turn);
        self.speech_turn = self.speech_turn.wrapping_add(1);
        self.speech = Some((cue, now, line));
        log::debug!("said {line}");
    }

    fn quip(&mut self, cue: Cue, now: Instant) {
        if self.cue(now).is_none()
            && self
                .last_quip
                .is_none_or(|last| now - last >= Duration::from_secs(7))
        {
            self.last_quip = Some(now);
            self.say(cue, now);
        }
    }

    pub(crate) fn cue(&self, now: Instant) -> Option<Cue> {
        self.own_speech(now).map(|(cue, _)| cue)
    }

    fn own_speech(&self, now: Instant) -> Option<(Cue, &'static str)> {
        let (cue, started, line) = self.speech?;
        (now.saturating_duration_since(started).as_secs_f32() < cue.seconds())
            .then_some((cue, line))
    }

    pub(crate) fn speech(&self, now: Instant) -> Option<(&'static str, &'static [&'static str])> {
        self.own_speech(now)
            .map(|(cue, text)| (text, cue.variants()))
            .or_else(|| {
                let (activity, leading, elapsed, _) = self.company(now)?;
                Some((activity.line(leading, elapsed)?, &["happy"][..]))
            })
    }

    pub(crate) fn presence(&self, now: Instant) -> Peer {
        let id = std::process::id();
        let perch = (|| {
            let Ground::Ledge { surface, .. } = self.pet.ground else {
                return None;
            };
            if self.press.is_some()
                || self.hop.is_some()
                || self.own_speech(now).is_some()
                || matches!(
                    self.mode,
                    Mode::Lookout | Mode::Commit | Mode::BackOff | Mode::Landing
                )
            {
                return None;
            }
            let world = self.world.as_ref()?;
            let output = self.output(world)?;
            let monitor = world.monitor_info(output.id)?;
            if monitor.fullscreen {
                return None;
            }
            let mut hasher = DefaultHasher::new();
            (output.id, &monitor.workspace, surface).hash(&mut hasher);
            Some(hasher.finish())
        })();
        Peer {
            id,
            pos: self.pet.pos,
            reach: self.reach,
            perch,
            plan: self.social.plan.filter(|_| perch.is_some()),
        }
    }

    pub(crate) fn company(&self, now: Instant) -> Option<(Activity, bool, u64, Peer)> {
        if !self.social.started {
            return None;
        }
        let plan = self.social.plan?;
        let peer = self.peer?;
        let presence = self.presence(now);
        if peer.id != plan.partner || presence.perch.is_none() || presence.perch != peer.perch {
            return None;
        }
        let elapsed = social::clock().saturating_sub(plan.start);
        Some((plan.activity, presence.id < peer.id, elapsed, peer))
    }

    pub(crate) fn flip_angle(&self, now: Instant) -> Option<f32> {
        let (start, seconds) = self.flip?;
        let progress = now.saturating_duration_since(start).as_secs_f32() / seconds;
        (progress < 1.0).then_some(progress * std::f32::consts::TAU)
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
