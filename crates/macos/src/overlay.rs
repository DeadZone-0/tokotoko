use std::{
    cell::RefCell,
    path::PathBuf,
    ptr::{self, NonNull},
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{ensure, Context, Result};
use block2::RcBlock;
use glam::Vec2;
use objc2::{
    rc::{autoreleasepool, Retained},
    runtime::AnyObject,
    MainThreadOnly,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSFloatingWindowLevel, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::CFData;
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_foundation::{
    MainThreadMarker, NSDate, NSDefaultRunLoopMode, NSPoint, NSRect, NSSize, NSTimer,
};
use objc2_quartz_core::{CALayer, CATransaction};
use tiny_skia::Pixmap;
use tokotoko_core::{geom::Rect, pointer::PointerEvent};

use crate::{
    convert::{cocoa_to_quartz_point, quartz_to_cocoa_origin},
    menu::Menu,
    world::Snapshot,
};

const TIMER_EVENT: i16 = 1001;

fn pointer(primary_height: f64) -> Vec2 {
    let mouse = NSEvent::mouseLocation();
    cocoa_to_quartz_point(mouse.x, mouse.y, primary_height)
}

pub enum Event {
    Pointer(PointerEvent, Vec2),
    Drag(Vec2, Instant),
    Pause(bool),
    PickPet(PathBuf),
    Quit,
}

struct Input {
    primary_height: f64,
    origin: Vec2,
    hitbox: Rect,
    scale: f32,
    visible: bool,
    inside: bool,
    pressed: bool,
    events: Vec<Event>,
}

impl Input {
    fn emit(&mut self, event: PointerEvent) {
        self.events.push(Event::Pointer(event, self.origin));
    }

    fn sync(&mut self, window: &NSWindow, global: Vec2) {
        let point = (global - self.origin) / self.scale;
        let inside = self.visible && self.hitbox.contains(point);
        if !self.pressed && inside != self.inside {
            self.inside = inside;
            if inside {
                self.emit(PointerEvent::Enter { position: point });
            } else {
                self.emit(PointerEvent::Leave { position: point });
            }
        }
        let ignore = !self.visible || (!inside && !self.pressed);
        if window.ignoresMouseEvents() != ignore {
            window.setIgnoresMouseEvents(ignore);
        }
    }

    fn event(&mut self, window: &NSWindow, event: &NSEvent) {
        if event.windowNumber() != window.windowNumber() && !self.pressed {
            return;
        }
        let kind = event.r#type();
        let global = if event.windowNumber() == window.windowNumber()
            && matches!(
                kind,
                NSEventType::LeftMouseDown
                    | NSEventType::RightMouseDown
                    | NSEventType::LeftMouseUp
                    | NSEventType::RightMouseUp
            ) {
            let point = event.locationInWindow();
            self.origin
                + Vec2::new(
                    point.x as f32,
                    (window.frame().size.height - point.y) as f32,
                )
        } else {
            pointer(self.primary_height)
        };
        self.sync(window, global);
        let position = (global - self.origin) / self.scale;
        let time = ((event.timestamp() * 1000.0) as u64) as u32;
        match kind {
            NSEventType::MouseMoved | NSEventType::LeftMouseDragged
                if self.inside || self.pressed =>
            {
                self.emit(PointerEvent::Motion { position, time });
                if self.pressed {
                    self.events.push(Event::Drag(global, Instant::now()));
                }
            }
            NSEventType::LeftMouseDown | NSEventType::RightMouseDown if self.inside => {
                let button = if kind == NSEventType::LeftMouseDown {
                    self.pressed = true;
                    0x110
                } else {
                    0x111
                };
                self.emit(PointerEvent::Button {
                    position,
                    time,
                    button,
                    pressed: true,
                });
            }
            NSEventType::LeftMouseUp if self.pressed => {
                self.pressed = false;
                self.emit(PointerEvent::Button {
                    position,
                    time,
                    button: 0x110,
                    pressed: false,
                });
                self.sync(window, global);
            }
            NSEventType::RightMouseUp if self.inside => {
                self.emit(PointerEvent::Button {
                    position,
                    time,
                    button: 0x111,
                    pressed: false,
                });
            }
            _ => {}
        }
    }
}

pub struct Overlay {
    app: Retained<NSApplication>,
    window: Retained<NSWindow>,
    input: Rc<RefCell<Input>>,
    monitor: Option<Retained<AnyObject>>,
    menu: Menu,
    size: [u32; 2],
}

impl Overlay {
    pub fn connect() -> Result<Self> {
        let mtm = MainThreadMarker::new().context("appkit requires the main thread")?;
        let primary_height = Snapshot::read()?.primary_height;
        let app = NSApplication::sharedApplication(mtm);
        ensure!(
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory),
            "set accessory activation policy"
        );
        app.finishLaunching();

        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::ZERO, NSSize::new(1.0, 1.0)),
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setLevel(NSFloatingWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        let view = NSView::new(mtm);
        view.setLayer(Some(&CALayer::layer()));
        view.setWantsLayer(true);
        window.setContentView(Some(&view));
        window.setAcceptsMouseMovedEvents(true);
        window.setIgnoresMouseEvents(true);
        let input = Rc::new(RefCell::new(Input {
            primary_height,
            origin: Vec2::ZERO,
            hitbox: Rect::new(0.0, 0.0, 0.0, 0.0),
            scale: 1.0,
            visible: false,
            inside: false,
            pressed: false,
            events: Vec::new(),
        }));
        // Global mouse monitors run on the main thread.
        let monitor_input = input.clone();
        let monitor_window = window.clone();
        let block = RcBlock::new(move |_: NonNull<NSEvent>| {
            let mut input = monitor_input.borrow_mut();
            let point = pointer(input.primary_height);
            input.sync(&monitor_window, point);
        });
        let monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            NSEventMask::MouseMoved
                | NSEventMask::LeftMouseDragged
                | NSEventMask::RightMouseDragged,
            &block,
        );
        let menu = Menu::new(mtm);
        Ok(Self {
            app,
            window,
            input,
            monitor,
            menu,
            size: [1, 1],
        })
    }

    pub fn set_primary_height(&mut self, height: f64) {
        self.input.borrow_mut().primary_height = height;
    }

    pub fn poll(&mut self, timeout: Duration) -> Vec<Event> {
        autoreleasepool(|_| {
            let past = NSDate::distantPast();
            let deadline = NSDate::dateWithTimeIntervalSinceNow(timeout.as_secs_f64() + 0.01);
            let timer = (!timeout.is_zero()).then(|| {
                let wake = RcBlock::new(|_: NonNull<NSTimer>| {
                    if let Some(mtm) = MainThreadMarker::new() {
                        if let Some(event) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                            NSEventType::ApplicationDefined, NSPoint::ZERO, NSEventModifierFlags::empty(),
                            0.0, 0, None, TIMER_EVENT, 0, 0,
                        ) {
                            NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false);
                        }
                    }
                });
                unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(timeout.as_secs_f64(), false, &wake) }
            });
            let first_deadline = if timer.is_some() { &*deadline } else { &*past };
            let mut until = first_deadline;
            while let Some(event) = self.app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(until),
                unsafe { NSDefaultRunLoopMode },
                true,
            ) {
                self.input.borrow_mut().event(&self.window, &event);
                if event.r#type() != NSEventType::ApplicationDefined
                    || event.subtype().0 != TIMER_EVENT
                {
                    self.app.sendEvent(&event);
                }
                until = &past;
            }
            if let Some(timer) = timer {
                timer.invalidate();
            }
            let mut input = self.input.borrow_mut();
            let point = pointer(input.primary_height);
            input.sync(&self.window, point);
            let mut events = std::mem::take(&mut input.events);
            self.menu.drain(&mut events);
            events
        })
    }

    pub fn set_frame(
        &mut self,
        pixmap: &Pixmap,
        hitbox: Rect,
        scale: f32,
        size: [u32; 2],
        backing_scale: u32,
    ) -> Result<()> {
        autoreleasepool(|_| {
            let data = CFData::from_bytes(pixmap.data());
            let provider =
                CGDataProvider::with_cf_data(Some(&data)).context("create image provider")?;
            let colors = CGColorSpace::new_device_rgb().context("create rgb color space")?;
            let image = unsafe {
                CGImage::new(
                    pixmap.width() as usize,
                    pixmap.height() as usize,
                    8,
                    32,
                    pixmap.width() as usize * 4,
                    Some(&colors),
                    CGBitmapInfo(
                        CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
                    ),
                    Some(&provider),
                    ptr::null(),
                    false,
                    CGColorRenderingIntent::RenderingIntentDefault,
                )
            }
            .context("create pet image")?;
            if self.size != size {
                self.window
                    .setContentSize(NSSize::new(size[0] as f64, size[1] as f64));
                self.size = size;
            }
            let layer = self
                .window
                .contentView()
                .and_then(|view| view.layer())
                .context("missing view layer")?;
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            layer.setFrame(NSRect::new(
                NSPoint::ZERO,
                NSSize::new(size[0] as f64, size[1] as f64),
            ));
            layer.setContentsScale(backing_scale as f64 / 120.0);
            // CALayer accepts a CGImage as its contents and retains it.
            unsafe { layer.setContents(Some(&*((&*image as *const CGImage).cast::<AnyObject>()))) };
            CATransaction::commit();
            let mut input = self.input.borrow_mut();
            input.hitbox = hitbox;
            input.scale = scale;
            Ok(())
        })
    }

    pub fn present(&mut self, origin: Vec2) {
        let primary_height = self.input.borrow().primary_height;
        let (x, y) = quartz_to_cocoa_origin(origin, self.size[1] as f32, primary_height);
        self.window.setFrameOrigin(NSPoint::new(x, y));
        if !self.window.isVisible() {
            self.window.orderFrontRegardless();
        }
        let mut input = self.input.borrow_mut();
        input.origin = origin;
        input.visible = true;
        let point = pointer(input.primary_height);
        input.sync(&self.window, point);
    }

    pub fn hide(&mut self) {
        let mut input = self.input.borrow_mut();
        input.visible = false;
        input.pressed = false;
        let point = pointer(input.primary_height);
        input.sync(&self.window, point);
        drop(input);
        self.window.orderOut(None);
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        if let Some(monitor) = self.monitor.take() {
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        self.window.orderOut(None);
    }
}
