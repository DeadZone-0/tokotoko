use glam::Vec2;

use crate::geom::{Output, Surface};

#[derive(Debug, PartialEq)]
pub struct Ledge {
    pub surface: Option<u64>,
    pub origin_x: f32,
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
}

pub fn ledges(surfaces: &[Surface], outputs: &[Output], min_width: f32) -> Vec<Ledge> {
    let mut result = Vec::new();
    let mut covers = Vec::new();

    for surface in surfaces {
        let rect = surface.rect;
        let y = rect.y;
        let right = rect.right();

        covers.clear();
        covers.extend(surfaces.iter().filter_map(|other| {
            let cover = other.rect;
            let x0 = rect.x.max(cover.x);
            let x1 = right.min(cover.right());

            (other.z > surface.z && cover.y - 0.5 <= y && y <= cover.bottom() + 0.5 && x0 < x1)
                .then_some((x0, x1))
        }));
        covers.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

        let mut x0 = rect.x;
        let mut push_gap = |x0: f32, x1: f32| {
            if x0 < x1
                && x1 - x0 >= min_width
                && outputs.iter().any(|output| {
                    output.rect.contains(Vec2::new(x0, y)) && output.rect.contains(Vec2::new(x1, y))
                })
            {
                result.push(Ledge {
                    surface: Some(surface.id),
                    origin_x: rect.x,
                    x0,
                    x1,
                    y,
                });
            }
        };

        let mut spans = covers.iter().copied().peekable();
        while let Some((start, mut end)) = spans.next() {
            while let Some((_, next_end)) = spans.next_if(|(next_start, _)| *next_start <= end) {
                end = end.max(next_end);
            }
            push_gap(x0, start);
            x0 = end;
        }
        push_gap(x0, right);
    }

    result.extend(outputs.iter().map(|output| Ledge {
        surface: None,
        origin_x: output.work.x,
        x0: output.work.x,
        x1: output.work.right(),
        y: output.work.bottom(),
    }));
    result.sort_unstable_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then_with(|| a.x0.total_cmp(&b.x0))
            .then_with(|| a.surface.cmp(&b.surface))
            .then_with(|| a.x1.total_cmp(&b.x1))
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rect;

    #[test]
    fn visible_surface_spans() {
        let output = Output {
            id: 1,
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            work: Rect::new(0.0, 0.0, 100.0, 100.0),
        };
        let cases: &[(_, _, f32, &[(f32, f32)])] = &[
            ("no cover", &[][..], 10.0, &[(10.0, 30.0)]),
            (
                "split",
                &[(15.0, 9.0, 10.0, 2.0, 2)],
                10.0,
                &[(10.0, 15.0), (25.0, 30.0)],
            ),
            ("full cover", &[(5.0, 9.0, 30.0, 2.0, 2)], 10.0, &[]),
            (
                "equal z",
                &[(5.0, 9.0, 30.0, 2.0, 1)],
                10.0,
                &[(10.0, 30.0)],
            ),
            (
                "top tolerance",
                &[(15.0, 10.5, 15.0, 2.0, 2)],
                10.0,
                &[(10.0, 15.0)],
            ),
            (
                "bottom tolerance",
                &[(15.0, 7.5, 15.0, 2.0, 2)],
                10.0,
                &[(10.0, 15.0)],
            ),
            (
                "past tolerance",
                &[(15.0, 10.51, 15.0, 2.0, 2)],
                10.0,
                &[(10.0, 30.0)],
            ),
            (
                "narrow remnant",
                &[(14.0, 9.0, 11.0, 2.0, 2)],
                10.0,
                &[(25.0, 30.0)],
            ),
            ("off output", &[][..], 105.0, &[]),
            (
                "merged covers",
                &[
                    (19.0, 9.0, 6.0, 2.0, 2),
                    (15.0, 9.0, 6.0, 2.0, 2),
                    (21.0, 9.0, 2.0, 2.0, 2),
                ],
                10.0,
                &[(10.0, 15.0), (25.0, 30.0)],
            ),
        ];

        for &(name, covers, y, expected) in cases {
            let mut surfaces = vec![Surface {
                id: 0,
                rect: Rect::new(10.0, y, 20.0, 10.0),
                z: 1,
            }];
            surfaces.extend(
                covers
                    .iter()
                    .enumerate()
                    .map(|(index, &(x, y, w, h, z))| Surface {
                        id: index as u64 + 1,
                        rect: Rect::new(x, y, w, h),
                        z,
                    }),
            );

            let actual: Vec<_> = ledges(&surfaces, std::slice::from_ref(&output), 5.0)
                .into_iter()
                .filter(|ledge| ledge.surface == Some(0))
                .map(|ledge| {
                    assert_eq!(ledge.y, y, "{name}");
                    (ledge.x0, ledge.x1)
                })
                .collect();

            assert_eq!(actual, expected, "{name}");
        }
    }

    #[test]
    fn floors_and_surface_order() {
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let outputs = [
            Output {
                id: 1,
                rect: Rect::new(-100.0, 0.0, 100.0, 100.0),
                work: Rect::new(-90.0, 0.0, 15.0, 90.0),
            },
            Output {
                id: 2,
                rect,
                work: Rect::new(10.0, 0.0, 40.0, 80.0),
            },
        ];
        let surfaces = [(2, 10.0), (1, 10.0), (3, 5.0), (4, 90.0)].map(|(id, x)| Surface {
            id,
            rect: Rect::new(x, 80.0, 25.0, 20.0),
            z: 1,
        });

        let actual: Vec<_> = ledges(&surfaces, &outputs, 20.0)
            .into_iter()
            .map(|ledge| (ledge.surface, ledge.x0, ledge.x1, ledge.y))
            .collect();

        assert_eq!(
            actual,
            [
                (Some(3), 5.0, 30.0, 80.0),
                (None, 10.0, 50.0, 80.0),
                (Some(1), 10.0, 35.0, 80.0),
                (Some(2), 10.0, 35.0, 80.0),
                (None, -90.0, -75.0, 90.0),
            ]
        );
    }
}
