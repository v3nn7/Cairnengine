mod dynamic_view;
mod local_play;
mod managed_play;
mod net_play;
mod net_server;
mod sim_audio;
mod sim_world;
mod sim_world_snapshot;

use anyhow::{Context, Result};
use cairn_base::Time;
use cairn_scene::{CameraInput, FlyCamera, PlayInput, Scene};
use cairn_tools::project_settings::{ProjectSettings, Snapshot};
use cairn_tools::{CarinProjectBundle, CepakArchive, ProjectManifest};

use cairn_render::loading::Loader;
use cairn_render::{DepthTexture, GpuContext, SceneRenderer, ShadingMode};
use glam::Vec2;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use cairn_play::cursor_capture::{CaptureAction, CursorCapture, EscapeAction};

struct CliArgs {
    project: Option<PathBuf>,
    scene: Option<PathBuf>,
    carin: Option<PathBuf>,
    cepak: Option<PathBuf>,
    key: Option<String>,
    screenshot: Option<PathBuf>,
    capture_main_camera: bool,
    /// Headless play-session frame count. `None` keeps the windowed runtime.
    simulate: Option<u32>,
    report_bodies: bool,
    trust_project_scripts: bool,
    dynamic_resolution: Option<bool>,
    /// Model name or path. An empty name selects the default model.
    neural_upscale: Option<String>,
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
        capture_main_camera: false,
        simulate: None,
        report_bodies: false,
        trust_project_scripts: false,
        dynamic_resolution: None,
        neural_upscale: None,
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
        } else if arg == "--capture-main-camera" {
            out.capture_main_camera = true;
        } else if arg == "--world-sim" {
            out.world_sim = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--world-sim=") {
            out.world_sim = Some(PathBuf::from(rest));
        } else if arg == "--dynamic-resolution" {
            out.dynamic_resolution = Some(true);
        } else if arg == "--native-resolution" {
            out.dynamic_resolution = Some(false);
        } else if arg == "--neural-upscale" {
            out.neural_upscale = Some(String::new());
        } else if let Some(model) = arg.strip_prefix("--neural-upscale=") {
            out.neural_upscale = Some(model.to_string());
        } else if arg == "--trust-project-scripts" {
            out.trust_project_scripts = true;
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
    root: &std::path::Path,
    settings: &ProjectSettings,
    trust: bool,
) -> Result<()> {
    let mut play = local_play::LocalPlay::begin(scene, root, settings, trust)?;
    if let Some(audio) = &mut audio {
        audio.set_project_mix(&settings.audio);
    }
    for frame in 0..frames {
        play.step(
            scene,
            PlayInput {
                dt: 1. / 60.,
                ..PlayInput::default()
            },
            &HashSet::new(),
        )?;
        if let Some(audio) = &mut audio {
            audio.step(scene, play.player_id(), frame)?;
        }
    }
    let (hp, max) = match play.player_hp(scene) {
        Some((a, b)) => (serde_json::json!(a), serde_json::json!(b)),
        None => (serde_json::Value::Null, serde_json::Value::Null),
    };
    if let Some(audio) = audio {
        audio.finish()?;
    }
    let mut report = serde_json::json!({"player_hp":hp,"player_max_hp":max,"entity_count":scene.entities.len(),"checkpoint_active":play.checkpoint_active()});
    if report_bodies {
        report["bodies"]=scene.entities.iter().filter(|e|e.rigidbody.is_some()).map(|e|serde_json::json!({"id":e.id,"position":scene.world_position(e.id).to_array(),"velocity":play.velocity(e.id).to_array()})).collect::<Vec<_>>().into();
    }
    if let Some(r) = play.articulation_report(scene) {
        report["articulation"] = r;
    }
    if let Some(r) = play.managed_report(scene) {
        report["managed_scripts"] = r;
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

fn load_project_strict(path: &std::path::Path) -> Result<(String, Scene)> {
    let path = path.canonicalize().context("resolve project")?;
    let root = if path.is_dir() {
        path.clone()
    } else {
        path.parent().context("missing project root")?.to_owned()
    };
    let manifest = ProjectManifest::load(&path)?;
    let entry = root
        .join(&manifest.entry_scene)
        .canonicalize()
        .context("resolve project entry scene")?;
    anyhow::ensure!(
        entry.starts_with(&root) && entry.is_file(),
        "project entry is outside the root"
    );
    let scene =
        Scene::load(&entry).with_context(|| format!("load project entry {}", entry.display()))?;
    log::info!(
        "Loaded project '{}' from {}",
        manifest.name,
        entry.display()
    );
    Ok((format!("Cairn Runtime - {}", manifest.name), scene))
}

struct AppState {
    gpu: GpuContext,
    window: Arc<Window>,
    depth: DepthTexture,
    renderer: SceneRenderer,
    dynamic_view: Option<dynamic_view::DynamicView>,
    upscaler: Option<cairn_render::cunny::Upscaler>,
    camera: FlyCamera,
    scene: Scene,
    time: Time,
    pressed_keys: HashSet<KeyCode>,
    right_mouse_down: bool,
    cursor_capture: CursorCapture,
    mouse_delta: Vec2,
}

impl AppState {
    fn clear_player_input(&mut self) {
        self.pressed_keys.clear();
        self.right_mouse_down = false;
        self.mouse_delta = Vec2::ZERO;
    }

    fn acquire_cursor(&mut self) {
        if !self.cursor_capture.may_acquire() || !self.window.has_focus() {
            return;
        }
        // On Windows Winit supports Confined, rather than Locked. Raw device
        // motion is independent of cursor position, so it remains unbounded.
        let result = if cfg!(target_os = "windows") {
            self.window.set_cursor_grab(CursorGrabMode::Confined)
        } else {
            self.window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined))
        };
        match result {
            Ok(()) => {
                self.cursor_capture.acquisition_finished(true);
                self.clear_player_input();
                self.window.set_cursor_visible(false);
                log::info!("First-person cursor captured. Esc releases; click to recapture.");
            }
            Err(err) => {
                self.cursor_capture.acquisition_finished(false);
                log::warn!("First-person cursor capture unavailable: {err}; click to retry.");
            }
        }
    }

    fn release_cursor(&mut self) {
        let had_capture = self.cursor_capture.is_captured();
        self.cursor_capture.release();
        self.clear_player_input();
        if had_capture {
            self.release_native_cursor();
        }
    }

    fn release_native_cursor(&self) {
        if let Err(err) = self.window.set_cursor_grab(CursorGrabMode::None) {
            log::warn!("Cursor release failed: {err}");
        }
        self.window.set_cursor_visible(true);
    }

    fn focus_changed(&mut self, focused: bool) {
        let action = self.cursor_capture.focus_changed(focused);
        if !focused {
            self.clear_player_input();
        }
        match action {
            CaptureAction::Acquire => self.acquire_cursor(),
            CaptureAction::Release => self.release_native_cursor(),
            CaptureAction::None => {}
        }
    }
}

fn apply_project_render_settings(renderer: &mut SceneRenderer, s: &ProjectSettings) {
    let [taa, shadows, probes] = s.quality.features();
    renderer.set_temporal_aa(taa);
    renderer.set_local_light_shadows(shadows);
    renderer.set_reflection_probes(probes);
    let diffuse = s.local_diffuse;
    let spacing_supported = renderer.set_local_diffuse_spacing(f32::from(diffuse.spacing_m));
    let sky_supported = renderer.set_local_diffuse_sky_bounce(diffuse.sky_bounce);
    if (!spacing_supported && diffuse.spacing_m != 2) || (!sky_supported && diffuse.sky_bounce) {
        log::warn!("Requested local diffuse GI options unavailable on this renderer.");
    }
}

struct CairnApp {
    dynamic_resolution: Option<cairn_base::dynamic_resolution::Config>,
    project_settings: ProjectSettings,
    project_root: PathBuf,
    title: String,
    scene: Scene,
    opening: Option<Opening>,
    state: Option<AppState>,
    network: Option<net_play::NetPlay>,
    play: Option<local_play::LocalPlay>,
}

/// The window while its scene loads.
struct Opening {
    window: Arc<Window>,
    gpu: GpuContext,
    loader: Loader,
    percent: u32,
}

impl CairnApp {
    fn first_camera(&self) -> FlyCamera {
        let mut camera = if self.network.is_some() {
            net_play::camera_for_playground()
        } else {
            FlyCamera::default()
        };
        if let Some(play) = &self.play {
            play.sync_camera(&self.scene, &mut camera);
        }
        camera
    }

    fn open(&mut self, opening: Opening) {
        let Opening {
            window,
            gpu,
            loader,
            ..
        } = opening;
        window.set_title(&self.title);
        log::info!("Scene ready after {:.1} s", loader.elapsed().as_secs_f32());
        let renderer = loader.finish();
        let depth = DepthTexture::new(
            &gpu.device,
            gpu.surface_config.width,
            gpu.surface_config.height,
            "Cairn App Depth",
        );
        let upscaling = &self.project_settings.neural_upscaling;
        let upscaler = upscaling
            .enabled
            .then(|| {
                use cairn_render::cunny;
                let path = cunny::find_model(&upscaling.model, &self.project_root)
                    .context("model file not found")?;
                let model = cunny::Model::load(&path)?;
                let upscaler = cunny::Upscaler::new(&gpu.device, &model, gpu.surface_format())?;
                log::info!(
                    "Neural upscaling from half resolution with {}",
                    path.display()
                );
                anyhow::Ok(upscaler)
            })
            .and_then(|r| {
                r.inspect_err(|e| log::warn!("Neural upscaling is off: {e:#}"))
                    .ok()
            });
        let dynamic_view = if let Some(config) =
            self.dynamic_resolution.filter(|_| upscaler.is_none())
        {
            let extent = cairn_base::dynamic_resolution::Extent::new(
                gpu.surface_config.width,
                gpu.surface_config.height,
            );
            let mode = dynamic_view::DynamicView::new(&gpu, config, extent);
            if let Some(view) = &mode {
                let plan = view.plan();
                log::info!(
                    "DRS enabled: native output {}x{}, initial render {}x{}, GPU budget {:.2} ms, min {}%; spatial upscale, no FSR",
                    plan.output.width,
                    plan.output.height,
                    plan.render.width,
                    plan.render.height,
                    config.target_gpu_ms,
                    config.min_percent
                );
            } else {
                log::warn!(
                    "DRS unavailable: device lacks GPU timing or compatible surface format; using native rendering."
                );
            }
            mode
        } else {
            None
        };

        let camera = self.first_camera();
        // A camera tag is an explicit opt-in.
        let first_person_cursor = self
            .play
            .as_ref()
            .is_some_and(|play| play.wants_cursor_capture(&self.scene));
        self.state = Some(AppState {
            window,
            gpu,
            depth,
            renderer,
            dynamic_view,
            upscaler,
            camera,
            scene: self.scene.clone(),
            time: Time::new(),
            pressed_keys: HashSet::new(),
            right_mouse_down: false,
            cursor_capture: CursorCapture::new(first_person_cursor),
            mouse_delta: Vec2::ZERO,
        });
        if let Some(state) = &mut self.state {
            state.focus_changed(state.window.has_focus());
        }
    }
}

impl ApplicationHandler for CairnApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() || self.opening.is_some() {
            return;
        }

        let attrs = Window::default_attributes()
            .with_title(&self.title)
            // Shown with its first picture, so that it does not flash white.
            .with_visible(false)
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));

        let gpu = GpuContext::new(window.clone()).expect("init GPU context");
        let settings = self.project_settings.clone();
        let root = self.project_root.clone();
        let mut loader = Loader::start(&gpu, &self.scene, self.first_camera(), move |renderer| {
            renderer.set_project_root(&root);
            apply_project_render_settings(renderer, &settings);
            renderer.set_show_grid(false);
        });
        loader.draw(&gpu, |_, _| {});
        window.set_visible(true);
        self.opening = Some(Opening {
            window,
            gpu,
            loader,
            percent: u32::MAX,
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
            && state.cursor_capture.accept_motion(state.right_mouse_down)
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
        if let Some(opening) = &mut self.opening {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(size) => opening.gpu.resize(size.width, size.height),
                WindowEvent::RedrawRequested if opening.loader.is_finished() => {
                    let opening = self.opening.take().expect("checked above");
                    self.open(opening);
                }
                WindowEvent::RedrawRequested => {
                    let percent = (opening.loader.step().done * 100.0) as u32;
                    if opening.percent != percent {
                        opening.percent = percent;
                        let title = format!("{} - loading {percent} %", self.title);
                        opening.window.set_title(&title);
                    }
                    opening.loader.draw(&opening.gpu, |_, _| {});
                }
                _ => {}
            }
            return;
        }
        let Some(state) = &mut self.state else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => {
                state.release_cursor();
                event_loop.exit();
            }
            WindowEvent::Focused(focused) => state.focus_changed(focused),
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
                button,
                ..
            } => {
                if state.cursor_capture.enabled() {
                    if btn_state == ElementState::Pressed
                        && matches!(button, MouseButton::Left | MouseButton::Right)
                    {
                        state.acquire_cursor();
                    }
                } else if button == MouseButton::Right {
                    state.right_mouse_down = btn_state == ElementState::Pressed;
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => {
                            if code == KeyCode::Escape {
                                match state.cursor_capture.escape_action(event.repeat) {
                                    EscapeAction::Release => state.release_cursor(),
                                    EscapeAction::Exit => {
                                        state.release_cursor();
                                        event_loop.exit();
                                    }
                                    EscapeAction::Ignore => {}
                                }
                            } else if state.cursor_capture.accept_keyboard() {
                                state.pressed_keys.insert(code);
                            }
                        }
                        ElementState::Released => {
                            state.pressed_keys.remove(&code);
                        }
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let dt = state.time.tick();
                if let Some(network) = &mut self.network {
                    network.update(&mut state.scene, &state.pressed_keys);
                    state.window.set_title(network.title());
                }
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
                    mouse_delta: self
                        .project_settings
                        .input
                        .scaled(state.mouse_delta.to_array())
                        .into(),
                };
                state.mouse_delta = Vec2::ZERO;
                let follow = if let Some(play) = &mut self.play {
                    let input = PlayInput {
                        forward: cam_input.forward,
                        backward: cam_input.backward,
                        left: cam_input.left,
                        right: cam_input.right,
                        jump: state.pressed_keys.contains(&KeyCode::Space),
                        look_dx: cam_input.mouse_delta.x,
                        look_dy: cam_input.mouse_delta.y,
                        dt,
                    };
                    let keys = state
                        .pressed_keys
                        .iter()
                        .map(cairn_play::play_runtime::key_name)
                        .collect();
                    match play.step(&mut state.scene, input, &keys) {
                        Ok(events) => {
                            for event in events {
                                log::info!("Play: {event:?}");
                            }
                        }
                        Err(e) => {
                            log::error!("Local gameplay failed: {e:#}");
                            event_loop.exit();
                            return;
                        }
                    }
                    play.sync_camera(&state.scene, &mut state.camera)
                } else {
                    false
                };
                if !follow {
                    state.camera.update(&cam_input, dt);
                }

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
                        if let Some(drs) = &mut state.dynamic_view {
                            drs.invalidate();
                        }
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

                if let Some(upscaler) = &mut state.upscaler {
                    let size = [
                        state.gpu.surface_config.width,
                        state.gpu.surface_config.height,
                    ];
                    let (color, depth, [w, h]) = upscaler.prepare(&state.gpu.device, size);
                    state.renderer.render_to_view(
                        &state.gpu.device,
                        &state.gpu.queue,
                        &mut encoder,
                        color,
                        &depth.view,
                        w,
                        h,
                        &state.camera,
                        &state.scene,
                    );
                    upscaler.encode(&mut encoder, &view);
                } else if let Some(drs) = &mut state.dynamic_view {
                    drs.render(
                        &state.gpu,
                        &mut state.renderer,
                        &mut encoder,
                        &view,
                        &state.depth,
                        &state.camera,
                        &state.scene,
                    );
                } else {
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
                }

                let shadow_ticket = state.renderer.sun_shadow_submission_ticket();
                state.gpu.queue.submit(Some(encoder.finish()));
                state.renderer.confirm_sun_shadow_submission(shadow_ticket);
                state.gpu.queue.present(frame);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(opening) = &self.opening {
            opening.window.request_redraw();
            // A covered window does not wait for the screen. Leave the CPU to the worker.
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &mut self.state {
            state.focus_changed(false);
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &mut self.state {
            state.release_cursor();
        }
        self.state = None;
        self.network = None;
        self.play = None;
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if std::env::args().nth(1).as_deref() == Some("--serve") {
        return net_server::run(std::env::args().skip(2));
    }
    if std::env::args().nth(1).as_deref() == Some("--join") {
        return net_play::run(std::env::args().skip(2));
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
    anyhow::ensure!(
        !cli.trust_project_scripts
            || (cli.project.is_some()
                && cli.scene.is_none()
                && cli.carin.is_none()
                && cli.cepak.is_none()),
        "trusted C# requires an explicit loose --project"
    );
    let (title, mut scene) = if cli.carin.is_none() && cli.cepak.is_none() {
        if let Some(path) = &cli.scene {
            let scene = Scene::load(path)?;
            (format!("Cairn Runtime - {}", scene.name), scene)
        } else if let Some(path) = &cli.project {
            load_project_strict(path)?
        } else {
            load_scene_from_args(&cli)
        }
    } else {
        load_scene_from_args(&cli)
    };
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
        .or_else(|| cli.scene.as_deref().and_then(std::path::Path::parent))
        .filter(|root| !root.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_owned();

    // No implicit current-directory settings for standalone scenes or unrelated packages.
    let project_settings = if cli.project.is_some() && cli.carin.is_none() {
        Snapshot::load(&project_root)?.value
    } else {
        ProjectSettings::default()
    };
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
        run_headless_simulation(
            &mut scene,
            frames,
            cli.report_bodies,
            audio,
            root,
            &project_settings,
            cli.trust_project_scripts,
        )?;
    }

    if let Some(shot_path) = cli.screenshot {
        let gpu = GpuContext::new_headless(1280, 720)?;
        let mut renderer = SceneRenderer::new_headless(&gpu.device);
        renderer.configure_adapter(&gpu.adapter);
        renderer.set_project_root(&project_root);
        apply_project_render_settings(&mut renderer, &project_settings);
        renderer.set_show_grid(false);
        let mut capture_view = FlyCamera::default();
        if cli.capture_main_camera {
            let play =
                local_play::LocalPlay::begin(&scene, &project_root, &project_settings, false)?;
            anyhow::ensure!(
                play.sync_camera(&scene, &mut capture_view),
                "No authored main camera for capture"
            );
        }
        renderer.render_to_png(
            &gpu.device,
            &gpu.queue,
            1280,
            720,
            &capture_view,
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

    let mut project_settings = project_settings;
    if let Some(model) = cli.neural_upscale {
        project_settings.neural_upscaling = cairn_tools::project_settings::NeuralUpscaling {
            enabled: true,
            model,
        };
    }
    run_windowed(
        title,
        scene,
        project_root,
        project_settings,
        None,
        cli.trust_project_scripts,
        cli.dynamic_resolution,
    )
}

fn run_windowed(
    title: String,
    scene: Scene,
    project_root: PathBuf,
    project_settings: ProjectSettings,
    network: Option<net_play::NetPlay>,
    trust: bool,
    drs_override: Option<bool>,
) -> Result<()> {
    let dynamic_resolution = project_settings.desktop_drs.active_config(drs_override)?;
    let play = if network.is_none() {
        Some(local_play::LocalPlay::begin(
            &scene,
            &project_root,
            &project_settings,
            trust,
        )?)
    } else {
        None
    };
    let play = play.map(|mut play| {
        play.randomize();
        play
    });
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnApp {
        dynamic_resolution,
        project_settings,
        project_root,
        title,
        scene,
        opening: None,
        state: None,
        network,
        play,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_cli_args_from;
    use std::path::PathBuf;

    #[test]
    fn cli_desktop_resolution_override_is_explicit() {
        let parse = |flags: &[&str]| {
            parse_cli_args_from(flags.iter().map(|s| s.to_string())).dynamic_resolution
        };
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&["--dynamic-resolution"]), Some(true));
        assert_eq!(parse(&["--native-resolution"]), Some(false));
        assert_eq!(
            parse(&["--dynamic-resolution", "--native-resolution"]),
            Some(false)
        );
    }
    #[test]
    fn cli_parses_project_scene_and_screenshot_flags() {
        let args = parse_cli_args_from([
            "--project".to_string(),
            "/tmp/proj".to_string(),
            "--scene=/tmp/custom.cairn_scene.json".to_string(),
            "--screenshot".to_string(),
            "/tmp/shot.png".to_string(),
            "--capture-main-camera".to_string(),
        ]);
        assert_eq!(args.project, Some(PathBuf::from("/tmp/proj")));
        assert_eq!(
            args.scene,
            Some(PathBuf::from("/tmp/custom.cairn_scene.json"))
        );
        assert_eq!(args.screenshot, Some(PathBuf::from("/tmp/shot.png")));
        assert!(args.capture_main_camera);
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
        assert!(!spaced.capture_main_camera);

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
