use anyhow::{Context, Result};
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
use tokotoko_core::rig::{Facing, PoseState, Rig};

use crate::Renderer;

pub fn contact_sheet(rig: &Rig, renderer: &mut Renderer) -> Result<Pixmap> {
    let frame = renderer.draw(&[]);
    let count = u32::try_from(rig.poses.len())?.max(1);
    let (columns, rows) = (count.min(5), count.div_ceil(5));
    let gutter = 8;
    let tile_w = frame.width() + gutter;
    let tile_h = frame.height() + gutter;
    let width = tile_w
        .checked_mul(columns)
        .and_then(|size| size.checked_add(gutter));
    let height = tile_h
        .checked_mul(rows)
        .and_then(|size| size.checked_add(gutter));
    let mut sheet = width
        .zip(height)
        .and_then(|(w, h)| Pixmap::new(w, h))
        .context("invalid sheet size")?;
    sheet.fill(Color::from_rgba8(229, 236, 230, 255));

    let neutral = PoseState::default();
    let poses = rig.poses.values().map(|parts| PoseState {
        parts: parts.clone(),
        ..PoseState::default()
    });
    for (index, pose) in poses
        .chain(rig.poses.is_empty().then_some(neutral))
        .enumerate()
    {
        let frame = renderer.draw(&rig.resolve(&pose, Facing::Right));
        let index = index as u32;
        let x = (gutter + index % columns * tile_w) as i32;
        let y = (gutter + index / columns * tile_h) as i32;
        sheet.draw_pixmap(
            x,
            y,
            frame.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    Ok(sheet)
}
