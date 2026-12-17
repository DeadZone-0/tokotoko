use glam::Vec2;
use smithay_client_toolkit::{
    compositor::CompositorHandler,
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent as SeatEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{Shm, ShmHandler},
};
use wayland_client::{
    delegate_noop,
    protocol::{
        wl_output::WlOutput, wl_pointer::WlPointer, wl_region::WlRegion, wl_seat::WlSeat,
        wl_surface::WlSurface,
    },
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        wp_fractional_scale_v1::{self, WpFractionalScaleV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

use crate::overlay::{PointerEvent, Surface};

pub(crate) struct Events {
    pub registry: RegistryState,
    pub seats: SeatState,
    pub outputs: OutputState,
    pub shm: Shm,
    pub surface: Option<Surface>,
    pub pointers: Vec<SeatPointer>,
    pub pointer_events: Vec<PointerEvent>,
}

pub(crate) struct SeatPointer {
    seat: WlSeat,
    pointer: WlPointer,
    position: Option<Vec2>,
}

impl Events {
    pub(crate) fn drop_surface(&mut self) {
        self.surface = None;
        for pointer in &mut self.pointers {
            if let Some(position) = pointer.position.take() {
                self.pointer_events.push(PointerEvent::Leave { position });
            }
        }
    }

    fn drop_pointer(&mut self, seat: &WlSeat) {
        if let Some(index) = self.pointers.iter().position(|entry| &entry.seat == seat) {
            let pointer = self.pointers.swap_remove(index);
            if let Some(position) = pointer.position {
                self.pointer_events.push(PointerEvent::Leave { position });
            }
            if pointer.pointer.version() >= 3 {
                pointer.pointer.release();
            }
        }
    }
}

impl CompositorHandler for Events {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: wayland_client::protocol::wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, wl: &WlSurface, _: u32) {
        if let Some(surface) = self
            .surface
            .as_mut()
            .filter(|surface| surface.layer.wl_surface() == wl)
        {
            surface.waiting = false;
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
}

impl LayerShellHandler for Events {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self
            .surface
            .as_ref()
            .is_some_and(|surface| &surface.layer == layer)
        {
            self.drop_surface();
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(surface) = self
            .surface
            .as_mut()
            .filter(|surface| &surface.layer == layer)
        {
            surface.configured = true;
        }
    }
}

impl OutputHandler for Events {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: WlOutput) {
        if self
            .surface
            .as_ref()
            .is_some_and(|surface| surface.output == output)
        {
            self.drop_surface();
        }
    }
}

impl SeatHandler for Events {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer
            && !self.pointers.iter().any(|entry| entry.seat == seat)
        {
            if let Ok(pointer) = self.seats.get_pointer(qh, &seat) {
                self.pointers.push(SeatPointer {
                    seat,
                    pointer,
                    position: None,
                });
            }
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            self.drop_pointer(&seat);
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: WlSeat) {
        self.drop_pointer(&seat);
    }
}

impl PointerHandler for Events {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        wl_pointer: &WlPointer,
        events: &[SeatEvent],
    ) {
        let Some(surface) = &self.surface else { return };
        let Some(pointer) = self
            .pointers
            .iter_mut()
            .find(|pointer| &pointer.pointer == wl_pointer)
        else {
            return;
        };
        for event in events
            .iter()
            .filter(|event| &event.surface == surface.layer.wl_surface())
        {
            let (x, y) = event.position;
            let position = Vec2::new(x as f32, y as f32) / surface.canvas_scale;
            let plain = match event.kind {
                PointerEventKind::Enter { .. } => PointerEvent::Enter { position },
                PointerEventKind::Leave { .. } => PointerEvent::Leave { position },
                PointerEventKind::Motion { time } => PointerEvent::Motion { position, time },
                PointerEventKind::Press { button, time, .. } => PointerEvent::Button {
                    position,
                    time,
                    button,
                    pressed: true,
                },
                PointerEventKind::Release { button, time, .. } => PointerEvent::Button {
                    position,
                    time,
                    button,
                    pressed: false,
                },
                PointerEventKind::Axis { .. } => continue,
            };
            pointer.position = if matches!(plain, PointerEvent::Leave { .. }) {
                None
            } else {
                Some(position)
            };
            self.pointer_events.push(plain);
        }
    }
}

impl ShmHandler for Events {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl Dispatch<WpFractionalScaleV1, WlSurface> for Events {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        wl: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if let Some(surface) = state
                .surface
                .as_mut()
                .filter(|surface| surface.layer.wl_surface() == wl && scale > 0)
            {
                surface.preferred_scale = Some(scale);
            }
        }
    }
}

impl ProvidesRegistryState for Events {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Events);
delegate_layer!(Events);
delegate_noop!(Events: ignore WlRegion);
delegate_noop!(Events: ignore WpFractionalScaleManagerV1);
delegate_noop!(Events: ignore WpViewporter);
delegate_noop!(Events: ignore WpViewport);
delegate_output!(Events);
delegate_pointer!(Events);
delegate_registry!(Events);
delegate_seat!(Events);
delegate_shm!(Events);
