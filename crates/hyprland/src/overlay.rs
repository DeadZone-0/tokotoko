use std::io::ErrorKind;

use anyhow::{ensure, Context, Result};
use glam::Vec2;
use smithay_client_toolkit::{
    compositor::CompositorState,
    output::{OutputInfo, OutputState},
    registry::RegistryState,
    seat::SeatState,
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface},
        WaylandSurface,
    },
    shm::{
        slot::{Buffer, SlotPool},
        Shm,
    },
};
use tiny_skia::Pixmap;
use tokotoko_core::geom::Rect;
use wayland_client::{
    backend::WaylandError,
    globals::registry_queue_init,
    protocol::{wl_output::WlOutput, wl_region::WlRegion, wl_shm, wl_surface::WlSurface},
    Connection, EventQueue, Proxy, QueueHandle,
};

use crate::events::Events;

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

pub struct Overlay {
    queue: EventQueue<Events>,
    events: Events,
    compositor: CompositorState,
    shell: LayerShell,
    frame: Option<Frame>,
    buffers: Option<Buffers>,
    pixels_changed: bool,
}

struct Frame {
    size: [u32; 2],
    rgba: Vec<u8>,
    hitbox: Option<[i32; 4]>,
    canvas_scale: f32,
}

struct Buffers {
    size: [u32; 2],
    pool: SlotPool,
    pair: [Buffer; 2],
    next: usize,
}

pub(crate) struct Surface {
    pub layer: LayerSurface,
    pub output: WlOutput,
    size: [u32; 2],
    pub configured: bool,
    pub waiting: bool,
    pub canvas_scale: f32,
    origin: [i32; 2],
    hitbox: Option<[i32; 4]>,
}

impl Overlay {
    pub fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init(&conn)?;
        let qh = queue.handle();
        let compositor = CompositorState::bind(&globals, &qh).context("bind wl_compositor")?;
        let shell = LayerShell::bind(&globals, &qh).context("bind wlr layer shell")?;
        let shm = Shm::bind(&globals, &qh).context("bind wl_shm")?;
        let mut events = Events {
            registry: RegistryState::new(&globals),
            seats: SeatState::new(&globals, &qh),
            outputs: OutputState::new(&globals, &qh),
            shm,
            surface: None,
            pointers: Vec::new(),
            pointer_events: Vec::new(),
        };
        queue.roundtrip(&mut events)?;
        Ok(Self {
            queue,
            events,
            compositor,
            shell,
            frame: None,
            buffers: None,
            pixels_changed: false,
        })
    }

    pub fn outputs(&self) -> impl Iterator<Item = (WlOutput, OutputInfo)> + '_ {
        self.events.outputs.outputs().filter_map(|output| {
            let info = self.events.outputs.info(&output)?;
            Some((output, info))
        })
    }

    pub fn dispatch(&mut self) -> Result<Vec<PointerEvent>> {
        self.queue.dispatch_pending(&mut self.events)?;
        flush(&self.queue)?;
        if let Some(read) = self.queue.prepare_read() {
            match read.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.queue.dispatch_pending(&mut self.events)?;
        Ok(std::mem::take(&mut self.events.pointer_events))
    }

    pub fn set_frame(&mut self, pixmap: &Pixmap, hitbox: Rect, canvas_scale: f32) -> Result<()> {
        ensure!(
            canvas_scale.is_finite() && canvas_scale > 0.0,
            "invalid canvas scale"
        );
        let size = [pixmap.width(), pixmap.height()];
        let hitbox = input_bounds(hitbox, canvas_scale, size);
        match &mut self.frame {
            Some(frame) if frame.size == size => {
                if frame.rgba != pixmap.data() {
                    frame.rgba.copy_from_slice(pixmap.data());
                    self.pixels_changed = true;
                }
                frame.hitbox = hitbox;
                frame.canvas_scale = canvas_scale;
            }
            _ => {
                self.frame = Some(Frame {
                    size,
                    rgba: pixmap.data().to_vec(),
                    hitbox,
                    canvas_scale,
                });
                self.pixels_changed = true;
            }
        }
        Ok(())
    }

    pub fn present(&mut self, origin_local: Vec2, output: &WlOutput) -> Result<()> {
        ensure!(origin_local.is_finite(), "invalid overlay origin");
        ensure!(
            self.events.outputs.outputs().any(|known| &known == output),
            "unknown wayland output"
        );
        let frame = self.frame.as_ref().context("overlay has no frame")?;
        let origin = [origin_local.x.round() as i32, origin_local.y.round() as i32];
        let qh = self.queue.handle();

        if self
            .events
            .surface
            .as_ref()
            .is_none_or(|surface| &surface.output != output || surface.size != frame.size)
        {
            self.events.drop_surface();
            self.events.surface = Some(self.create_surface(output, frame, origin, &qh));
            self.pixels_changed = true;
        }

        let surface = self.events.surface.as_mut().expect("overlay surface");
        if !surface.configured || surface.waiting {
            return flush(&self.queue);
        }
        if !self.pixels_changed && surface.origin == origin && surface.hitbox == frame.hitbox {
            surface.canvas_scale = frame.canvas_scale;
            return Ok(());
        }
        let wl = surface.layer.wl_surface();
        if self.pixels_changed {
            if self
                .buffers
                .as_ref()
                .is_none_or(|buffers| buffers.size != frame.size)
            {
                self.buffers = Some(Buffers::new(frame.size, &self.events.shm)?);
            }
            let buffers = self.buffers.as_mut().expect("overlay buffers");
            if !buffers.attach(wl, &frame.rgba)? {
                return Ok(());
            }
            if wl.version() >= 4 {
                wl.damage_buffer(0, 0, frame.size[0] as i32, frame.size[1] as i32);
            } else {
                wl.damage(0, 0, frame.size[0] as i32, frame.size[1] as i32);
            }
            self.pixels_changed = false;
        }
        if surface.origin != origin {
            surface.layer.set_margin(origin[1], 0, 0, origin[0]);
            surface.origin = origin;
        }
        if surface.hitbox != frame.hitbox {
            input_region(&self.compositor, &qh, wl, frame.hitbox);
            surface.hitbox = frame.hitbox;
        }
        surface.canvas_scale = frame.canvas_scale;
        wl.frame(&qh, wl.clone());
        surface.waiting = true;
        surface.layer.commit();
        flush(&self.queue)
    }

    pub fn hide(&mut self) -> Result<()> {
        if let Some(surface) = &self.events.surface {
            let wl = surface.layer.wl_surface();
            input_region(&self.compositor, &self.queue.handle(), wl, None);
            wl.attach(None, 0, 0);
            surface.layer.commit();
        }
        self.events.drop_surface();
        flush(&self.queue)
    }

    fn create_surface(
        &self,
        output: &WlOutput,
        frame: &Frame,
        origin: [i32; 2],
        qh: &QueueHandle<Events>,
    ) -> Surface {
        let wl = self.compositor.create_surface(qh);
        let layer =
            self.shell
                .create_layer_surface(qh, wl, Layer::Overlay, Some("perch"), Some(output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(frame.size[0], frame.size[1]);
        layer.set_margin(origin[1], 0, 0, origin[0]);
        input_region(&self.compositor, qh, layer.wl_surface(), frame.hitbox);
        layer.commit();
        Surface {
            layer,
            output: output.clone(),
            size: frame.size,
            configured: false,
            waiting: false,
            canvas_scale: frame.canvas_scale,
            origin,
            hitbox: frame.hitbox,
        }
    }
}

impl Buffers {
    fn new(size: [u32; 2], shm: &Shm) -> Result<Self> {
        let [w, h] = size;
        let stride = i32::try_from(u64::from(w) * 4)?;
        let height = i32::try_from(h)?;
        let len = u64::try_from(stride)? * u64::from(h);
        // SlotPool rounds each slot up to 64 bytes.
        let pool_size =
            i32::try_from(2 * len.next_multiple_of(64)).context("overlay buffers too large")?;
        let mut pool = SlotPool::new(pool_size as usize, shm)?;
        let mut create = || {
            pool.create_buffer(w as i32, height, stride, wl_shm::Format::Argb8888)
                .map(|(buffer, _)| buffer)
        };
        let pair = [create()?, create()?];
        Ok(Self {
            size,
            pool,
            pair,
            next: 0,
        })
    }

    fn attach(&mut self, surface: &WlSurface, rgba: &[u8]) -> Result<bool> {
        for index in [self.next, 1 - self.next] {
            let buffer = &self.pair[index];
            if let Some(canvas) = self.pool.canvas(buffer) {
                for (src, dst) in rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(canvas.as_chunks_mut::<4>().0)
                {
                    *dst = [src[2], src[1], src[0], src[3]];
                }
                buffer.attach_to(surface)?;
                self.next = 1 - index;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn input_bounds(rect: Rect, scale: f32, size: [u32; 2]) -> Option<[i32; 4]> {
    let [width, height] = size;
    let x = (rect.x * scale).floor().clamp(0.0, width as f32) as i32;
    let y = (rect.y * scale).floor().clamp(0.0, height as f32) as i32;
    let right = (rect.right() * scale).ceil().clamp(0.0, width as f32) as i32;
    let bottom = (rect.bottom() * scale).ceil().clamp(0.0, height as f32) as i32;
    (rect.w > 0.0 && rect.h > 0.0 && right > x && bottom > y).then_some([
        x,
        y,
        right - x,
        bottom - y,
    ])
}

fn input_region(
    compositor: &CompositorState,
    qh: &QueueHandle<Events>,
    surface: &WlSurface,
    rect: Option<[i32; 4]>,
) {
    let region: WlRegion = compositor.wl_compositor().create_region(qh, ());
    if let Some([x, y, w, h]) = rect {
        region.add(x, y, w, h);
    }
    surface.set_input_region(Some(&region));
    region.destroy();
}

fn flush(queue: &EventQueue<Events>) -> Result<()> {
    match queue.flush() {
        Ok(()) => Ok(()),
        Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => Ok(()),
        Err(error) => Err(error.into()),
    }
}
