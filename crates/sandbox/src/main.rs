mod scene;

use std::{
    fs,
    num::NonZeroU32,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{anyhow, ensure, Context, Result};
use glam::Vec2;
use scene::{draw_scene, step_simulation, Scene, MODES, STEP};
use tiny_skia::Pixmap;
use tokotoko_core::{
    anim::{Animator, Kinematics},
    config::Config,
    rig::Rig,
};
use tokotoko_render::{Atlas, Renderer};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

const SIZE: Vec2 = Vec2::new(960.0, 640.0);

struct Display {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    frame: Option<Pixmap>,
}

struct Sandbox {
    display: Option<Display>,
    rig: Rig,
    renderer: Renderer,
    scene: Scene,
    config: Config,
    draw_interval: Duration,
    next_step: Instant,
    next_draw: Instant,
    error: Option<anyhow::Error>,
}

fn main() -> Result<()> {
    let (path, config) = read_config()?;
    let rig_path = path.join("rig.toml");
    let input =
        fs::read_to_string(&rig_path).with_context(|| format!("read {}", rig_path.display()))?;
    let mut rig =
        Rig::from_toml(&input).with_context(|| format!("parse {}", rig_path.display()))?;
    rig.scale *= config.scale;
    let renderer = Renderer::new(&rig, Atlas::load(&rig, &path)?)?;
    let now = Instant::now();
    let mut sandbox = Sandbox {
        display: None,
        rig,
        renderer,
        scene: Scene::new(SIZE, &config),
        draw_interval: Duration::from_secs_f64(1.0 / f64::from(config.fps_limit))
            .max(Duration::from_nanos(1)),
        config,
        next_step: now,
        next_draw: now,
        error: None,
    };
    EventLoop::new()?.run_app(&mut sandbox)?;
    if let Some(error) = sandbox.error {
        return Err(error);
    }
    Ok(())
}

fn read_config() -> Result<(PathBuf, Config)> {
    let mut args = std::env::args_os().skip(1);
    let mut pack = None;
    let mut config = None;
    while let Some(arg) = args.next() {
        if arg == "--config" {
            ensure!(config.is_none(), "only one config path is supported");
            let path = PathBuf::from(args.next().context("missing path after --config")?);
            let input =
                fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
            config = Some(
                Config::from_toml(&input).with_context(|| format!("parse {}", path.display()))?,
            );
        } else {
            ensure!(pack.is_none(), "only one pet pack path is supported");
            pack = Some(PathBuf::from(arg));
        }
    }
    let config = config.unwrap_or_default();
    Ok((pack.unwrap_or_else(|| config.pet_path.clone()), config))
}

impl Display {
    fn open(event_loop: &ActiveEventLoop) -> Result<Self> {
        let window = Rc::new(
            event_loop.create_window(
                Window::default_attributes()
                    .with_title("tokotoko sandbox")
                    .with_inner_size(LogicalSize::new(SIZE.x, SIZE.y))
                    .with_min_inner_size(LogicalSize::new(420, 300)),
            )?,
        );
        let context = softbuffer::Context::new(window.clone())
            .map_err(|error| anyhow!("open display: {error}"))?;
        let surface = softbuffer::Surface::new(&context, window.clone())
            .map_err(|error| anyhow!("open surface: {error}"))?;
        Ok(Self {
            window,
            surface,
            frame: None,
        })
    }
}

impl Sandbox {
    fn draw(&mut self) -> Result<()> {
        let Some(display) = &mut self.display else {
            return Ok(());
        };
        let size = display.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return Ok(());
        };
        if display
            .frame
            .as_ref()
            .is_none_or(|frame| (frame.width(), frame.height()) != (size.width, size.height))
        {
            display
                .surface
                .resize(width, height)
                .map_err(|error| anyhow!("resize surface: {error}"))?;
            display.frame =
                Some(Pixmap::new(size.width, size.height).context("invalid frame size")?);
        }
        let frame = display.frame.as_mut().expect("frame allocated");
        let scale = display.window.scale_factor() as f32;
        draw_scene(
            frame,
            &self.scene,
            &self.rig,
            self.scene.animator.pose(),
            &mut self.renderer,
            scale,
        );
        let mut buffer = display
            .surface
            .buffer_mut()
            .map_err(|error| anyhow!("get buffer: {error}"))?;
        for (target, pixel) in buffer.iter_mut().zip(frame.pixels()) {
            *target = (u32::from(pixel.red()) << 16)
                | (u32::from(pixel.green()) << 8)
                | u32::from(pixel.blue());
        }
        display.window.pre_present_notify();
        buffer
            .present()
            .map_err(|error| anyhow!("present frame: {error}"))
    }

    fn key(&mut self, key: PhysicalKey, state: ElementState, repeat: bool) {
        let PhysicalKey::Code(key) = key else { return };
        let pressed = state.is_pressed();
        match key {
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::ArrowDown | KeyCode::ArrowUp
                if !self.scene.manual =>
            {
                return
            }
            KeyCode::ArrowLeft => self.scene.left = pressed,
            KeyCode::ArrowRight => self.scene.right = pressed,
            KeyCode::ArrowDown => self.scene.run = pressed,
            KeyCode::ArrowUp => self.scene.jump |= pressed && !repeat,
            _ => {
                if pressed && !repeat {
                    self.preview_key(key);
                }
                return;
            }
        }
        self.scene.mode = None;
    }

    fn preview_key(&mut self, key: KeyCode) {
        let mode = match key {
            KeyCode::Digit1 => 0,
            KeyCode::Digit2 => 1,
            KeyCode::Digit3 => 2,
            KeyCode::Digit4 => 3,
            KeyCode::Digit5 => 4,
            KeyCode::Digit6 => 5,
            KeyCode::Digit7 => 6,
            KeyCode::Space => {
                self.scene.paused = !self.scene.paused;
                return;
            }
            KeyCode::KeyD => {
                self.scene.debug = !self.scene.debug;
                return;
            }
            KeyCode::KeyM => {
                self.scene.manual = !self.scene.manual;
                self.scene.left = false;
                self.scene.right = false;
                self.scene.run = false;
                self.scene.jump = false;
                self.scene.mode = None;
                if let Some(display) = &self.display {
                    let title = if self.scene.manual {
                        "tokotoko sandbox (manual)"
                    } else {
                        "tokotoko sandbox"
                    };
                    display.window.set_title(title);
                }
                return;
            }
            KeyCode::KeyR => {
                self.scene = Scene::new(self.scene.size, &self.config);
                if let Some(display) = &self.display {
                    display.window.set_title("tokotoko sandbox");
                }
                return;
            }
            _ => return,
        };
        self.scene.mode = Some(mode);
        if self.scene.paused {
            self.scene.animator = Animator::default();
            self.scene
                .animator
                .update(0.0, &self.rig, MODES[mode], &Kinematics::default());
        }
    }
}

impl ApplicationHandler for Sandbox {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.display.is_some() {
            return;
        }
        match Display::open(event_loop) {
            Ok(display) => {
                let size = display
                    .window
                    .inner_size()
                    .to_logical::<f32>(display.window.scale_factor());
                if size.width > 0.0 && size.height > 0.0 {
                    self.scene = Scene::new(Vec2::new(size.width, size.height), &self.config);
                }
                self.display = Some(display);
                self.next_step = Instant::now();
                self.next_draw = self.next_step;
            }
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(display) = &self.display else { return };
        if id != display.window.id() {
            return;
        }
        let scale = display.window.scale_factor();
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                let size = size.to_logical::<f32>(scale);
                if size.width > 0.0 && size.height > 0.0 {
                    self.scene.resize(Vec2::new(size.width, size.height));
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let size = display.window.inner_size().to_logical::<f32>(scale);
                if size.width > 0.0 && size.height > 0.0 {
                    self.scene.resize(Vec2::new(size.width, size.height));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let position = position.to_logical::<f32>(scale);
                self.scene
                    .move_cursor(Vec2::new(position.x, position.y), Instant::now());
            }
            WindowEvent::CursorLeft { .. } => self.scene.cursor = None,
            WindowEvent::Focused(false) => {
                self.scene.left = false;
                self.scene.right = false;
                self.scene.run = false;
                self.scene.jump = false;
                self.scene.release(Instant::now());
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => self.scene.press(&self.rig, Instant::now()),
                ElementState::Released => self.scene.release(Instant::now()),
            },
            WindowEvent::KeyboardInput { event, .. } => {
                self.key(event.physical_key, event.state, event.repeat);
            }
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.draw() {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(display) = &self.display else { return };
        let now = Instant::now();
        if self.scene.paused {
            self.next_step = now + STEP;
        } else {
            step_simulation(&mut self.scene, &self.rig, &mut self.next_step, now);
        }
        if self.next_draw <= now {
            display.window.request_redraw();
            self.next_draw += self.draw_interval;
            if self.next_draw <= now {
                self.next_draw = now + self.draw_interval;
            }
        }
        let wake = if self.scene.paused {
            self.next_draw
        } else {
            self.next_step.min(self.next_draw)
        };
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}
