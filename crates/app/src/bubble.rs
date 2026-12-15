use font8x8::{UnicodeFonts, BASIC_FONTS};
use glam::Vec2;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};
use tokotoko_core::geom::Rect as Bounds;

pub(crate) const BAND: u32 = 28;
pub(crate) const MIN_WIDTH: u32 = 236;
const ADVANCE: f32 = 9.0;
const HEIGHT: f32 = 18.0;
const LINE: f32 = 12.0;
const TAIL: f32 = 5.0;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Bubble {
    text: &'static str,
    x: f32,
    y: f32,
    tail: f32,
    above: bool,
    width: f32,
    height: f32,
}

impl Bubble {
    pub(crate) fn place(
        text: &'static str,
        corner: Vec2,
        anchor: f32,
        size: [u32; 2],
        output: Bounds,
        pet: Bounds,
    ) -> Option<Self> {
        let w = text.lines().map(str::len).max()? as f32 * ADVANCE + 14.0;
        let height = HEIGHT + LINE * (text.lines().count() - 1) as f32;
        let left = (output.x - corner.x + 2.0).max(2.0).ceil();
        let right = (output.right() - corner.x - 2.0)
            .min(size[0] as f32 - 2.0)
            .floor()
            - w;
        if left > right {
            return None;
        }
        let x = (anchor - w * 0.5).round().clamp(left, right);
        let above = (pet.y - height - TAIL - 4.0)
            .round()
            .clamp(2.0, size[1] as f32 - height - TAIL - 2.0);
        let below = (pet.bottom() + TAIL + 4.0)
            .round()
            .clamp(TAIL + 2.0, size[1] as f32 - height - 2.0);
        let (y, above) = if corner.y + above >= output.y
            && corner.y + above + height + TAIL <= output.bottom()
        {
            (above, true)
        } else if corner.y + below - TAIL >= output.y
            && corner.y + below + height <= output.bottom()
        {
            (below, false)
        } else {
            return None;
        };
        Some(Self {
            text,
            x,
            y,
            tail: anchor.round().clamp(x + 12.0, x + w - 12.0),
            above,
            width: w,
            height,
        })
    }

    pub(crate) fn draw(self, frame: &mut Pixmap, size: [u32; 2]) {
        let transform = Transform::from_scale(
            frame.width() as f32 / size[0] as f32,
            frame.height() as f32 / size[1] as f32,
        );
        let Self {
            text,
            x,
            y,
            tail,
            above,
            width,
            height,
        } = self;
        let right = x + width;
        let bottom = y + height;
        let r = 5.0;
        let mut edge = PathBuilder::new();
        edge.move_to(x + r, y);
        if !above {
            edge.line_to(tail - 4.0, y);
            edge.line_to(tail, y - TAIL);
            edge.line_to(tail + 4.0, y);
        }
        edge.line_to(right - r, y);
        edge.quad_to(right, y, right, y + r);
        edge.line_to(right, bottom - r);
        edge.quad_to(right, bottom, right - r, bottom);
        if above {
            edge.line_to(tail + 4.0, bottom);
            edge.line_to(tail, bottom + TAIL);
            edge.line_to(tail - 4.0, bottom);
        }
        edge.line_to(x + r, bottom);
        edge.quad_to(x, bottom, x, bottom - r);
        edge.line_to(x, y + r);
        edge.quad_to(x, y, x + r, y);
        edge.close();
        let Some(edge) = edge.finish() else { return };
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color_rgba8(255, 247, 226, 255);
        frame.fill_path(&edge, &paint, FillRule::Winding, transform, None);
        paint.set_color_rgba8(67, 48, 50, 255);
        frame.stroke_path(&edge, &paint, &Stroke::default(), transform, None);

        let mut letters = PathBuilder::new();
        for (line_index, line) in text.lines().enumerate() {
            let left = x + (width - line.len() as f32 * ADVANCE) * 0.5;
            let top = y + 4.0 + line_index as f32 * LINE;
            for (index, letter) in line.chars().enumerate() {
                if let Some(glyph) = BASIC_FONTS.get(letter) {
                    for (row, bits) in glyph.into_iter().enumerate() {
                        for column in 0..8 {
                            if bits & (1 << column) != 0 {
                                if let Some(pixel) = Rect::from_xywh(
                                    left + index as f32 * ADVANCE + column as f32 * 1.1,
                                    top + row as f32 * 1.25,
                                    1.1,
                                    1.25,
                                ) {
                                    letters.push_rect(pixel);
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(letters) = letters.finish() {
            frame.fill_path(&letters, &paint, FillRule::Winding, transform, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_at_the_side_and_moves_below_the_pet_at_the_top() {
        let output = Bounds::new(0.0, 0.0, 640.0, 480.0);
        let pet = Bounds::new(94.0, 56.0, 54.0, 58.0);
        for (corner, above) in [
            (Vec2::new(-118.0, 100.0), true),
            (Vec2::new(40.0, -45.0), false),
        ] {
            let bubble = Bubble::place("Hi, hooman.", corner, 118.0, [MIN_WIDTH, 152], output, pet)
                .expect("bubble fits");
            assert_eq!(bubble.above, above);
            assert!(corner.x + bubble.x >= output.x);
        }
    }
}
