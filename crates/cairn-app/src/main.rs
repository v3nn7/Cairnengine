use anyhow::Result;
use cairn_core::{CameraInput, FlyCamera, ProjectManifest, Scene, Time};
use cairn_render::{DepthTexture, GpuContext, SceneRenderer};
use glam::Vec2;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

fn parse_project_arg() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--project" {
            return args.next().map(PathBuf::from);
        }
        if let Some(rest) = arg.strip_prefix("--project=") {
            return Some(PathBuf::from(rest));
        }
    }
    None
}

fn load_scene_from_project(project_path: Option<PathBuf>) -> (String, Scene) {
    if let Some(path) = project_path {
        match ProjectManifest::load(&path) {
            Ok(manifest) => {
                let root = if path.is_dir() {
                    path
                } else {
                    path.parent().unwrap_or(&path).to_path_buf()
                };
                let scene_path = root.join(&manifest.entry_scene);
                match Scene::load(&scene_path) {
                    Ok(scene) => {
                        log::info!("Loaded project '{}' from {}", manifest.name, scene_path.display());
                        return (format!("Cairn Runtime — {}", manifest.name), scene);
                    }
                    Err(err) => {
                        log::warn!("Failed to load scene '{}': {err:#}. Using default scene.", scene_path.display());
                    }
                }
            }
            Err(err) => {
                log::warn!("Failed to load project manifest: {err:#}. Using default scene.");
            }
        }
    }
    ("Cairn Runtime — Standalone".to_string(), Scene::default_demo())
}

struct AppState {
    window: Arc<Window>,
    gpu: GpuContext,
    depth: DepthTexture,
    renderer: SceneRenderer,
    camera: FlyCamera,
    scene: Scene,
    time: Time,
    pressed_keys: HashSet<KeyCode>,
    right_mouse_down: bool,
    mouse_delta: Vec2,
}

struct CairnApp {
    title: String,
    scene: Scene,
    state: Option<AppState>,
}

impl ApplicationHandler for CairnApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let attrs = Window::default_attributes()
            .with_title(&self.title)
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));

        let gpu = GpuContext::new(window.clone()).expect("init GPU context");
        let depth = DepthTexture::new(
            &gpu.device,
            gpu.surface_config.width,
            gpu.surface_config.height,
            "Cairn App Depth",
        );
        let renderer = SceneRenderer::new(&gpu.device, gpu.surface_format());

        self.state = Some(AppState {
            window,
            gpu,
            depth,
            renderer,
            camera: FlyCamera::default(),
            scene: self.scene.clone(),
            time: Time::new(),
            pressed_keys: HashSet::new(),
            right_mouse_down: false,
            mouse_delta: Vec2::ZERO,
        });
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        if let Some(state) = &mut self.state {
            if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
                if state.right_mouse_down {
                    state.mouse_delta += Vec2::new(dx as f32, dy as f32);
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(state) = &mut self.state else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(new_size) => {
                state.gpu.resize(new_size.width, new_size.height);
                state.depth = DepthTexture::new(
                    &state.gpu.device,
                    new_size.width.max(1),
                    new_size.height.max(1),
                    "Cairn App Depth",
                );
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button: MouseButton::Right,
                ..
            } => {
                state.right_mouse_down = btn_state == ElementState::Pressed;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => {
                            if code == KeyCode::Escape {
                                event_loop.exit();
                            }
                            state.pressed_keys.insert(code);
                        }
                        ElementState::Released => {
                            state.pressed_keys.remove(&code);
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let dt = state.time.tick();
                let cam_input = CameraInput {
                    forward: state.pressed_keys.contains(&KeyCode::KeyW),
                    backward: state.pressed_keys.contains(&KeyCode::KeyS),
                    left: state.pressed_keys.contains(&KeyCode::KeyA),
                    right: state.pressed_keys.contains(&KeyCode::KeyD),
                    up: state.pressed_keys.contains(&KeyCode::KeyE)
                        || state.pressed_keys.contains(&KeyCode::Space),
                    down: state.pressed_keys.contains(&KeyCode::KeyQ)
                        || state.pressed_keys.contains(&KeyCode::ControlLeft),
                    boost: state.pressed_keys.contains(&KeyCode::ShiftLeft),
                    mouse_delta: state.mouse_delta,
                };
                state.mouse_delta = Vec2::ZERO;
                state.camera.update(&cam_input, dt);

                let frame = match state.gpu.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                        let size = state.window.inner_size();
                        state.gpu.resize(size.width, size.height);
                        return;
                    }
                    wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                        return;
                    }
                    other => {
                        log::error!("Surface error: {other:?}");
                        event_loop.exit();
                        return;
                    }
                };

                let view = frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let mut encoder =
                    state
                        .gpu
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("Cairn App Encoder"),
                        });

                state.renderer.render_to_view(
                    &state.gpu.device,
                    &state.gpu.queue,
                    &mut encoder,
                    &view,
                    &state.depth.view,
                    state.gpu.surface_config.width,
                    state.gpu.surface_config.height,
                    &state.camera,
                    &state.scene,
                );

                state.gpu.queue.submit(Some(encoder.finish()));
                state.gpu.queue.present(frame);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let project_arg = parse_project_arg();
    let (title, scene) = load_scene_from_project(project_arg);

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnApp {
        title,
        scene,
        state: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
