use std::sync::Arc;
use std::time::Instant;

use engine::cli::{Failure, unusable};
use engine::glam::Vec2;
use engine::view::Area;
use engine::{Game, Key, Phase, UI_SHORT_SIDE};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

use crate::host::Host;
use crate::render::{Renderer, Scene};
use crate::shot::{connect, instance};

/// The number given to the mouse. It never clashes with finger numbers.
const MOUSE: u64 = u64::MAX;

struct Screen {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
}

struct Handler<G: Game> {
    host: Host<G>,
    screen: Option<Screen>,
    cursor: Vec2,
    last: Option<Instant>,
    failure: Option<Failure>,
}

/// Opens a window and runs until it is closed.
pub(crate) fn run<G: Game>(
    host: Host<G>,
    event_loop: EventLoop<()>,
) -> Result<Vec<G::Input>, Failure> {
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut handler = Handler { host, screen: None, cursor: Vec2::ZERO, last: None, failure: None };
    event_loop.run_app(&mut handler).map_err(|error| unusable("window", error))?;
    match handler.failure {
        Some(failure) => Err(failure),
        None => Ok(handler.host.inputs),
    }
}

impl Screen {
    fn open(event_loop: &ActiveEventLoop, title: &str) -> Result<Self, String> {
        let mut attributes = Window::default_attributes().with_title(title);
        // On iOS, specifying a size makes the window overflow the screen.
        if !cfg!(target_os = "ios") {
            attributes = attributes.with_inner_size(LogicalSize::new(450.0, 800.0));
        }
        let window =
            Arc::new(event_loop.create_window(attributes).map_err(|error| error.to_string())?);
        let instance = instance();
        let surface = instance.create_surface(window.clone()).map_err(|error| error.to_string())?;
        let (adapter, device, queue) = connect(&instance, Some(&surface))?;
        let size = full_size(&window);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("this GPU cannot draw to the window")?;
        let formats = surface.get_capabilities(&adapter).formats;
        config.format =
            formats.iter().copied().find(|f| *f != f.remove_srgb_suffix()).unwrap_or(config.format);
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        let renderer = Renderer::new(device, queue, config.format);
        Ok(Self { window, surface, config, renderer })
    }

    fn resize(&mut self) {
        let size = full_size(&self.window);
        self.config.width = size.width.max(1);
        self.config.height = size.height.max(1);
        self.surface.configure(self.renderer.device(), &self.config);
    }

    fn pixels(&self) -> Vec2 {
        Vec2::new(self.config.width as f32, self.config.height as f32)
    }

    /// Pixels per UI unit.
    fn density(&self) -> f32 {
        self.pixels().min_element() / UI_SHORT_SIDE
    }

    fn to_ui(&self, position: PhysicalPosition<f64>) -> Vec2 {
        let position = Vec2::new(position.x as f32, position.y as f32);
        Vec2::new(position.x, self.pixels().y - position.y) / self.density()
    }
}

impl<G: Game> Handler<G> {
    fn draw(&mut self) {
        #[expect(
            clippy::disallowed_methods,
            reason = "converted to a tick count before it reaches the state"
        )]
        let now = Instant::now();
        let elapsed = self.last.replace(now).map_or(0.0, |last| (now - last).as_secs_f32());
        let Some(screen) = &mut self.screen else { return };
        let size = screen.pixels() / screen.density();
        let insets = insets(&screen.window).map(|inset| inset / screen.density());
        let [left, top, right, bottom] = insets;
        let safe = Area { min: Vec2::new(left, bottom), max: size - Vec2::new(right, top) };
        self.host.resize(size, safe);
        self.host.advance(elapsed);

        let texture = match screen.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                screen.resize();
                return;
            }
            _ => return,
        };
        let known = screen.renderer.warnings().len();
        let scene = Scene {
            world: self.host.world(),
            assets: self.host.assets(),
            size,
            safe,
            pressed: &self.host.pressed_buttons(),
            overlays: &self.host.overlays(),
        };
        let view = texture.texture.create_view(&Default::default());
        screen.renderer.draw(&scene, &view, [screen.config.width, screen.config.height]);
        screen.window.pre_present_notify();
        screen.renderer.queue().present(texture);
        if screen.renderer.warnings().len() > known {
            eprintln!("{:#?}", screen.renderer.warnings());
        }
    }

    fn key(&mut self, code: KeyCode, down: bool) {
        if self.host.is_viewer() && down {
            match code {
                KeyCode::Comma => self.host.nudge(-1),
                KeyCode::Period => self.host.nudge(1),
                _ => {}
            }
        }
        if let Some(key) = to_key(code) {
            self.host.key(key, down);
        }
    }
}

impl<G: Game> ApplicationHandler for Handler<G> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.last = None;
        if self.screen.is_some() {
            return;
        }
        match Screen::open(event_loop, G::NAME) {
            Ok(screen) => self.screen = Some(screen),
            Err(error) => {
                eprintln!("{error}");
                self.failure = Some(unusable("window", error));
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        // On Android, the window becomes unusable when the app goes to the background.
        if cfg!(target_os = "android") {
            self.screen = None;
        }
        self.host.suspend();
        self.last = None;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(screen) = &mut self.screen else { return };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => screen.resize(),
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, event.state == ElementState::Pressed);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = screen.to_ui(position);
                self.host.pointer(MOUSE, Phase::Held, self.cursor);
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let phase = match state {
                    ElementState::Pressed => Phase::Pressed,
                    ElementState::Released => Phase::Released,
                };
                self.host.pointer(MOUSE, phase, self.cursor);
            }
            WindowEvent::Touch(touch) => {
                let position = screen.to_ui(touch.location);
                let phase = match touch.phase {
                    TouchPhase::Started => Phase::Pressed,
                    TouchPhase::Moved => Phase::Held,
                    TouchPhase::Ended | TouchPhase::Cancelled => Phase::Released,
                };
                self.host.pointer(touch.id, phase, position);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(screen) = &self.screen {
            screen.window.request_redraw();
        }
    }
}

/// The area to draw. On iOS, `inner_size` returns the area excluding the notch and the like.
fn full_size(window: &Window) -> PhysicalSize<u32> {
    if cfg!(target_os = "ios") { window.outer_size() } else { window.inner_size() }
}

/// Widths hidden by the notch and the like, in pixels: left, top, right, bottom.
fn insets(window: &Window) -> [f32; 4] {
    if cfg!(target_os = "ios") {
        let (outer, inner) = (window.outer_size(), window.inner_size());
        let start = window.inner_position().unwrap_or_default();
        let origin = window.outer_position().unwrap_or_default();
        let (left, top) = ((start.x - origin.x) as f32, (start.y - origin.y) as f32);
        let right = outer.width as f32 - inner.width as f32 - left;
        let bottom = outer.height as f32 - inner.height as f32 - top;
        return [left, top, right, bottom].map(|inset| inset.max(0.0));
    }
    platform_insets(window)
}

#[cfg(target_os = "android")]
fn platform_insets(window: &Window) -> [f32; 4] {
    use winit::platform::android::WindowExtAndroid;
    let (size, content) = (window.inner_size(), window.content_rect());
    let (width, height) = (size.width as i32, size.height as i32);
    // Right after launch the area is not known yet and 0 is returned.
    if content.right <= content.left || content.bottom <= content.top {
        return [0.0; 4];
    }
    [content.left, content.top, width - content.right, height - content.bottom]
        .map(|inset| inset.max(0) as f32)
}

#[cfg(not(target_os = "android"))]
fn platform_insets(_: &Window) -> [f32; 4] {
    [0.0; 4]
}

fn to_key(code: KeyCode) -> Option<Key> {
    Some(match code {
        KeyCode::ArrowUp => Key::Up,
        KeyCode::ArrowDown => Key::Down,
        KeyCode::ArrowLeft => Key::Left,
        KeyCode::ArrowRight => Key::Right,
        KeyCode::Space => Key::Space,
        KeyCode::Enter => Key::Enter,
        KeyCode::Escape => Key::Escape,
        other => {
            // Use the last character of names like `KeyA` and `Digit1`.
            let name = format!("{other:?}");
            let (_, last) = name.split_at_checked(name.len() - 1)?;
            let known = name == format!("Key{last}") || name == format!("Digit{last}");
            Key::Char(last.chars().next().filter(|_| known)?)
        }
    })
}
