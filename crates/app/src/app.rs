use std::{
    path::Path,
    time::{Duration, Instant},
};

use anyhow::Result;
use glam::{Affine2, Vec2};
use tokotoko_core::{brain::Mode, config::Config, geom::Rect, rig::Rig};
use tokotoko_render::{read_rig, Atlas, Renderer};

use crate::{
    backend::{Backend, BackendEvent, Kind, Pointer},
    bubble::{Bubble, BAND, MIN_WIDTH},
    peers::Peers,
    scene::Scene,
};

#[path = "frame.rs"]
mod frame;

const STEP: Duration = Duration::from_nanos(8_333_333);
const REST_DRAW: Duration = Duration::from_millis(100);

struct App {
    config: Config,
    rig: Rig,
    scene: Scene,
    renderer: Renderer,
    drawn: Option<Vec<(String, Option<String>, Affine2)>>,
    bubble: Option<Bubble>,
    flower: Option<Vec2>,
    hitbox: Option<Rect>,
    logical_size: [u32; 2],
    padding: Vec2,
    buffer_scale: u32,
    next_draw: Instant,
    draw_interval: Duration,
    active_interval: Duration,
    target: Option<(u32, Vec2)>,
    backend: Box<dyn Backend>,
    peers: Option<Peers>,
    paused: bool,
}

fn load_pet(config: &Config, pet: &Path) -> Result<(Rig, Renderer, [u32; 2], Vec2)> {
    let mut rig = read_rig(pet)?;
    rig.scale *= config.scale;
    let renderer = Renderer::new(&rig, Atlas::load(&rig, pet)?)?;
    let pet_width = renderer.pixmap().width();
    let logical_size = [
        pet_width.max(MIN_WIDTH),
        renderer.pixmap().height() + 2 * BAND,
    ];
    let padding = Vec2::new(((logical_size[0] - pet_width) / 2) as f32, BAND as f32);
    Ok((rig, renderer, logical_size, padding))
}

pub(crate) fn run(config: Config, pet: &Path, kind: Kind) -> Result<()> {
    let (rig, renderer, logical_size, padding) = load_pet(&config, pet)?;
    let draw_interval = Duration::from_secs_f64(1.0 / f64::from(config.fps_limit)).max(STEP);
    let backend = kind.connect(config.ignore_window_classes.clone())?;
    let mut app = App {
        scene: Scene::new(&config, &rig),
        renderer,
        rig,
        config,
        drawn: None,
        bubble: None,
        flower: None,
        hitbox: None,
        logical_size,
        padding,
        buffer_scale: 0,
        next_draw: Instant::now(),
        draw_interval,
        active_interval: draw_interval,
        target: None,
        backend,
        peers: Peers::new(),
        paused: false,
    };
    let mut next_step = Instant::now();
    log::debug!("loaded {}", pet.display());

    let result = (|| loop {
        let quiet = app.quiet();
        let mut deadline = next_step;
        if app.backend.can_present() && !quiet {
            deadline = deadline.min(app.next_draw);
        }
        let mode = if quiet { Mode::Sleep } else { app.scene.mode };
        app.backend
            .set_activity(mode, app.scene.press_started().is_some());
        let events = app
            .backend
            .poll(deadline.saturating_duration_since(Instant::now()))?;
        if events
            .iter()
            .any(|event| matches!(event, BackendEvent::Quit))
        {
            return Ok(());
        }
        for event in events {
            match event {
                BackendEvent::World(Some(world)) => app.scene.set_world(world, app.config.floor),
                BackendEvent::World(None) => {
                    app.scene.world = None;
                    app.scene.lose_pointer();
                    app.target = None;
                }
                BackendEvent::Pointer(Pointer::Surface(event, origin)) => {
                    if !app.paused {
                        app.scene.pointer(event, origin, &app.rig, app.padding);
                    }
                }
                BackendEvent::Pointer(Pointer::Drag(position, time)) => {
                    if !app.paused {
                        app.scene.drag_to(position, time);
                    }
                }
                #[cfg(target_os = "linux")]
                BackendEvent::Reload => {
                    app.next_draw = Instant::now();
                    app.drawn = None;
                    app.hitbox = None;
                    app.buffer_scale = 0;
                    app.target = None;
                    app.scene.lose_pointer();
                }
                #[cfg(target_os = "macos")]
                BackendEvent::Pause(paused) => {
                    app.paused = paused;
                    app.scene.lose_pointer();
                    next_step = Instant::now();
                }
                #[cfg(target_os = "macos")]
                BackendEvent::PickPet(path) => {
                    if let Err(error) = app.pick_pet(&path) {
                        log::warn!("load pet: {error:#}");
                    }
                    next_step = Instant::now();
                }
                BackendEvent::Quit => return Ok(()),
            }
        }

        let now = Instant::now();
        let mut steps = 0;
        if now >= next_step {
            let interval = if app.quiet() { REST_DRAW } else { STEP };
            let late = now.duration_since(next_step).as_nanos() / interval.as_nanos();
            steps = late.min(7) as u32 + 1;
            next_step = if late > 7 {
                now + interval
            } else {
                next_step + interval * steps
            };
        }
        app.pump(if app.paused { 0 } else { steps })?;
    })();
    let cleanup = app.backend.set_visible(false);
    result.and(cleanup)
}

impl App {
    #[cfg(target_os = "macos")]
    fn pick_pet(&mut self, path: &Path) -> Result<()> {
        let (rig, renderer, logical_size, padding) = load_pet(&self.config, path)?;
        self.scene.lose_pointer();
        let old = std::mem::replace(&mut self.scene, Scene::new(&self.config, &rig));
        self.scene.pet = old.pet;
        self.scene.placed = old.placed;
        if let Some(world) = old.world {
            self.scene.set_world(world, self.config.floor);
        }
        self.rig = rig;
        self.renderer = renderer;
        self.logical_size = logical_size;
        self.padding = padding;
        self.drawn = None;
        self.hitbox = None;
        self.bubble = None;
        self.flower = None;
        self.buffer_scale = 0;
        self.next_draw = Instant::now();
        log::debug!("loaded {}", path.display());
        Ok(())
    }

    fn pump(&mut self, steps: u32) -> Result<()> {
        if let Some(peers) = &mut self.peers {
            let visible = self.backend.mapped_output().is_some() && !self.scene.hidden();
            let now = Instant::now();
            if let Some(peer) = peers.sample(now, self.scene.presence(now), visible) {
                self.scene.peer = peer;
            }
        }
        for _ in 0..steps {
            let interval = if self.quiet() { REST_DRAW } else { STEP };
            self.scene.step(
                interval.as_secs_f32(),
                &self.rig,
                self.config.experimental_humanoid,
            );
        }

        let now = Instant::now();
        let corner =
            self.scene.pet.pos - Vec2::from_array(self.rig.origin) * self.rig.scale - self.padding;
        let carried = self.target.is_some_and(|(_, previous)| previous != corner);
        let hidden = self.scene.hidden();
        if hidden {
            self.target = None;
        }
        let rest = self.paused
            || hidden
            || (matches!(self.scene.mode, Mode::Sleep | Mode::Sit)
                && self.scene.pet.vel == Vec2::ZERO
                && !carried);
        let interval = if rest {
            REST_DRAW.max(self.draw_interval)
        } else {
            self.draw_interval
        };
        if interval != self.active_interval {
            self.next_draw = self
                .next_draw
                .checked_sub(self.active_interval)
                .unwrap_or(now)
                + interval;
            self.active_interval = interval;
        }
        let scale_changed = self.target.is_some_and(|(id, _)| {
            self.output_scale(id)
                .is_some_and(|scale| scale != self.buffer_scale)
        });
        let mut changed = false;
        if self.backend.can_present() && (now >= self.next_draw || scale_changed) {
            if now >= self.next_draw {
                self.next_draw += interval;
                if self.next_draw <= now {
                    self.next_draw = now + interval;
                }
            }
            if !hidden {
                changed = self.draw(now)?;
            }
        }
        self.present(changed)
    }

    fn quiet(&self) -> bool {
        self.paused
            || self.scene.world.is_none()
            || self.scene.hidden()
            || (self.scene.mode == Mode::Sleep
                && self.scene.pet.vel == Vec2::ZERO
                && self.scene.press_started().is_none())
    }

    fn output_scale(&self, id: u32) -> Option<u32> {
        let display = self.scene.world.as_ref()?.monitor_info(id)?;
        self.backend.buffer_scale(display)
    }
}
