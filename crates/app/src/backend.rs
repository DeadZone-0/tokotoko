use std::time::{Duration, Instant};

use anyhow::Result;
use glam::Vec2;
use tiny_skia::Pixmap;
use tokotoko_core::{
    brain::Mode,
    geom::{Output, Rect, Surface},
    pointer::PointerEvent,
};

#[cfg(target_os = "linux")]
#[path = "hyprland.rs"]
mod hyprland;
#[cfg(target_os = "linux")]
#[path = "kde.rs"]
mod kde;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod macos;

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
    pub scale: u32,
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
    #[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
    Reload,
    #[cfg(target_os = "macos")]
    Pause(bool),
    #[cfg(target_os = "macos")]
    PickPet(std::path::PathBuf),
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
    #[cfg(target_os = "linux")]
    Hyprland,
    #[cfg(target_os = "linux")]
    Kde,
    #[cfg(target_os = "macos")]
    Macos,
}

impl Kind {
    #[cfg(target_os = "linux")]
    pub(crate) fn select(explicit: Option<&str>) -> Result<Self> {
        use std::env;
        match explicit {
            Some("hyprland") => return Ok(Self::Hyprland),
            Some("kde") => return Ok(Self::Kde),
            Some(name) => anyhow::bail!("unknown backend {name:?} (use hyprland or kde)"),
            None => {}
        }
        if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|s| !s.is_empty()) {
            return Ok(Self::Hyprland);
        }
        let desktops = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        for name in desktops.split(':') {
            if name.eq_ignore_ascii_case("hyprland") {
                return Ok(Self::Hyprland);
            }
            if name.eq_ignore_ascii_case("kde") || name.eq_ignore_ascii_case("plasma") {
                return Ok(Self::Kde);
            }
        }
        anyhow::bail!("could not detect a backend (use --backend hyprland or --backend kde)")
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn select(explicit: Option<&str>) -> Result<Self> {
        match explicit {
            None | Some("macos") => Ok(Self::Macos),
            Some(name) => anyhow::bail!("unknown backend {name:?} (use macos)"),
        }
    }

    pub(crate) fn connect(self, ignore_classes: Vec<String>) -> Result<Box<dyn Backend>> {
        #[cfg(target_os = "macos")]
        let _ = ignore_classes;
        match self {
            #[cfg(target_os = "linux")]
            Self::Hyprland => Ok(Box::new(hyprland::Hyprland::connect(ignore_classes)?)),
            #[cfg(target_os = "linux")]
            Self::Kde => Ok(Box::new(kde::Kde::connect(ignore_classes)?)),
            #[cfg(target_os = "macos")]
            Self::Macos => Ok(Box::new(macos::Macos::connect()?)),
        }
    }

    pub(crate) fn list(self, ignore_classes: &[String]) -> Result<Option<World>> {
        #[cfg(target_os = "macos")]
        let _ = ignore_classes;
        match self {
            #[cfg(target_os = "linux")]
            Self::Hyprland => hyprland::list(ignore_classes),
            #[cfg(target_os = "linux")]
            Self::Kde => kde::list(ignore_classes),
            #[cfg(target_os = "macos")]
            Self::Macos => macos::list(),
        }
    }
}
