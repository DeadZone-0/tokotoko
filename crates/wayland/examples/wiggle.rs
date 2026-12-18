#[cfg(target_os = "linux")]
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use anyhow::{Context, Result};
#[cfg(target_os = "linux")]
use glam::Vec2;
#[cfg(target_os = "linux")]
use tokotoko_core::{
    geom::Rect,
    rig::{Facing, PoseState},
};
#[cfg(target_os = "linux")]
use tokotoko_render::{read_rig, Atlas, Renderer};
#[cfg(target_os = "linux")]
use tokotoko_wayland::overlay::Overlay;

#[cfg(target_os = "linux")]
fn main() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pets/ember");
    let rig = read_rig(&dir)?;
    let mut renderer = Renderer::new(&rig, Atlas::load(&rig, &dir)?)?;
    let pose = PoseState {
        parts: rig.poses.get("idle").cloned().unwrap_or_default(),
        ..PoseState::default()
    };
    let frame = renderer.draw(&rig.resolve(&pose, Facing::Right));
    let [x, y, w, h] = rig.hitbox;
    let mut overlay = Overlay::connect()?;
    overlay.set_frame(
        frame,
        Rect::new(x, y, w, h),
        rig.scale,
        [frame.width(), frame.height()],
    )?;
    let start = Instant::now();
    loop {
        for event in overlay.dispatch()? {
            println!("{event:?}");
        }

        let (output, info) = overlay.outputs().next().context("no wayland output")?;
        let (width, height) = info
            .logical_size
            .or_else(|| {
                let mode = info.modes.iter().find(|mode| mode.current)?;
                let scale = info.scale_factor.max(1);
                Some((mode.dimensions.0 / scale, mode.dimensions.1 / scale))
            })
            .context("output has no size")?;
        let available = (Vec2::new(width as f32, height as f32)
            - Vec2::new(frame.width() as f32, frame.height() as f32))
        .max(Vec2::ZERO);
        let t = start.elapsed().as_secs_f32();
        let fraction = Vec2::new(0.5 + 0.44 * (t * 0.8).sin(), 0.5 + 0.25 * (t * 1.6).sin());
        overlay.present(available * fraction, &output)?;
        thread::sleep(Duration::from_millis(8));
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("wiggle requires linux");
    std::process::exit(1);
}
