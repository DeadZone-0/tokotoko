use std::{fs, path::Path};

use anyhow::{ensure, Context, Result};
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
use tokotoko_core::rig::{Facing, PoseState, Rig};
use tokotoko_render::{Atlas, Renderer};

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = root.join("pets/blob");
    let rig_path = dir.join("rig.toml");
    let input =
        fs::read_to_string(&rig_path).with_context(|| format!("read {}", rig_path.display()))?;
    let rig = Rig::from_toml(&input)?;
    let mut renderer = Renderer::new(&rig, Atlas::load(&rig, &dir)?)?;
    ensure!(!rig.poses.is_empty(), "rig has no poses");

    let frame = renderer.draw(&[]);
    let gutter = 8;
    let tile_w = frame.width() + gutter;
    let tile_h = frame.height() + gutter;
    let columns = (rig.poses.len() as u32).min(5);
    let rows = (rig.poses.len() as u32).div_ceil(columns);
    let mut sheet = Pixmap::new(columns * tile_w + gutter, rows * tile_h + gutter)
        .context("invalid sheet size")?;
    sheet.fill(Color::from_rgba8(229, 236, 230, 255));
    let paint = PixmapPaint::default();

    for (index, (name, parts)) in rig.poses.iter().enumerate() {
        let pose = PoseState {
            parts: parts.clone(),
            ..PoseState::default()
        };
        let frame = renderer.draw(&rig.resolve(&pose, Facing::Right));
        let index = index as u32;
        let x = index % columns;
        let y = index / columns;
        sheet.draw_pixmap(
            (gutter + x * tile_w) as i32,
            (gutter + y * tile_h) as i32,
            frame.as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
        println!("{} {} {name}", y + 1, x + 1);
    }

    let target = root.join("target");
    fs::create_dir_all(&target)?;
    let path = target.join("preview.png");
    sheet.save_png(&path)?;
    println!("{}", path.display());
    Ok(())
}
