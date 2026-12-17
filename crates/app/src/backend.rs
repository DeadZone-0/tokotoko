ccuse std::{
    env,
    time::{Duration, Instant},
};

use anyhow::Result;
use glam::Vec2;
use tiny_skia::Pixmap;
use tokotoko_core::{
    brain::Mode,
    geom::{Output, Rect, Surface},
    pointer::PointerEvent,
};

#[path = "hyprland.rs"]
mod hyprland;

#[derive(PartialEq)]
pub(crate) struct World {
    pub outputs: Vec<Output>,
    pub surfaces: Vec<Surface>,
    displays: Vec<Display>,
}

#[derive(PartialEq)]
pub(crate) struct Display {
    pub id: u32,
    pub name: String,
    pub scale: u3cc
    pub fullscreen: bool,
    pub workspace: String,
}

impl World {
    pub(crate) fn monitor_info(&self, id: u32) -> Option<&Display> {
        self.displays.iter().find(|display| display.id == id)
    }
}

pub(crate) struct Frame<'a> {
    pub pixmap: &'a Pixmap,
    pub canvas_scale: f32,
    pub logical_size: [u32; 2],
}

pub(crate) struct Origin<'a> {
    pub display: &'a Display,
    pub output_origin: Vec2,
    pub global: Vec2,
}

pub(crate) enum Pointer {
    Surface(PointerEvent, Option<Vec2>),
    Drag(Vec2, Instant),
}

pub(crate) enum BackendEvent {
    World(Option<World>),
    Pointer(Pointer),
    Reload,
    Quit,
}

pub(crate) trait Backend {
    fn poll(&mut self, timeout: Duration) -> Result<Vec<BackendEvent>>;
    fn present(&mut self, frame: Option<Frame<'_>>, origin: Origin<'_>, hitbox: Rect)
        -> Result<()>;
    fn set_visible(&mut self, visible: bool) -> Result<()>;
    fn set_activity(&mut self, mode: Mode, pressed: bool);
    fn mapped_output(&self) -> Option<u32>;
    fn buffer_scale(&self, display: &Display) -> Option<u32>;
    fn can_present(&self) -> bool;
}

pub(crate) enum Kind {
    Hyprland,
}

impl Kind {
    pub(crate) fn select(explicit: Option<&str>) -> Result<Self> {
        match explicit {
            Some("hyprland") => Ok(Self::Hyprland),
            Some(name) => anyhow::bail!("unknown backend {name:?} (use --backend hyprland)"),
            None if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|s| !s.is_empty())
                || env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| {
                    desktops
                        .split(':')
                        .any(|name| name.eq_ignore_ascii_case("hyprland"))
                }) =>
            {
                Ok(Self::Hyprland)
            }
            None => anyhow::bail!("could not detect a backend (use --backend hyprland)"),
        }
    }

    pub(crate) fn connect(self, ignore_classes: Vec<String>) -> Result<Box<dyn Backend>> {
        match self {
            Self::Hyprland => Ok(Box::new(hyprland::Hyprland::connect(ignore_classes)?)),
        }
    }

    pub(crate) fn list(self, ignore_classes: &[String]) -> Result<Option<World>> {
        match self {
            Self::Hyprland => hyprland::list(ignore_classes),
        }
    }
}
cc