use std::{
    os::fd::AsFd,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use calloop::{
    generic::Generic,
    signals::{Signal, Signals},
    timer::{TimeoutAction, Timer},
    EventLoop, Interest, LoopHandle, Mode as PollMode, PostAction, RegistrationToken,
};
use glam::{Affine2, Vec2};
use tokotoko_core::{brain::Mode, config::Config, geom::Rect, rig::Rig};
use tokotoko_hyprland::{ipc::Ipc, overlay::Overlay};
use tokotoko_render::{read_rig, Atlas, Renderer};

use crate::{
    bubble::{Bubble, BAND, MIN_WIDTH},
    peers::Peers,
    scene::Scene,
};

#[path = "frame.rs"]
mod frame;
#[path = "world.rs"]
mod world;
use world::Pending;

const STEP: Duration = Duration::from_nanos(8_333_333);
const REST_DRAW: Duration = Duration::from_millis(100);
const RECONNECT: Duration = Duration::from_millis(250);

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
    mapped: Option<(u32, Vec2)>,
    overlay: Option<Overlay>,
    wayland_source: Option<RegistrationToken>,
    display_retry: Instant,
    ipc: Ipc,
    peers: Option<Peers>,
    event_source: Option<RegistrationToken>,
    pending: Option<Pending>,
    cursor_source: Option<(RegistrationToken, Instant)>,
    next_cursor: Instant,
    ipc_error: Option<anyhow::Error>,
    offline: bool,
    steps: u32,
    stop: bool,
}

pub(crate) fn run(config: Config, pet: &Path) -> Result<()> {
    let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM])?;
    let mut rig = read_rig(pet)?;
    rig.scale *= config.scale;
    let renderer = Renderer::new(&rig, Atlas::load(&rig, pet)?)?;
    let pet_width = renderer.pixmap().width();
    let logical_size = [
        pet_width.max(MIN_WIDTH),
        renderer.pixmap().height() + 2 * BAND,
    ];
    let padding = Vec2::new(((logical_size[0] - pet_width) / 2) as f32, BAND as f32);
    let draw_interval = Duration::from_secs_f64(1.0 / f64::from(config.fps_limit)).max(STEP);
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
        mapped: None,
        overlay: Some(Overlay::connect().context("connect to wayland")?),
        wayland_source: None,
        display_retry: Instant::now(),
        ipc: Ipc::connect()?,
        peers: Peers::new(),
        event_source: None,
        pending: None,
        cursor_source: None,
        next_cursor: Instant::now(),
        ipc_error: None,
        offline: false,
        steps: 0,
        stop: false,
    };

    let mut event_loop = EventLoop::<App>::try_new()?;
    let handle = event_loop.handle();
    handle.insert_source(signals, |_, _, app| app.stop = true)?;
    handle
        .insert_source(Timer::immediate(), |deadline, _, app| {
            let now = Instant::now();
            let interval = if app.quiet() { REST_DRAW } else { STEP };
            let late = now.saturating_duration_since(deadline).as_nanos() / interval.as_nanos();
            app.steps = late.min(7) as u32 + 1;
            let next = if late > 7 {
                now + interval
            } else {
                deadline + interval * app.steps
            };
            TimeoutAction::ToInstant(next)
        })
        .map_err(|error| error.error)?;
    app.watch_wayland(&handle)?;
    log::debug!("loaded {}", pet.display());

    let result = (|| {
        while !app.stop {
            let quiet = app.quiet();
            let draw = (app.overlay.is_some() && !quiet).then_some(app.next_draw);
            let poll = app
                .pending
                .is_none()
                .then(|| app.ipc.next_poll(app.poll_mode()));
            let wait = draw
                .into_iter()
                .chain(poll)
                .min()
                .map(|deadline| deadline.saturating_duration_since(Instant::now()));
            event_loop.dispatch(wait, &mut app)?;
            if !app.stop {
                app.pump(&handle)?;
            }
        }
        Ok(())
    })();
    let cleanup = app.overlay.as_mut().map(Overlay::hide).transpose();
    result.and(cleanup.map(|_| ()))
}

impl App {
    fn pump(&mut self, handle: &LoopHandle<'_, App>) -> Result<()> {
        if let Err(error) = self.refresh_world(handle) {
            self.lose_world(handle, error);
        }
        self.poll_cursor(handle);
        if let Some(peers) = &mut self.peers {
            let visible = self.mapped.is_some() && !self.scene.hidden();
            let now = Instant::now();
            if let Some(peer) = peers.sample(now, self.scene.presence(now), visible) {
                self.scene.peer = peer;
            }
        }
        if self.overlay.is_none()
            && self.scene.world.is_some()
            && Instant::now() >= self.display_retry
        {
            self.display_retry = Instant::now() + RECONNECT;
            if let Ok(overlay) = Overlay::connect() {
                self.overlay = Some(overlay);
                self.next_draw = Instant::now();
                self.drawn = None;
                self.hitbox = None;
                self.buffer_scale = 0;
                self.watch_wayland(handle)?;
                log::debug!("wayland reconnected");
            }
        }
        for _ in 0..std::mem::take(&mut self.steps) {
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
        let rest = hidden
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
        if self.overlay.is_some() && (now >= self.next_draw || scale_changed) {
            if now >= self.next_draw {
                self.next_draw += interval;
                if self.next_draw <= now {
                    self.next_draw = now + interval;
                }
            }
            if !hidden {
                self.draw(now)?;
            }
        }
        if let Err(error) = self.present() {
            if let Some(token) = self.wayland_source.take() {
                handle.remove(token);
            }
            self.lose_wayland(error);
        }
        Ok(())
    }

    fn quiet(&self) -> bool {
        self.scene.world.is_none()
            || self.scene.hidden()
            || (self.scene.mode == Mode::Sleep
                && self.scene.pet.vel == Vec2::ZERO
                && self.scene.press_started().is_none())
    }

    fn poll_mode(&self) -> Mode {
        if self.quiet() {
            Mode::Sleep
        } else {
            self.scene.mode
        }
    }

    fn output_scale(&self, id: u32) -> Option<u32> {
        let monitor = self.scene.world.as_ref()?.monitor_info(id)?;
        Some(
            self.overlay
                .as_ref()?
                .buffer_scale(&monitor.name, monitor.scale),
        )
    }

    fn watch_wayland(&mut self, handle: &LoopHandle<'_, App>) -> Result<()> {
        let overlay = self.overlay.as_ref().context("no wayland connection")?;
        let fd = overlay.as_fd().try_clone_to_owned()?;
        self.wayland_source = Some(handle.insert_source(
            Generic::new(fd, Interest::READ, PollMode::Level),
            |_, _, app| {
                let Some(overlay) = &mut app.overlay else {
                    return Ok(PostAction::Remove);
                };
                match overlay.dispatch() {
                    Ok(events) => {
                        let origin = overlay
                            .surface_origin()
                            .zip(app.mapped)
                            .map(|(local, (_, global))| local + global);
                        for event in events {
                            app.scene.pointer(event, origin, &app.rig, app.padding);
                        }
                        Ok(PostAction::Continue)
                    }
                    Err(error) => {
                        app.wayland_source = None;
                        app.lose_wayland(error);
                        Ok(PostAction::Remove)
                    }
                }
            },
        )?);
        Ok(())
    }

    fn lose_wayland(&mut self, error: anyhow::Error) {
        log::warn!("wayland disconnected: {error:#}");
        self.overlay = None;
        self.scene.lose_pointer();
        self.mapped = None;
        self.target = None;
        self.display_retry = Instant::now() + RECONNECT;
    }
}
