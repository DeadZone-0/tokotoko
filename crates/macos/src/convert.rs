use std::collections::HashSet;

use glam::Vec2;
use tokotoko_core::geom::{Output, Rect, Surface};

const MIN_WINDOW_WIDTH: f64 = 80.0;
const MIN_WINDOW_HEIGHT: f64 = 40.0;
const MIN_ALPHA: f64 = 0.1;
const FULLSCREEN_TOLERANCE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl RawRect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    fn is_finite(self) -> bool {
        [
            self.x,
            self.y,
            self.w,
            self.h,
            self.x + self.w,
            self.y + self.h,
        ]
        .into_iter()
        .all(f64::is_finite)
    }
}

pub struct RawScreen {
    pub id: u32,
    pub name: String,
    pub frame: RawRect,
    pub work: RawRect,
    pub scale: f64,
}

pub struct RawWindow {
    pub id: u64,
    pub bounds: RawRect,
    pub layer: i32,
    pub owner_pid: i32,
    pub alpha: f64,
    pub owner_name: Option<String>,
    pub name: Option<String>,
}

pub struct ScreenInfo {
    pub id: u32,
    pub name: String,
    pub scale: u32,
    pub fullscreen: bool,
}

pub struct ConvertedWorld {
    pub primary_height: f64,
    pub outputs: Vec<Output>,
    pub displays: Vec<ScreenInfo>,
    pub surfaces: Vec<Surface>,
    pub mission_control: bool,
}

// cocoa is botomleft y up, quartz and tokotoko aretop left y down
pub fn cocoa_to_quartz_rect(cocoa: RawRect, primary_height: f64) -> Rect {
    Rect::new(
        cocoa.x as f32,
        (primary_height - (cocoa.y + cocoa.h)) as f32,
        cocoa.w as f32,
        cocoa.h as f32,
    )
}

pub fn cocoa_to_quartz_point(x: f64, y: f64, primary_height: f64) -> Vec2 {
    Vec2::new(x as f32, (primary_height - y) as f32)
}

pub fn quartz_to_cocoa_origin(origin: Vec2, height: f32, primary_height: f64) -> (f64, f64) {
    (
        origin.x as f64,
        primary_height - (origin.y as f64 + height as f64),
    )
}

pub fn scale_factor(backing_scale: f64) -> u32 {
    if !backing_scale.is_finite() || backing_scale <= 0.0 {
        return 120;
    }
    (backing_scale * 120.0).round().max(1.0) as u32
}

fn clamp_work(work: Rect, rect: Rect) -> Rect {
    let x = work.x.clamp(rect.x, rect.right());
    let y = work.y.clamp(rect.y, rect.bottom());
    Rect::new(
        x,
        y,
        work.right().clamp(x, rect.right()) - x,
        work.bottom().clamp(y, rect.bottom()) - y,
    )
}

fn covers(window: Rect, output: Rect) -> bool {
    window.x <= output.x + FULLSCREEN_TOLERANCE
        && window.y <= output.y + FULLSCREEN_TOLERANCE
        && window.right() >= output.right() - FULLSCREEN_TOLERANCE
        && window.bottom() >= output.bottom() - FULLSCREEN_TOLERANCE
}

// dock sticks an overlay at y = -1 while mission control is open
pub fn mission_control_active(windows: &[RawWindow]) -> bool {
    windows.iter().any(|window| {
        window.owner_name.as_deref() == Some("Dock")
            && window.layer >= 0
            && window.bounds.is_finite()
            && (window.bounds.y + 1.0).abs() < 0.5
            && window.bounds.w > MIN_WINDOW_WIDTH
            && window.bounds.h > MIN_WINDOW_HEIGHT
    })
}

pub fn build_world(screens: &[RawScreen], windows: &[RawWindow], own_pid: i32) -> ConvertedWorld {
    let primary_height = screens.first().map_or(0.0, |screen| screen.frame.h);
    let mut outputs = Vec::with_capacity(screens.len());
    let mut displays = Vec::with_capacity(screens.len());
    for screen in screens {
        if !screen.frame.is_finite() || screen.frame.w <= 0.0 || screen.frame.h <= 0.0 {
            continue;
        }
        let rect = cocoa_to_quartz_rect(screen.frame, primary_height);
        let work = if screen.work.is_finite() {
            clamp_work(cocoa_to_quartz_rect(screen.work, primary_height), rect)
        } else {
            rect
        };
        outputs.push(Output {
            id: screen.id,
            rect,
            work,
        });
        displays.push(ScreenInfo {
            id: screen.id,
            name: screen.name.clone(),
            scale: scale_factor(screen.scale),
            fullscreen: false,
        });
    }

    let mission_control = mission_control_active(windows);
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    for window in windows {
        if window.id == 0
            || window.layer != 0
            || !window.alpha.is_finite()
            || window.alpha <= MIN_ALPHA
            || window.owner_pid == own_pid
            || matches!(window.owner_name.as_deref(), Some("Dock" | "Window Server"))
            || !window.bounds.is_finite()
            || window.bounds.w <= MIN_WINDOW_WIDTH
            || window.bounds.h <= MIN_WINDOW_HEIGHT
            || !seen.insert(window.id)
        {
            continue;
        }
        let rect = Rect::new(
            window.bounds.x as f32,
            window.bounds.y as f32,
            window.bounds.w as f32,
            window.bounds.h as f32,
        );
        let mut is_fullscreen = false;
        for (output, display) in outputs.iter().zip(&mut displays) {
            if covers(rect, output.rect) {
                display.fullscreen = true;
                is_fullscreen = true;
            }
        }
        if !is_fullscreen {
            kept.push((window.id, rect));
        }
    }

    let count = kept.len();
    let surfaces = kept
        .into_iter()
        .enumerate()
        .map(|(index, (id, rect))| Surface {
            id,
            rect,
            z: (count - 1 - index) as u32,
        })
        .collect();

    ConvertedWorld {
        primary_height,
        outputs,
        displays,
        surfaces,
        mission_control,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: u32, name: &str, frame: RawRect, work: RawRect, scale: f64) -> RawScreen {
        RawScreen {
            id,
            name: name.into(),
            frame,
            work,
            scale,
        }
    }

    fn window(
        id: u64,
        bounds: RawRect,
        layer: i32,
        owner_pid: i32,
        alpha: f64,
        owner_name: Option<&str>,
        name: Option<&str>,
    ) -> RawWindow {
        RawWindow {
            id,
            bounds,
            layer,
            owner_pid,
            alpha,
            owner_name: owner_name.map(str::to_owned),
            name: name.map(str::to_owned),
        }
    }

    #[test]
    fn multi_monitor_coords() {
        let primary_h = 900.0;
        let cases = [
            (
                "primary full",
                RawRect::new(0.0, 0.0, 1440.0, 900.0),
                Rect::new(0.0, 0.0, 1440.0, 900.0),
            ),
            (
                "primary visibleFrame with menu bar and dock",
                RawRect::new(0.0, 70.0, 1440.0, 805.0),
                Rect::new(0.0, 25.0, 1440.0, 805.0),
            ),
            (
                "right bottom-aligned taller",
                RawRect::new(1440.0, 0.0, 1920.0, 1080.0),
                Rect::new(1440.0, -180.0, 1920.0, 1080.0),
            ),
            (
                "left negative x",
                RawRect::new(-1920.0, 0.0, 1920.0, 1080.0),
                Rect::new(-1920.0, -180.0, 1920.0, 1080.0),
            ),
            (
                "above primary",
                RawRect::new(0.0, 900.0, 1920.0, 1080.0),
                Rect::new(0.0, -1080.0, 1920.0, 1080.0),
            ),
            (
                "above and left of primary",
                RawRect::new(-1200.0, 900.0, 1600.0, 1000.0),
                Rect::new(-1200.0, -1000.0, 1600.0, 1000.0),
            ),
            (
                "below primary",
                RawRect::new(200.0, -1080.0, 1920.0, 1080.0),
                Rect::new(200.0, 900.0, 1920.0, 1080.0),
            ),
        ];

        for (label, cocoa, expected) in cases {
            assert_eq!(cocoa_to_quartz_rect(cocoa, primary_h), expected, "{label}");
            let (cx, cy) =
                quartz_to_cocoa_origin(Vec2::new(expected.x, expected.y), expected.h, primary_h);
            assert_eq!((cx, cy), (cocoa.x, cocoa.y), "{label} round-trip");
        }
    }

    #[test]
    fn point_conversion_across_monitors() {
        let primary_h = 900.0;
        let cases = [
            ((0.0, 900.0), Vec2::new(0.0, 0.0)),
            ((0.0, 0.0), Vec2::new(0.0, 900.0)),
            ((-1200.0, 1900.0), Vec2::new(-1200.0, -1000.0)),
            ((-1200.0, 900.0), Vec2::new(-1200.0, 0.0)),
            ((1500.0, 1080.0), Vec2::new(1500.0, -180.0)),
            ((200.0, -1080.0), Vec2::new(200.0, 1980.0)),
        ];
        for ((cx, cy), expected) in cases {
            assert_eq!(cocoa_to_quartz_point(cx, cy, primary_h), expected);
        }
    }

    #[test]
    fn scale_factors() {
        assert_eq!(scale_factor(1.0), 120);
        assert_eq!(scale_factor(2.0), 240);
        assert_eq!(scale_factor(1.5), 180);
        assert_eq!(scale_factor(0.0), 120);
        assert_eq!(scale_factor(f64::NAN), 120);
    }

    #[test]
    fn filter_and_z_order() {
        let screens = [
            screen(
                1,
                "primary",
                RawRect::new(0.0, 0.0, 1440.0, 900.0),
                RawRect::new(0.0, 70.0, 1440.0, 805.0),
                2.0,
            ),
            screen(
                2,
                "upper-left",
                RawRect::new(-1200.0, 900.0, 1200.0, 800.0),
                RawRect::new(-1200.0, 900.0, 1200.0, 775.0),
                1.0,
            ),
        ];
        let windows = [
            window(
                10,
                RawRect::new(100.0, 100.0, 400.0, 300.0),
                0,
                200,
                1.0,
                Some("Terminal"),
                None,
            ),
            window(
                11,
                RawRect::new(100.0, 100.0, 400.0, 300.0),
                20,
                200,
                1.0,
                Some("Panel"),
                Some("skip layer"),
            ),
            window(
                12,
                RawRect::new(100.0, 100.0, 400.0, 300.0),
                0,
                200,
                0.1,
                Some("Ghost"),
                Some("skip alpha"),
            ),
            window(
                13,
                RawRect::new(100.0, 100.0, 80.0, 300.0),
                0,
                200,
                1.0,
                Some("Narrow"),
                None,
            ),
            window(
                14,
                RawRect::new(100.0, 100.0, 400.0, 40.0),
                0,
                200,
                1.0,
                Some("Short"),
                None,
            ),
            window(
                15,
                RawRect::new(100.0, 100.0, 400.0, 300.0),
                0,
                999,
                1.0,
                Some("tokotoko"),
                None,
            ),
            window(
                16,
                RawRect::new(100.0, 100.0, 400.0, 300.0),
                0,
                300,
                1.0,
                Some("Dock"),
                None,
            ),
            window(
                17,
                RawRect::new(100.0, 100.0, 400.0, 300.0),
                0,
                301,
                1.0,
                Some("Window Server"),
                None,
            ),
            window(
                18,
                RawRect::new(100.0, 100.0, f64::NAN, 300.0),
                0,
                200,
                1.0,
                Some("Bad"),
                None,
            ),
            window(
                10,
                RawRect::new(100.0, 100.0, 400.0, 300.0),
                0,
                200,
                1.0,
                Some("Dup"),
                None,
            ),
            window(
                20,
                RawRect::new(-1000.0, -700.0, 500.0, 400.0),
                0,
                201,
                0.11,
                None,
                None,
            ),
        ];

        let world = build_world(&screens, &windows, 999);
        assert!(!world.mission_control);
        assert_eq!(world.outputs[0].work, Rect::new(0.0, 25.0, 1440.0, 805.0));
        assert_eq!(
            world.outputs[1].rect,
            Rect::new(-1200.0, -800.0, 1200.0, 800.0)
        );
        assert_eq!(
            world.outputs[1].work,
            Rect::new(-1200.0, -775.0, 1200.0, 775.0)
        );
        assert_eq!(world.displays[0].scale, 240);
        assert_eq!(world.displays[1].scale, 120);
        assert_eq!(world.surfaces.len(), 2);
        assert_eq!(world.surfaces[0].id, 10);
        assert_eq!(world.surfaces[0].z, 1);
        assert_eq!(world.surfaces[1].id, 20);
        assert_eq!(world.surfaces[1].z, 0);
    }

    #[test]
    fn fullscreen_and_mission_control() {
        let screens = [
            screen(
                1,
                "primary",
                RawRect::new(0.0, 0.0, 1440.0, 900.0),
                RawRect::new(0.0, 70.0, 1440.0, 805.0),
                2.0,
            ),
            screen(
                2,
                "left",
                RawRect::new(-1920.0, 0.0, 1920.0, 1080.0),
                RawRect::new(-1920.0, 0.0, 1920.0, 1055.0),
                1.0,
            ),
        ];
        let maximized = [window(
            1,
            RawRect::new(0.0, 25.0, 1440.0, 805.0),
            0,
            200,
            1.0,
            Some("Editor"),
            None,
        )];
        let world = build_world(&screens, &maximized, 999);
        assert!(!world.displays[0].fullscreen);
        assert!(!world.displays[1].fullscreen);
        assert_eq!(world.surfaces.len(), 1);

        let fullscreen = [
            window(
                1,
                RawRect::new(0.0, 25.0, 1440.0, 805.0),
                0,
                200,
                1.0,
                Some("Editor"),
                None,
            ),
            window(
                2,
                RawRect::new(-1920.0, -180.0, 1920.0, 1080.0),
                0,
                201,
                1.0,
                Some("Video"),
                None,
            ),
        ];
        let world = build_world(&screens, &fullscreen, 999);
        assert!(!world.displays[0].fullscreen);
        assert!(world.displays[1].fullscreen);
        assert_eq!(world.surfaces.len(), 1);
        assert_eq!(world.surfaces[0].id, 1);

        let mc = [window(
            5,
            RawRect::new(0.0, -1.0, 1440.0, 900.0),
            20,
            300,
            1.0,
            Some("Dock"),
            None,
        )];
        assert!(build_world(&screens, &mc, 999).mission_control);
    }
}
