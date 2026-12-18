use std::{
    os::fd::AsFd,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use calloop::{
    channel,
    generic::Generic,
    signals::{Signal, Signals},
    EventLoop, Interest, Mode as PollMode, PostAction,
};
use glam::Vec2;
use tokotoko_core::{brain::Mode, geom::Rect, pointer::PointerEvent};
use tokotoko_kde::Service;
use tokotoko_wayland::overlay::Overlay;

use super::{Backend, BackendEvent, Display, Frame, Origin, Pointer, World};

pub(super) struct Kde {
    event_loop: EventLoop<'static, State>,
    state: State,
    _service: Service,
}

struct State {
    overlay: Overlay,
    events: Vec<BackendEvent>,
    mapped: Option<(u32, Vec2)>,
    canvas_scale: f32,
    visible: bool,
}

impl Kde {
    pub(super) fn connect(ignore_classes: Vec<String>) -> Result<Self> {
        let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM])?;
        let overlay = Overlay::connect().context("connect to wayland")?;
        let event_loop = EventLoop::try_new()?;
        let handle = event_loop.handle();
        handle.insert_source(signals, |_, _, state: &mut State| {
            state.events.push(BackendEvent::Quit);
        })?;
        let fd = overlay.as_fd().try_clone_to_owned()?;
        handle.insert_source(
            Generic::new(fd, Interest::READ, PollMode::Level),
            |_, _, state: &mut State| {
                let events = state.overlay.dispatch().map_err(std::io::Error::other)?;
                let origin = state
                    .overlay
                    .surface_origin()
                    .zip(state.mapped)
                    .map(|(local, (_, output))| local + output);
                for event in events {
                    let drag = match event {
                        PointerEvent::Motion { position, .. } => {
                            origin.map(|origin| origin + position * state.canvas_scale)
                        }
                        _ => None,
                    };
                    state
                        .events
                        .push(BackendEvent::Pointer(Pointer::Surface(event, origin)));
                    if let Some(position) = drag {
                        state.events.push(BackendEvent::Pointer(Pointer::Drag(
                            position,
                            Instant::now(),
                        )));
                    }
                }
                Ok(PostAction::Continue)
            },
        )?;
        let (service, updates) = Service::start(ignore_classes)?;
        handle
            .insert_source(updates, |event, _, state: &mut State| {
                if let channel::Event::Msg(world) = event {
                    state.events.push(BackendEvent::World(Some(world.into())));
                }
            })
            .map_err(|error| error.error)?;
        Ok(Self {
            event_loop,
            state: State {
                overlay,
                events: Vec::new(),
                mapped: None,
                canvas_scale: 1.0,
                visible: false,
            },
            _service: service,
        })
    }
}

impl Backend for Kde {
    fn poll(&mut self, timeout: Duration) -> Result<Vec<BackendEvent>> {
        self.event_loop.dispatch(timeout, &mut self.state)?;
        Ok(std::mem::take(&mut self.state.events))
    }

    fn present(
        &mut self,
        frame: Option<Frame<'_>>,
        origin: Origin<'_>,
        hitbox: Rect,
    ) -> Result<()> {
        let state = &mut self.state;
        if !state.visible {
            return Ok(());
        }
        if let Some(frame) = frame {
            state.canvas_scale = frame.canvas_scale;
            state.overlay.set_frame(
                frame.pixmap,
                hitbox,
                frame.canvas_scale,
                frame.logical_size,
            )?;
        }
        if let Some(output) = state.overlay.output_named(&origin.display.name) {
            state
                .overlay
                .present(origin.global - origin.output_origin, &output)?;
            state.mapped = Some((origin.display.id, origin.output_origin));
        } else if state.mapped.take().is_some() {
            state.overlay.hide()?;
        }
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> Result<()> {
        self.state.visible = visible;
        if !visible {
            self.state.mapped = None;
            if self.state.overlay.surface_origin().is_some() {
                self.state.overlay.hide()?;
            }
        }
        Ok(())
    }

    fn set_activity(&mut self, _: Mode, _: bool) {}

    fn mapped_output(&self) -> Option<u32> {
        self.state.mapped.map(|(id, _)| id)
    }

    fn buffer_scale(&self, display: &Display) -> Option<u32> {
        Some(
            self.state
                .overlay
                .buffer_scale(&display.name, display.scale),
        )
    }

    fn can_present(&self) -> bool {
        true
    }
}

impl From<tokotoko_kde::World> for World {
    fn from(world: tokotoko_kde::World) -> Self {
        let displays = world
            .displays
            .into_iter()
            .map(|display| Display {
                id: display.id,
                name: display.name,
                scale: display.scale,
                fullscreen: display.fullscreen,
                workspace: world.desktop.clone(),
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
    let (_service, updates) = Service::start(ignore_classes.to_vec())?;
    let mut event_loop = EventLoop::try_new()?;
    event_loop
        .handle()
        .insert_source(updates, |event, _, world: &mut Option<World>| {
            if let channel::Event::Msg(snapshot) = event {
                *world = Some(snapshot.into());
            }
        })
        .map_err(|error| error.error)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut world = None;
    while world.is_none() && Instant::now() < deadline {
        event_loop.dispatch(
            deadline.saturating_duration_since(Instant::now()),
            &mut world,
        )?;
    }
    Ok(world)
}
