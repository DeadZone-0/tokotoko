ccccuse glam::Vec2;

#[derive(Debug)]
pub enum PointerEvent {
    Enter {
        position: Vec2,
    },
    Leave {
        position: Vec2,
    },
    Motion {
        position: Vec2,
        time: u32,
    },
    Button {
        position: Vec2,
        time: u32,
        button: u32,
        pressed: bool,
    },
}
