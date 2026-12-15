use glam::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.x
            && point.x <= self.right()
            && point.y >= self.y
            && point.y <= self.bottom()
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.x.max(other.x) < self.right().min(other.right())
            && self.y.max(other.y) < self.bottom().min(other.bottom())
    }
}

#[derive(PartialEq)]
pub struct Surface {
    pub id: u64,
    pub rect: Rect,
    pub z: u32,
}

#[derive(PartialEq)]
pub struct Output {
    pub id: u32,
    pub rect: Rect,
    pub work: Rect,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangle_boundaries() {
        let rect = Rect::new(-2.0, 4.0, 6.0, 8.0);
        assert_eq!(rect.right(), 4.0);
        assert_eq!(rect.bottom(), 12.0);
        assert_eq!(rect.center(), Vec2::new(1.0, 8.0));

        for (x, y, inside) in [(-2.0, 4.0, true), (4.0, 12.0, true), (4.5, 8.0, false)] {
            assert_eq!(rect.contains(Vec2::new(x, y)), inside);
        }

        for (other, overlaps) in [
            (Rect::new(3.0, 11.0, 2.0, 2.0), true),
            (Rect::new(4.0, 4.0, 2.0, 2.0), false),
            (Rect::new(0.0, 5.0, 0.0, 2.0), false),
        ] {
            assert_eq!(rect.overlaps(other), overlaps);
            assert_eq!(other.overlaps(rect), overlaps);
        }
    }
}
