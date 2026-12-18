use std::time::Duration;

use anyhow::Result;
use tokotoko_core::{
    brain::Mode,
    geom::{Output, Rect},
};
use tokotoko_macos::{Desktop, Event, Overlay};

use super::{Backend, BackendEvent, Display, Frame, Origin, Pointer, World};

pub(super) struct Macos {
    overlay: Overlay,
    mapped: Option<u32>,
    reported: bool,
    visible: bool,
}

impl Macos {
    pub(super) fn connect() -> Result<Self> {
        Ok(Self {
            overlay: Overlay::connect()?,
            mapped: None,
            reported: false,
            visible: false,
        })
    }
}

impl Backend for Macos {
    fn poll(&mut self, timeout: Duration) -> Result<Vec<BackendEvent>> {
        let mut events = Vec::new();
        if !self.reported {
            self.reported = true;
            events.push(BackendEvent::World(Some(world(self.overlay.desktop()))));
        }
        events.extend(
            self.overlay
                .poll(timeout)
                .into_iter()
                .map(|event| match event {
                    Event::Pointer(event, origin) => {
                        BackendEvent::Pointer(Pointer::Surface(event, Some(origin)))
                    }
                    Event::Drag(position, time) => {
                        BackendEvent::Pointer(Pointer::Drag(position, time))
                    }
                    Event::Pause(paused) => BackendEvent::Pause(paused),
                    Event::PickPet(path) => BackendEvent::PickPet(path),
                    Event::Quit => BackendEvent::Quit,
                }),
        );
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
                )?;
            }
            self.overlay.present(origin.global - origin.output_origin);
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

    fn set_activity(&mut self, _: Mode, _: bool) {}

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

fn world(desktop: Desktop) -> World {
    World {
        outputs: vec![Output {
            id: 0,
            rect: desktop.rect,
            work: desktop.work,
        }],
        surfaces: Vec::new(),
        displays: vec![Display {
            id: 0,
            name: "main".into(),
            scale: desktop.scale,
            fullscreen: false,
            workspace: String::new(),
        }],
    }
}

pub(super) fn list() -> Result<Option<World>> {
    Ok(Some(world(Desktop::read()?)))
}
