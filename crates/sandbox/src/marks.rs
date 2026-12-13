use font8x8::{UnicodeFonts, BASIC_FONTS, LATIN_FONTS};
use glam::Vec2;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
use tokotoko_core::{
    geom::Rect,
    rig::{DrawPart, Facing, PoseState, Rig},
};

use crate::scene::fill;

const PIVOT: [u8; 3] = [197, 27, 87];
const ATTACH: [u8; 3] = [0, 138, 165];

pub(crate) fn draw_marks(
    frame: &mut Pixmap,
    parts: &[DrawPart<'_>],
    rig: &Rig,
    pose: &PoseState,
    facing: Facing,
    corner: Vec2,
    scale: f32,
) {
    let to_scene = |point| corner + point * rig.scale;
    let origin = Vec2::from_array(rig.origin);
    let mut labels = Vec::with_capacity(parts.len());
    for draw in parts {
        let part = draw.part;
        let attach = Vec2::from_array(part.attach);
        let anchor = if let Some(parent) = parts
            .iter()
            .find(|draw| Some(&draw.part.name) == part.parent.as_ref())
        {
            parent.transform.transform_point2(attach)
        } else {
            let mut delta = attach - origin;
            if matches!(facing, Facing::Left) {
                delta.x = -delta.x;
            }
            origin + delta * pose.squash
        };
        cross(frame, to_scene(anchor), 5.0, ATTACH, scale);
        labels.push((
            part.name.as_str(),
            to_scene(
                draw.transform
                    .transform_point2(Vec2::from_array(part.pivot)),
            ),
        ));
    }
    labels.sort_unstable_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let Some((_, first)) = labels.first() else {
        return;
    };
    let longest = labels
        .iter()
        .map(|(name, _)| name.chars().count())
        .max()
        .unwrap_or(0);
    let width = longest as f32 * 8.0 + 4.0;
    let right = labels.iter().map(|(_, pos)| pos.x).fold(0.0, f32::max) + 12.0;
    let x = right.min(frame.width() as f32 / scale - width).max(0.0);
    let bottom = frame.height() as f32 / scale - 12.0;
    let mut y = (first.y - 4.0)
        .min(bottom - 12.0 * (labels.len() - 1) as f32)
        .max(0.0);
    for (name, pos) in labels {
        let label = Vec2::new(x, y);
        let mut leader = PathBuilder::new();
        leader.move_to(pos.x, pos.y);
        leader.line_to(label.x, label.y + 5.0);
        if let Some(path) = leader.finish() {
            let mut paint = Paint::default();
            paint.set_color_rgba8(PIVOT[0], PIVOT[1], PIVOT[2], 255);
            frame.stroke_path(
                &path,
                &paint,
                &Stroke::default(),
                Transform::from_scale(scale, scale),
                None,
            );
        }
        cross(frame, pos, 3.0, PIVOT, scale);
        draw_label(frame, name, label, scale);
        y += 12.0;
    }
}

fn cross(frame: &mut Pixmap, pos: Vec2, radius: f32, color: [u8; 3], scale: f32) {
    let (x, y) = (pos.x.round(), pos.y.round());
    let size = 2.0 * radius + 1.0;
    fill(frame, Rect::new(x - radius, y, size, 1.0), color, scale);
    fill(frame, Rect::new(x, y - radius, 1.0, size), color, scale);
}

fn draw_label(frame: &mut Pixmap, text: &str, pos: Vec2, scale: f32) {
    let (x, y) = (pos.x.round(), pos.y.round());
    let width = text.chars().count() as f32 * 8.0 + 4.0;
    fill(frame, Rect::new(x, y, width, 11.0), [253, 253, 253], scale);
    let mut glyphs = PathBuilder::new();
    for (index, ch) in text.chars().enumerate() {
        let glyph = BASIC_FONTS
            .get(ch)
            .or_else(|| LATIN_FONTS.get(ch))
            .or_else(|| BASIC_FONTS.get('?'));
        if let Some(glyph) = glyph {
            for (row, bits) in glyph.into_iter().enumerate() {
                for col in 0..8 {
                    if bits & (1 << col) != 0 {
                        if let Some(pixel) = tiny_skia::Rect::from_xywh(
                            x + 2.0 + (index * 8 + col) as f32,
                            y + 1.0 + row as f32,
                            1.0,
                            1.0,
                        ) {
                            glyphs.push_rect(pixel);
                        }
                    }
                }
            }
        }
    }
    if let Some(path) = glyphs.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(30, 38, 48, 255);
        frame.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(scale, scale),
            None,
        );
    }
}
