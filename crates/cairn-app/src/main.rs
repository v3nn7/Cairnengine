mod net_server;
mod sim_articulation;
mod sim_audio;
mod sim_world;
mod sim_world_snapshot;

use anyhow::Result;
use cairn_base::Time;
use cairn_dynamics::PhysicsWorld;
use cairn_scene::{CameraInput, FlyCamera, PlayEvent, PlayInput, PlaySession, Scene};
use cairn_tools::{CarinProjectBundle, CepakArchive, ProjectManifest};

use cairn_render::{DepthTexture, GpuContext, SceneRenderer, ShadingMode};
use glam::Vec2;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

struct CliArgs {
    project: Option<PathBuf>,
    scene: Option<PathBuf>,
    carin: Option<PathBuf>,
    cepak: Option<PathBuf>,
    key: Option<String>,
    screenshot: Option<PathBuf>,
    /// Headless play-session frame count. `None` keeps the windowed runtime.
    simulate: Option<u32>,
    report_bodies: bool,
    audio_out: Option<PathBuf>,
    world_sim: Option<PathBuf>,
}

fn parse_cli_args_from<I>(args: I) -> CliArgs
where
    I: IntoIterator<Item = String>,
{
    let mut out = CliArgs {
        project: None,
        scene: None,
        carin: None,
        cepak: None,
        key: None,
        screenshot: None,
        simulate: None,
        report_bodies: false,
        audio_out: None,
        world_sim: None,
    };
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if arg == "--project" {
            out.project = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--project=") {
            out.project = Some(PathBuf::from(rest));
        } else if arg == "--scene" {
            out.scene = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--scene=") {
            out.scene = Some(PathBuf::from(rest));
        } else if arg == "--carin" {
            out.carin = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--carin=") {
            out.carin = Some(PathBuf::from(rest));
        } else if arg == "--cepak" {
            out.cepak = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--cepak=") {
            out.cepak = Some(PathBuf::from(rest));
        } else if arg == "--key" {
            out.key = iter.next();
        } else if let Some(rest) = arg.strip_prefix("--key=") {
            out.key = Some(rest.to_string());
        } else if arg == "--screenshot" {
            out.screenshot = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--screenshot=") {
            out.screenshot = Some(PathBuf::from(rest));
        } else if arg == "--world-sim" {
            out.world_sim = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--world-sim=") {
            out.world_sim = Some(PathBuf::from(rest));
        } else if arg == "--report-bodies" {
            out.report_bodies = true;
        } else if arg == "--audio-out" {
            out.audio_out = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--audio-out=") {
            out.audio_out = Some(PathBuf::from(rest));
        } else if arg == "--simulate" {
            if let Some(raw) = iter.next() {
                out.simulate = raw.parse().ok();
            }
        } else if let Some(rest) = arg.strip_prefix("--simulate=") {
            out.simulate = rest.parse().ok();
        }
    }
    out
}

/// Steps [`PlaySession`] with no movement and prints one JSON object to stdout.
///
/// `checkpoint_active` is derived from public [`PlayEvent::Checkpoint`] values.
/// The session's respawn bookkeeping is private, and a checkpoint event is
/// emitted only when the active checkpoint changes.
fn run_headless_simulation(
    scene: &mut Scene,
    frames: u32,
    report_bodies: bool,
    mut audio: Option<sim_audio::SimAudio>,
    mut articulation: Option<sim_articulation::SimArticulation>,
) -> Result<()> {
    // Same solver and step ordering as editor Play. Its velocity/contact cache lives for the whole run.
    let mut physics = PhysicsWorld::new();
    let mut session = PlaySession::begin(scene);
    let step = PlayInput {
        dt: 1.0 / 60.0,
        ..PlayInput::default()
    };
    let mut checkpoint_active = false;
    for frame in 0..frames {
        let events = session.step(scene, step);
        // PlaySession has its own character controller and gravity. Treat its entity as
        // kinematic for collision with props, without changing its authored rigidbody.
        let controlled = session.player_id.and_then(|id| {
            scene
                .entities
                .iter()
                .position(|e| e.id == id && e.rigidbody.as_ref().is_some_and(|rb| !rb.is_kinematic))
        });
        if let Some(i) = controlled {
            scene.entities[i].rigidbody.as_mut().unwrap().is_kinematic = true;
        }
        if let Some(rig) = articulation.as_mut() {
            rig.step(scene)?;
            rig.guard(scene, true);
        }
        physics.step(scene, step.dt);
        if let Some(rig) = articulation.as_mut() {
            rig.guard(scene, false);
        }
        if let Some(i) = controlled {
            scene.entities[i].rigidbody.as_mut().unwrap().is_kinematic = false;
        }
        if let Some(audio) = audio.as_mut() {
            audio.step(scene, session.player_id, frame)?;
        }
        if events
            .iter()
            .any(|event| matches!(event, PlayEvent::Checkpoint { .. }))
        {
            checkpoint_active = true;
        }
    }

    let (player_hp, player_max_hp) = match session.player_hp(scene) {
        Some((hp, max_hp)) => (serde_json::json!(hp), serde_json::json!(max_hp)),
        None => (serde_json::Value::Null, serde_json::Value::Null),
    };
    if let Some(audio) = audio {
        audio.finish()?;
    }
    let mut report = serde_json::json!({
        "player_hp": player_hp,
        "player_max_hp": player_max_hp,
        "entity_count": scene.entities.len(),
        "checkpoint_active": checkpoint_active,
    });
    if report_bodies {
        report["bodies"] = scene.entities.iter().filter(|e| e.rigidbody.is_some()).map(|e|
            serde_json::json!({"id":e.id, "position":scene.world_position(e.id).to_array(), "velocity": articulation.as_ref().and_then(|r|r.velocity(e.id)).unwrap_or_else(||physics.velocity(e.id)).to_array()})
        ).collect::<Vec<_>>().into();
    }
    if let Some(rig) = articulation.as_ref() {
        report["articulation"] = rig.report(scene);
    }
    println!("{report}");
    Ok(())
}

fn load_scene_from_args(args: &CliArgs) -> (String, Scene) {
    let key = args.key.as_deref().unwrap_or("cairn-export-key");

    if let Some(cepak_path) = &args.cepak {
        match CepakArchive::load_encrypted(cepak_path, key) {
            Ok(pak) => {
                log::info!(
                    "Verified & decrypted .cepak '{}' ({} assets).",
                    cepak_path.display(),
                    pak.assets.len()
                );
            }
            Err(err) => {
                log::error!("Failed to open .cepak '{}': {err}", cepak_path.display());
            }
        }
    }

    if let Some(carin_path) = &args.carin {
        match CarinProjectBundle::load_encrypted(carin_path, key) {
            Ok(bundle) => {
                log::info!(
                    "Verified & decrypted .carin '{}' ({} scenes, {} Rust scripts).",
                    bundle.project_name,
                    bundle.scenes.len(),
                    bundle.scripts.len()
                );
                if let Some((scene_name, scene_json)) = bundle.scenes.iter().next() {
                    match cairn_scene::next_38_save_migrations::decode(
                        scene_json.as_bytes(),
                        cairn_scene::next_38_save_migrations::ReadPolicy::AllowLegacy,
                    )
                    .map(|file| file.scene)
                    {
                        Ok(scene) => {
                            return (
                                format!("Cairn Player — {} ({scene_name})", bundle.project_name),
                                scene,
                            );
                        }
                        Err(err) => {
                            log::warn!("Failed to parse scene '{scene_name}' from .carin: {err}");
                        }
                    }
                }
            }
            Err(err) => {
                log::error!("Failed to open .carin '{}': {err}", carin_path.display());
            }
        }
    }

    if let Some(scene_path) = &args.scene {
        match Scene::load(scene_path) {
            Ok(scene) => {
                let title = format!("Cairn Runtime — {}", scene.name);
                return (title, scene);
            }
            Err(err) => {
                log::warn!(
                    "Failed to load --scene '{}': {err:#}. Falling back.",
                    scene_path.display()
                );
            }
        }
    }
    load_scene_from_project(args.project.clone())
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
                        log::info!(
                            "Loaded project '{}' from {}",
                            manifest.name,
                            scene_path.display()
                        );
                        return (format!("Cairn Runtime — {}", manifest.name), scene);
                    }
                    Err(err) => {
                        log::warn!(
                            "Failed to load scene '{}': {err:#}. Using default scene.",
                            scene_path.display()
                        );
                    }
                }
            }
            Err(err) => {
                log::warn!("Failed to load project manifest: {err:#}. Using default scene.");
            }
        }
    }
    (
        "Cairn Runtime — Standalone".to_string(),
        Scene::default_demo(),
    )
}

struct AppState {
    gpu: GpuContext,
    window: Arc<Window>,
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
    project_root: PathBuf,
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
        let mut renderer = SceneRenderer::new(&gpu.device, gpu.surface_format());
        renderer.configure_adapter(&gpu.adapter);
        renderer.set_project_root(&self.project_root);
        renderer.set_show_grid(false);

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
        if let Some(state) = &mut self.state
            && let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && state.right_mouse_down
        {
            state.mouse_delta += Vec2::new(dx as f32, dy as f32);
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

                let frame = match state
                    .gpu
                    .surface
                    .as_ref()
                    .expect("windowed surface")
                    .get_current_texture()
                {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                        let size = state.window.inner_size();
                        state.gpu.resize(size.width, size.height);
                        return;
                    }
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded => {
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

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.state = None;
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if std::env::args().nth(1).as_deref() == Some("--serve") {
        return net_server::run(std::env::args().skip(2));
    }
    let cli = parse_cli_args_from(std::env::args().skip(1));
    if let Some(path) = &cli.world_sim {
        let frames = cli
            .simulate
            .ok_or_else(|| anyhow::anyhow!("--world-sim requires --simulate N"))?;
        anyhow::ensure!(
            cli.audio_out.is_none(),
            "audio output requires an authored --scene"
        );
        return sim_world::run(path, frames, cli.report_bodies, cli.screenshot.as_deref());
    }
    let (title, mut scene) = load_scene_from_args(&cli);
    let project_root = cli
        .project
        .as_deref()
        .map(|path| {
            if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            }
        })
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_owned();

    anyhow::ensure!(
        cli.simulate.is_some() || (cli.audio_out.is_none() && !cli.report_bodies),
        "--audio-out and --report-bodies require --simulate N"
    );
    if let Some(frames) = cli.simulate {
        let root = cli
            .project
            .as_ref()
            .map(|_| project_root.as_path())
            .or_else(|| cli.scene.as_deref().and_then(std::path::Path::parent))
            .filter(|root| !root.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        let audio = cli
            .audio_out
            .as_deref()
            .map(|path| sim_audio::SimAudio::new(&scene, root, path, frames))
            .transpose()?;
        let articulation = sim_articulation::SimArticulation::load(&scene, root)?;
        run_headless_simulation(&mut scene, frames, cli.report_bodies, audio, articulation)?;
    }

    if let Some(shot_path) = cli.screenshot {
        let gpu = GpuContext::new_headless(1280, 720)?;
        let mut renderer = SceneRenderer::new_headless(&gpu.device);
        renderer.configure_adapter(&gpu.adapter);
        renderer.set_project_root(&project_root);
        renderer.set_show_grid(false);
        renderer.render_to_png(
            &gpu.device,
            &gpu.queue,
            1280,
            720,
            &FlyCamera::default(),
            &scene,
            ShadingMode::Shaded,
            &shot_path,
        )?;
        if let Some(s) = renderer.material_streaming_stats() {
            log::info!(
                "Capture material residency: {} GPU bytes, {} queued, {} in flight",
                s.resident_bytes,
                s.queued,
                s.in_flight
            );
        }
        if let Some(p) = renderer.probe_stream_progress().filter(|p| p.published > 0) {
            log::info!(
                "Capture diffuse irradiance: {} pages, {} published probes",
                p.active_pages,
                p.published
            );
        }
        log::info!(
            "Saved headless runtime screenshot to {}",
            shot_path.display()
        );
        return Ok(());
    }

    if cli.simulate.is_some() {
        return Ok(());
    }

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnApp {
        project_root,
        title,
        scene,
        state: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_cli_args_from;
    use std::path::PathBuf;

    #[test]
    fn cli_parses_project_scene_and_screenshot_flags() {
        let args = parse_cli_args_from([
            "--project".to_string(),
            "/tmp/proj".to_string(),
            "--scene=/tmp/custom.cairn_scene.json".to_string(),
            "--screenshot".to_string(),
            "/tmp/shot.png".to_string(),
        ]);
        assert_eq!(args.project, Some(PathBuf::from("/tmp/proj")));
        assert_eq!(
            args.scene,
            Some(PathBuf::from("/tmp/custom.cairn_scene.json"))
        );
        assert_eq!(args.screenshot, Some(PathBuf::from("/tmp/shot.png")));
        assert_eq!(args.simulate, None);
    }

    #[test]
    fn cli_parses_simulate_flag() {
        let spaced = parse_cli_args_from([
            "--project".to_string(),
            "/tmp/proj".to_string(),
            "--simulate".to_string(),
            "120".to_string(),
        ]);
        assert_eq!(spaced.project, Some(PathBuf::from("/tmp/proj")));
        assert_eq!(spaced.simulate, Some(120));
        assert_eq!(spaced.screenshot, None);

        let equals = parse_cli_args_from(["--simulate=30".to_string()]);
        assert_eq!(equals.simulate, Some(30));

        let invalid = parse_cli_args_from(["--simulate".to_string(), "nope".to_string()]);
        assert_eq!(invalid.simulate, None);
    }

    #[test]
    fn cli_parses_encrypted_carin_cepak_and_key_flags() {
        let args = parse_cli_args_from([
            "--carin".to_string(),
            "/tmp/game_project.carin".to_string(),
            "--cepak=/tmp/game_assets.cepak".to_string(),
            "--key".to_string(),
            "my-secret-key".to_string(),
        ]);
        assert_eq!(args.carin, Some(PathBuf::from("/tmp/game_project.carin")));
        assert_eq!(args.cepak, Some(PathBuf::from("/tmp/game_assets.cepak")));
        assert_eq!(args.key.as_deref(), Some("my-secret-key"));
    }
}
