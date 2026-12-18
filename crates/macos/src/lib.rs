#![cfg(target_os = "macos")]

mod menu;
mod overlay;

pub use overlay::{Desktop, Event, Overlay};
