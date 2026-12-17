use std::{
    os::fd::AsFd,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use calloop::{
    generic::Generic,
    signals::{Signal, Signals},
    EventLoop, Interest, LoopHandle, Mode as PollMode, PostAction, RegistrationToken,
};
use glam::Vec2;
use tokotoko_core::{brain::Mode, geom::Rect};
use tokotoko_hyprland::ipc::{self, Ipc, COMMAND_TIMEOUT};
use tokotoko_wayland::overlay::Overlay;

use super::{Backend, BackendEvent, Display, Frame, Origin, Pointer, World};

#[path = "hyprland_ipc.rs"]
mod ipc_sources;
use ipc_sources::Pending;

const RECONNECT: Duration = Duration::from_millis(250);

pub(super) struct Hyprland {
    event_loop: EventLoop<'static, HyprlandState>,
    state: HyprlandState,
}

struct HyprlandState {
    overlay: Option<Overlay>,
    ipc: Ipc,
    ignore_classes: Vec<String>,
    events: Vec<BackendEvent>,
    has_world: bool,
    mapped: Option<(u32, Vec2)>,
    visible: bool,
    wayland_source: Option<RegistrationToken>,
    display_retry: Instant,
    event_source: Option<RegistrationToken>,
    pending: Option<Pending>,
    cursor_source: Option<(RegistrationToken, Instant)>,
    next_cursor: Instant,
    ipc_error: Option<anyhow::Error>,
    offline: bool,
    mode: Mode,
    pressed: bool,
}

impl Hyprland {
    pub(super) fn connect(ignore_classes: Vec<String>) -> Result<Self> {
        let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM])?;
        let event_loop = EventLoop::try_new()?;
        let handle = event_loop.handle();
        handle.insert_source(signals, |_, _, state: &mut HyprlandState| {
            state.events.push(BackendEvent::Quit);
        })?;
        let mut state = HyprlandState {
            overlay: Some(Overlay::connect().context("connect to wayland")?),
            ipc: Ipc::connect()?,
            ignore_classes,
            events: Vec::new(),
            has_world: false,
            mapped: None,
            visible: false,
            wayland_source: None,
            display_retry: Instant::now(),
            event_source: None,
            pending: None,
            cursor_source: None,
            next_cursor: Instant::now(),
            ipc_error: None,
            offline: false,
            mode: Mode::Sleep,
            pressed: false,
        };
        state.watch_wayland(&handle)?;
        Ok(Self { event_loop, state })
    }
}

impl Backend for Hyprland {
    fn poll(&mut self, timeout: Duration) -> Result<Vec<BackendEvent>> {
        let state = &mut self.state;
        let now = Instant::now();
        let next_world = state.pending.as_ref().map_or_else(
            || state.ipc.next_poll(state.mode),
            |pending| pending.since + COMMAND_TIMEOUT,
        );
        let mut wait = timeout.min(next_world.saturating_duration_since(now));
        if state.has_world && state.overlay.is_none() {
            wait = wait.min(state.display_retry.saturating_duration_since(now));
        }
        if !state.events.is_empty() {
            wait = Duration::ZERO;
        }
        self.event_loop.dispatch(wait, state)?;
        if state
            .events
            .iter()
            .any(|event| matches!(event, BackendEvent::Quit))
        {
            return Ok(std::mem::take(&mut state.events));
        }
        let handle = self.event_loop.handle();
        if let Err(error) = state.refresh_world(&handle) {
            state.lose_world(&handle, error);
        }
        state.poll_cursor(&handle);
        if state.overlay.is_none() && state.has_world && Instant::now() >= state.display_retry {
            state.display_retry = Instant::now() + RECONNECT;
            if let Ok(overlay) = Overlay::connect() {
                state.overlay = Some(overlay);
                state.watch_wayland(&handle)?;
                state.events.push(BackendEvent::Reload);
                log::debug!("wayland reconnected");
            }
        }
        Ok(std::mem::take(&mut state.events))
    }

    fn present(
        &mut self,
        frame: Option<Frame<'_>>,
        origin: Origin<'_>,
        hitbox: Rect,
    ) -> Result<()> {
        let state = &mut self.state;
        let Some(overlay) = state.overlay.as_mut().filter(|_| state.visible) else {
            return Ok(());
        };
        if let Some(frame) = frame {
            overlay.set_frame(frame.pixmap, hitbox, frame.canvas_scale, frame.logical_size)?;
        }
        if let Some(output) = overlay.output_named(&origin.display.name) {
            match overlay.present(origin.global - origin.output_origin, &output) {
                Ok(()) => state.mapped = Some((origin.display.id, origin.output_origin)),
                Err(error) => {
                    if let Some(token) = state.wayland_source.take() {
                        self.event_loop.handle().remove(token);
                    }
                    state.lose_wayland(error);
                }
            }
        }
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> Result<()> {
        self.state.visible = visible;
        if !visible {
            self.state.mapped = None;
            if let Some(overlay) = &mut self.state.overlay {
                if overlay.surface_origin().is_some() {
                    if let Err(error) = overlay.hide() {
                        if let Some(token) = self.state.wayland_source.take() {
                            self.event_loop.handle().remove(token);
                        }
                        self.state.lose_wayland(error);
                    }
                }
            }
        }
        Ok(())
    }

    fn set_activity(&mut self, mode: Mode, pressed: bool) {
        self.state.mode = mode;
        self.state.pressed = pressed;
    }

    fn mapped_output(&self) -> Option<u32> {
        self.state.mapped.map(|(id, _)| id)
    }

    fn buffer_scale(&self, display: &Display) -> Option<u32> {
        Some(
            self.state
                .overlay
                .as_ref()?
                .buffer_scale(&display.name, display.scale),
        )
    }

    fn can_present(&self) -> bool {
        self.state.overlay.is_some()
    }
}

impl HyprlandState {
    fn watch_wayland(&mut self, handle: &LoopHandle<'_, Self>) -> Result<()> {
        let overlay = self.overlay.as_ref().context("no wayland connection")?;
        let fd = overlay.as_fd().try_clone_to_owned()?;
        self.wayland_source =
            Some(handle.insert_source(
                Generic::new(fd, Interest::READ, PollMode::Level),
                |_, _, state| {
                    let Some(overlay) = &mut state.overlay else {
                        return Ok(PostAction::Remove);
                    };
                    match overlay.dispatch() {
                        Ok(events) => {
                            let origin = overlay
                                .surface_origin()
                                .zip(state.mapped)
                                .map(|(local, (_, global))| local + global);
                            state.events.extend(events.into_iter().map(|event| {
                                BackendEvent::Pointer(Pointer::Surface(event, origin))
                            }));
                            Ok(PostAction::Continue)
                        }
                        Err(error) => {
                            state.wayland_source = None;
                            state.lose_wayland(error);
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
        self.mapped = None;
        self.display_retry = Instant::now() + RECONNECT;
        self.events.push(BackendEvent::Reload);
    }
}

impl From<ipc::World> for World {
    fn from(world: ipc::World) -> Self {
        let displays = world
            .outputs
            .iter()
            .filter_map(|output| {
                let info = world.monitor_info(output.id)?;
                Some(Display {
                    id: output.id,
                    name: info.name.clone(),
                    scale: info.scale,
                    fullscreen: info.fullscreen,
                    workspace: info.workspace.clone(),
                })
            })
            .collect();
        Self {
            outputs: world.outputs,
            surfaces: world.surfaces,
            displays,
        }
    }
}

pub(super) fn list(ignore_classes: &[String]) -> Result<Option<World>> {
    Ok(Ipc::connect()?
        .poll(Mode::Idle, ignore_classes)?
        .map(World::from))
}
ccc