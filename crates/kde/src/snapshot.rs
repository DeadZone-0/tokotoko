use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use tokotoko_core::geom::{Output, Rect, Surface};

pub struct World {
    pub outputs: Vec<Output>,
    pub surfaces: Vec<Surface>,
    pub displays: Vec<Display>,
    pub desktop: String,
}

pub struct Display {
    pub id: u32,
    pub name: String,
    pub scale: u32,
    pub fullscreen: bool,
}

#[derive(Deserialize)]
struct Snapshot {
    desktop: String,
    outputs: Vec<Screen>,
    windows: Vec<Window>,
}

#[derive(Deserialize)]
struct Screen {
    name: String,
    scale: f32,
    rect: [f32; 4],
    work: [f32; 4],
    fullscreen: bool,
}

#[derive(Deserialize)]
struct Window {
    id: String,
    class: String,
    rect: [f32; 4],
    z: u32,
}

fn id(name: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

fn rectangle([x, y, w, h]: [f32; 4]) -> Result<Rect> {
    ensure!(
        [x, y, w, h, x + w, y + h].into_iter().all(f32::is_finite) && w >= 0.0 && h >= 0.0,
        "invalid kwin rectangle"
    );
    Ok(Rect::new(x, y, w, h))
}

impl World {
    pub fn from_json(json: &str, ignore_classes: &[String]) -> Result<Self> {
        let snapshot: Snapshot = serde_json::from_str(json).context("decode kwin snapshot")?;
        let mut outputs = Vec::new();
        let mut displays = Vec::new();
        let mut output_ids = HashSet::new();
        for screen in snapshot.outputs {
            let id = id(&screen.name) as u32;
            ensure!(
                !screen.name.is_empty() && output_ids.insert(id),
                "invalid kwin output name"
            );
            let rect = rectangle(screen.rect)?;
            ensure!(rect.w > 0.0 && rect.h > 0.0, "empty kwin output");
            let work = rectangle(screen.work)?;
            let x = work.x.clamp(rect.x, rect.right());
            let y = work.y.clamp(rect.y, rect.bottom());
            let work = Rect::new(
                x,
                y,
                work.right().clamp(x, rect.right()) - x,
                work.bottom().clamp(y, rect.bottom()) - y,
            );
            let scale = (screen.scale * 120.0).round();
            ensure!((1.0..=960.0).contains(&scale), "invalid kwin output scale");
            outputs.push(Output { id, rect, work });
            displays.push(Display {
                id,
                name: screen.name,
                scale: scale as u32,
                fullscreen: screen.fullscreen,
            });
        }
        let mut surfaces = Vec::new();
        let mut window_ids = HashSet::new();
        for window in snapshot.windows {
            let rect = rectangle(window.rect)?;
            if rect.w == 0.0 || rect.h == 0.0 || ignore_classes.contains(&window.class) {
                continue;
            }
            let id = id(&window.id);
            ensure!(
                !window.id.is_empty() && window_ids.insert(id),
                "invalid kwin window id"
            );
            surfaces.push(Surface {
                id,
                rect,
                z: window.z,
            });
        }
        Ok(Self {
            outputs,
            surfaces,
            displays,
            desktop: snapshot.desktop,
        })
    }
}
