use anyhow::Result;
use cairn_core::{CameraInput, FlyCamera, ProjectManifest, Scene, Time};
use cairn_render::{GpuContext, OffscreenTarget, SceneRenderer};
use glam::Vec2;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogLevel {
    Info,
    Ok,
    Warn,
}

#[derive(Debug, Clone)]
struct ConsoleEntry {
    level: LogLevel,
    message: String,
}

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

struct LoadedProject {
    root_dir: PathBuf,
    scene_path: PathBuf,
}

struct EditorState {
    window: Arc<Window>,
    gpu: GpuContext,
    egui_ctx: egui::Context,
    egui_winit: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    scene_renderer: SceneRenderer,
    offscreen: OffscreenTarget,
    viewport_tex_id: egui::TextureId,
    viewport_size_px: [u32; 2],
    viewport_hovered: bool,
    camera: FlyCamera,
    scene: Scene,
    project: Option<LoadedProject>,
    selected_entity_id: Option<u64>,
    console: Vec<ConsoleEntry>,
    time: Time,
    pressed_keys: HashSet<KeyCode>,
    right_mouse_down: bool,
    mouse_delta: Vec2,
}

impl EditorState {
    fn log(&mut self, level: LogLevel, message: impl Into<String>) {
        self.console.push(ConsoleEntry {
            level,
            message: message.into(),
        });
        if self.console.len() > 200 {
            self.console.remove(0);
        }
    }

    fn save_scene(&mut self) {
        if let Some(proj) = &self.project {
            match self.scene.save(&proj.scene_path) {
                Ok(()) => self.log(
                    LogLevel::Ok,
                    format!("Saved scene to {}", proj.scene_path.display()),
                ),
                Err(err) => self.log(LogLevel::Warn, format!("Failed to save scene: {err:#}")),
            }
        } else {
            self.log(
                LogLevel::Warn,
                "No project loaded (--project <path>). Running in scratch mode.",
            );
        }
    }

    fn launch_standalone(&mut self) {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        let app_bin = exe_dir.as_ref().map(|d| {
            let name = if cfg!(windows) { "cairn-app.exe" } else { "cairn-app" };
            d.join(name)
        });

        let mut cmd = if let Some(bin) = app_bin.filter(|p| p.exists()) {
            std::process::Command::new(bin)
        } else {
            let mut c = std::process::Command::new("cargo");
            c.args(["run", "-p", "cairn-app", "--"]);
            c
        };

        if let Some(proj) = &self.project {
            cmd.arg("--project").arg(&proj.root_dir);
        }

        match cmd.spawn() {
            Ok(_) => self.log(LogLevel::Ok, "Launched standalone runtime (cairn-app)."),
            Err(err) => self.log(LogLevel::Warn, format!("Failed to launch cairn-app: {err}")),
        }
    }
}

struct CairnEditorApp {
    project_arg: Option<PathBuf>,
    state: Option<EditorState>,
}

impl ApplicationHandler for CairnEditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let mut console = vec![ConsoleEntry {
            level: LogLevel::Info,
            message: "Cairn Editor initialized (wgpu + egui).".to_string(),
        }];

        let (project, scene, title) = if let Some(path) = &self.project_arg {
            match ProjectManifest::load(path) {
                Ok(manifest) => {
                    let root_dir = if path.is_dir() {
                        path.clone()
                    } else {
                        path.parent().unwrap_or(path).to_path_buf()
                    };
                    let scene_path = root_dir.join(&manifest.entry_scene);
                    let scene = match Scene::load(&scene_path) {
                        Ok(s) => {
                            console.push(ConsoleEntry {
                                level: LogLevel::Ok,
                                message: format!("Loaded project '{}' ({})", manifest.name, scene_path.display()),
                            });
                            s
                        }
                        Err(err) => {
                            console.push(ConsoleEntry {
                                level: LogLevel::Warn,
                                message: format!("Could not load scene: {err:#}. Using default scene."),
                            });
                            Scene::default_demo()
                        }
                    };
                    let title = format!("Cairn Editor — {}", manifest.name);
                    (
                        Some(LoadedProject {
                            root_dir,
                            scene_path,
                        }),
                        scene,
                        title,
                    )
                }
                Err(err) => {
                    console.push(ConsoleEntry {
                        level: LogLevel::Warn,
                        message: format!("Failed to open project: {err:#}"),
                    });
                    (None, Scene::default_demo(), "Cairn Editor".to_string())
                }
            }
        } else {
            (None, Scene::default_demo(), "Cairn Editor — Sandbox".to_string())
        };

        let attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(winit::dpi::LogicalSize::new(1480.0, 900.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create editor window"));
        let gpu = GpuContext::new(window.clone()).expect("init GPU context");

        let egui_ctx = egui::Context::default();
        egui_ctx.set_visuals(egui::Visuals::dark());
        let egui_winit = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.surface_format(),
            egui_wgpu::RendererOptions::default(),
        );

        let offscreen_format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let offscreen = OffscreenTarget::new(&gpu.device, 960, 540, offscreen_format);
        let scene_renderer = SceneRenderer::new(&gpu.device, offscreen_format);
        let viewport_tex_id = egui_renderer.register_native_texture(
            &gpu.device,
            &offscreen.view,
            wgpu::FilterMode::Linear,
        );

        let selected_entity_id = scene.entities.first().map(|e| e.id);

        self.state = Some(EditorState {
            window,
            gpu,
            egui_ctx,
            egui_winit,
            egui_renderer,
            scene_renderer,
            offscreen,
            viewport_tex_id,
            viewport_size_px: [960, 540],
            viewport_hovered: false,
            camera: FlyCamera::default(),
            scene,
            project,
            selected_entity_id,
            console,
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
                if state.right_mouse_down && state.viewport_hovered {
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

        let response = state.egui_winit.on_window_event(&state.window, &event);
        if response.repaint {
            state.window.request_redraw();
        }

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                state.gpu.resize(size.width, size.height);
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

                if state.right_mouse_down && state.viewport_hovered {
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
                    state.camera.update(&cam_input, dt);
                }
                state.mouse_delta = Vec2::ZERO;

                if state.offscreen.resize_if_needed(
                    &state.gpu.device,
                    state.viewport_size_px[0],
                    state.viewport_size_px[1],
                ) {
                    state.egui_renderer.update_egui_texture_from_wgpu_texture(
                        &state.gpu.device,
                        &state.offscreen.view,
                        wgpu::FilterMode::Linear,
                        state.viewport_tex_id,
                    );
                }

                let mut encoder =
                    state
                        .gpu
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("Cairn Editor Encoder"),
                        });

                state.scene_renderer.render_to_view(
                    &state.gpu.device,
                    &state.gpu.queue,
                    &mut encoder,
                    &state.offscreen.view,
                    &state.offscreen.depth.view,
                    state.offscreen.width,
                    state.offscreen.height,
                    &state.camera,
                    &state.scene,
                );

                let raw_input = state.egui_winit.take_egui_input(&state.window);
                let mut action_save = false;
                let mut action_add_cube = false;
                let mut action_delete_selected = false;
                let mut action_run = false;
                let mut action_clear_console = false;

                let full_output = state.egui_ctx.run_ui(raw_input, |ui| {
                    egui::Panel::top("toolbar").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong("CAIRN EDITOR");
                            ui.separator();
                            if ui.button("Save Scene").clicked() {
                                action_save = true;
                            }
                            if ui.button("+ Add Cube").clicked() {
                                action_add_cube = true;
                            }
                            if ui.button("Run Standalone").clicked() {
                                action_run = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(format!(
                                    "FPS: {:.0} | Cam: ({:.1}, {:.1}, {:.1})",
                                    state.time.fps(),
                                    state.camera.position.x,
                                    state.camera.position.y,
                                    state.camera.position.z
                                ));
                            });
                        });
                    });

                    egui::Panel::left("hierarchy")
                        .default_size(240.0)
                        .resizable(true)
                        .show(ui, |ui| {
                            ui.heading("Scene Hierarchy");
                            ui.separator();
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                for entity in &mut state.scene.entities {
                                    ui.horizontal(|ui| {
                                        ui.checkbox(&mut entity.visible, "");
                                        let selected = state.selected_entity_id == Some(entity.id);
                                        if ui.selectable_label(selected, &entity.name).clicked() {
                                            state.selected_entity_id = Some(entity.id);
                                        }
                                    });
                                }
                            });
                            ui.separator();
                            if state.selected_entity_id.is_some() && ui.button("Delete Selected").clicked() {
                                action_delete_selected = true;
                            }
                        });

                    egui::Panel::right("inspector")
                        .default_size(280.0)
                        .resizable(true)
                        .show(ui, |ui| {
                            ui.heading("Inspector");
                            ui.separator();
                            if let Some(sel_id) = state.selected_entity_id {
                                if let Some(entity) =
                                    state.scene.entities.iter_mut().find(|e| e.id == sel_id)
                                {
                                    ui.label("Name");
                                    ui.text_edit_singleline(&mut entity.name);
                                    ui.checkbox(&mut entity.visible, "Visible");
                                    ui.separator();
                                    ui.label("Position");
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut entity.position.x).speed(0.05).prefix("X: "));
                                        ui.add(egui::DragValue::new(&mut entity.position.y).speed(0.05).prefix("Y: "));
                                        ui.add(egui::DragValue::new(&mut entity.position.z).speed(0.05).prefix("Z: "));
                                    });
                                    ui.label("Rotation (deg)");
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut entity.rotation_deg.x).speed(0.5).prefix("X: "));
                                        ui.add(egui::DragValue::new(&mut entity.rotation_deg.y).speed(0.5).prefix("Y: "));
                                        ui.add(egui::DragValue::new(&mut entity.rotation_deg.z).speed(0.5).prefix("Z: "));
                                    });
                                    ui.label("Scale");
                                    ui.horizontal(|ui| {
                                        ui.add(egui::DragValue::new(&mut entity.scale.x).speed(0.05).prefix("X: "));
                                        ui.add(egui::DragValue::new(&mut entity.scale.y).speed(0.05).prefix("Y: "));
                                        ui.add(egui::DragValue::new(&mut entity.scale.z).speed(0.05).prefix("Z: "));
                                    });
                                    ui.separator();
                                    ui.label("Albedo Color");
                                    ui.color_edit_button_rgb(&mut entity.color);
                                }
                            } else {
                                ui.label("Select an entity from the hierarchy.");
                            }

                            ui.separator();
                            ui.heading("Scene Lighting");
                            ui.label("Sun Color");
                            ui.color_edit_button_rgb(&mut state.scene.sun_color);
                            ui.label("Ambient Color");
                            ui.color_edit_button_rgb(&mut state.scene.ambient_color);
                        });

                    egui::Panel::bottom("console")
                        .default_size(150.0)
                        .resizable(true)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.heading("Console");
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("Clear").clicked() {
                                        action_clear_console = true;
                                    }
                                });
                            });
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    for entry in &state.console {
                                        let (tag, color) = match entry.level {
                                            LogLevel::Info => ("[INFO]", egui::Color32::LIGHT_BLUE),
                                            LogLevel::Ok => ("[OK]", egui::Color32::LIGHT_GREEN),
                                            LogLevel::Warn => ("[WARN]", egui::Color32::YELLOW),
                                        };
                                        ui.horizontal(|ui| {
                                            ui.colored_label(color, tag);
                                            ui.label(&entry.message);
                                        });
                                    }
                                });
                        });

                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong("Viewport 3D");
                            ui.label("(Hold Right Mouse + WASD/Q/E to fly)");
                        });
                        let avail = ui.available_size();
                        let ppp = ui.ctx().pixels_per_point();
                        let target_w = (avail.x * ppp).round().max(64.0) as u32;
                        let target_h = (avail.y * ppp).round().max(64.0) as u32;
                        state.viewport_size_px = [target_w, target_h];

                        let img = egui::Image::new((state.viewport_tex_id, avail))
                            .sense(egui::Sense::click_and_drag());
                        let resp = ui.add(img);
                        state.viewport_hovered = resp.hovered();
                    });
                });

                if action_save {
                    state.save_scene();
                }
                if action_add_cube {
                    let count = state.scene.entities.len() + 1;
                    let id = state.scene.add_cube(
                        format!("Cube_{count}"),
                        glam::Vec3::new(0.0, 2.5, 0.0),
                    );
                    state.selected_entity_id = Some(id);
                    state.log(LogLevel::Info, format!("Spawned Cube_{count} (id={id})."));
                }
                if action_delete_selected {
                    if let Some(sel_id) = state.selected_entity_id {
                        state.scene.entities.retain(|e| e.id != sel_id);
                        state.selected_entity_id = state.scene.entities.first().map(|e| e.id);
                        state.log(LogLevel::Info, format!("Deleted entity id={sel_id}."));
                    }
                }
                if action_run {
                    state.launch_standalone();
                }
                if action_clear_console {
                    state.console.clear();
                }

                state
                    .egui_winit
                    .handle_platform_output(&state.window, full_output.platform_output);

                let tris = state
                    .egui_ctx
                    .tessellate(full_output.shapes, full_output.pixels_per_point);

                for (id, deltas) in &full_output.textures_delta.set {
                    for delta in deltas {
                        state
                            .egui_renderer
                            .update_texture(&state.gpu.device, &state.gpu.queue, *id, delta);
                    }
                }

                let screen_desc = egui_wgpu::ScreenDescriptor {
                    size_in_pixels: [
                        state.gpu.surface_config.width,
                        state.gpu.surface_config.height,
                    ],
                    pixels_per_point: full_output.pixels_per_point,
                };

                state.egui_renderer.update_buffers(
                    &state.gpu.device,
                    &state.gpu.queue,
                    &mut encoder,
                    &tris,
                    &screen_desc,
                );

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

                let surface_view = frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());

                {
                    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Cairn Editor Egui Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &surface_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        occlusion_query_set: None,
                        timestamp_writes: None,
                        multiview_mask: None,
                    });
                    let mut pass = pass.forget_lifetime();
                    state.egui_renderer.render(&mut pass, &tris, &screen_desc);
                }

                for id in &full_output.textures_delta.free {
                    state.egui_renderer.free_texture(id);
                }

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

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnEditorApp {
        project_arg,
        state: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
