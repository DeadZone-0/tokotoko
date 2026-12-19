use std::time::{Duration, Instant};

use anyhow::Result;
use tokotoko_core::{
    brain::Mode,
    geom::{Rect, Surface},
};
use tokotoko_macos::{Event, Overlay, Snapshot};

use super::{Backend, BackendEvent, Display, Frame, Origin, Pointer, World};

const AWAKE_POLL: Duration = Duration::from_nanos(33_333_333);
const ASLEEP_POLL: Duration = Duration::from_millis(250);

pub(super) struct Macos {
    overlay: Overlay,
    mapped: Option<u32>,
    visible: bool,
    mode: Mode,
    next_poll: Instant,
    last_surfaces: Vec<Surface>,
}

impl Macos {
    pub(super) fn connect() -> Result<Self> {
        Ok(Self {
            overlay: Overlay::connect()?,
            mapped: None,
            visible: false,
            mode: Mode::Sleep,
            next_poll: Instant::now(),
            last_surfaces: Vec::new(),
        })
    }

    fn refresh_world(&mut self) -> Result<World> {
        let snapshot = Snapshot::read()?;
        self.overlay.set_primary_height(snapshot.primary_height);
        let hide_all = snapshot.mission_control;
        // keep last surfaces so mission control doesnt drop tokotoko
        let surfaces = if hide_all {
            copy_surfaces(&self.last_surfaces)
        } else {
            self.last_surfaces = copy_surfaces(&snapshot.surfaces);
            snapshot.surfaces
        };
        Ok(World {
            outputs: snapshot.outputs,
            surfaces,
            displays: snapshot
                .displays
                .into_iter()
                .map(|display| Display {
                    id: display.id,
                    name: display.name,
                    scale: display.scale,
                    fullscreen: hide_all || display.fullscreen,
                    workspace: String::new(),
                })
                .collect(),
        })
    }
}

fn copy_surfaces(surfaces: &[Surface]) -> Vec<Surface> {
    surfaces
        .iter()
        .map(|surface| Surface {
            id: surface.id,
            rect: surface.rect,
            z: surface.z,
        })
        .collect()
}

fn to_world(snapshot: Snapshot) -> World {
    World {
        outputs: snapshot.outputs,
        surfaces: snapshot.surfaces,
        displays: snapshot
            .displays
            .into_iter()
            .map(|display| Display {
                id: display.id,
                name: display.name,
                scale: display.scale,
                fullscreen: display.fullscreen,
                workspace: String::new(),
            })
            .collect(),
    }
}

impl Backend for Macos {
    fn poll(&mut self, timeout: Duration) -> Result<Vec<BackendEvent>> {
        let now = Instant::now();
        let wait = timeout.min(self.next_poll.saturating_duration_since(now));
        let mut events: Vec<BackendEvent> = self
            .overlay
            .poll(wait)
            .into_iter()
            .map(|event| match event {
                Event::Pointer(event, origin) => {
                    BackendEvent::Pointer(Pointer::Surface(event, Some(origin)))
                }
                Event::Drag(position, time) => BackendEvent::Pointer(Pointer::Drag(position, time)),
                Event::Pause(paused) => BackendEvent::Pause(paused),
                Event::PickPet(path) => BackendEvent::PickPet(path),
                Event::Quit => BackendEvent::Quit,
            })
            .collect();
        let now = Instant::now();
        if now >= self.next_poll {
            let interval = if self.mode == Mode::Sleep {
                ASLEEP_POLL
            } else {
                AWAKE_POLL
            };
            self.next_poll = now + interval;
            let world = self.refresh_world()?;
            events.insert(0, BackendEvent::World(Some(world)));
        }
        Ok(events)
    }

    fn present(
        &mut self,
        frame: Option<Frame<'_>>,
        origin: Origin<'_>,
        hitbox: Rect,
    ) -> Result<()> {
        if self.visible {
            if let Some(frame) = frame {
                self.overlay.set_frame(
                    frame.pixmap,
                    hitbox,
                    frame.canvas_scale,
                    frame.logical_size,
                    origin.display.scale,
                )?;
            }
            self.overlay.present(origin.global);
            self.mapped = Some(origin.display.id);
        }
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> Result<()> {
        self.visible = visible;
        if !visible && self.mapped.take().is_some() {
            self.overlay.hide();
        }
        Ok(())
    }

    fn set_activity(&mut self, mode: Mode, pressed: bool) {
        let next = if pressed { Mode::Held } else { mode };
        if next != self.mode {
            self.mode = next;
            let interval = if next == Mode::Sleep {
                ASLEEP_POLL
            } else {
                AWAKE_POLL
            };
            let cap = Instant::now() + interval;
            if self.next_poll > cap {
                self.next_poll = cap;
            }
        }
    }

    fn mapped_output(&self) -> Option<u32> {
        self.mapped
    }

    fn buffer_scale(&self, display: &Display) -> Option<u32> {
        Some(display.scale)
    }

    fn can_present(&self) -> bool {
        true
    }
}

pub(super) fn list() -> Result<Option<World>> {
    Ok(Some(to_world(Snapshot::read()?)))
}
