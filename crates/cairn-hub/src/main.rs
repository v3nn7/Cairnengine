use anyhow::Result;
use cairn_core::ProjectManifest;
use cairn_render::GpuContext;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecentProject {
    name: String,
    path: PathBuf,
    engine_version: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HubCatalog {
    projects: Vec<RecentProject>,
}

fn catalog_file_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("cairn-engine").join("hub_projects.json");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("cairn-engine")
                .join("hub_projects.json");
        }
    }
    PathBuf::from(".cairn_hub_projects.json")
}

fn default_projects_root() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join("CairnProjects");
        }
    }
    PathBuf::from("./projects")
}

impl HubCatalog {
    fn load() -> Self {
        let path = catalog_file_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(cat) = serde_json::from_str(&raw) {
                return cat;
            }
        }
        Self::default()
    }

    fn save(&self) -> Result<()> {
        let path = catalog_file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)?;
        Ok(())
    }

    fn add_or_update(&mut self, entry: RecentProject) {
        self.projects.retain(|p| p.path != entry.path);
        self.projects.insert(0, entry);
    }
}

fn spawn_binary(bin_name: &str, project_dir: &Path) -> Result<()> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    let exe_file = if cfg!(windows) {
        format!("{bin_name}.exe")
    } else {
        bin_name.to_string()
    };

    let candidate = exe_dir.map(|d| d.join(&exe_file));
    let mut cmd = if let Some(bin) = candidate.filter(|p| p.exists()) {
        std::process::Command::new(bin)
    } else {
        let mut c = std::process::Command::new("cargo");
        c.args(["run", "-p", bin_name, "--"]);
        c
    };

    cmd.arg("--project").arg(project_dir);
    cmd.spawn()?;
    Ok(())
}

struct HubState {
    window: Arc<Window>,
    gpu: GpuContext,
    egui_ctx: egui::Context,
    egui_winit: egui_winit::State,
    egui_renderer: egui_wgpu::Renderer,
    catalog: HubCatalog,
    new_project_name: String,
    new_project_parent: String,
    existing_project_path: String,
    status_message: String,
}

struct CairnHubApp {
    state: Option<HubState>,
}

impl ApplicationHandler for CairnHubApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let attrs = Window::default_attributes()
            .with_title("Cairn Hub — Project Manager")
            .with_inner_size(winit::dpi::LogicalSize::new(980.0, 640.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create hub window"));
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
        let egui_renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.surface_format(),
            egui_wgpu::RendererOptions::default(),
        );

        let catalog = HubCatalog::load();
        let default_parent = default_projects_root().display().to_string();

        self.state = Some(HubState {
            window,
            gpu,
            egui_ctx,
            egui_winit,
            egui_renderer,
            catalog,
            new_project_name: "MyCairnProject".to_string(),
            new_project_parent: default_parent,
            existing_project_path: String::new(),
            status_message: "Ready.".to_string(),
        });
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
            WindowEvent::RedrawRequested => {
                let raw_input = state.egui_winit.take_egui_input(&state.window);
                let mut open_in_editor: Option<PathBuf> = None;
                let mut run_app: Option<PathBuf> = None;
                let mut remove_idx: Option<usize> = None;
                let mut create_clicked = false;
                let mut add_existing_clicked = false;

                let full_output = state.egui_ctx.run_ui(raw_input, |ui| {
                    egui::Panel::top("hub_header").show(ui, |ui| {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.heading("CAIRN HUB");
                            ui.separator();
                            ui.label("Cairn Engine 0.1.0 — 3D Game Engine Ecosystem");
                        });
                        ui.add_space(4.0);
                    });

                    egui::Panel::bottom("hub_status").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&state.status_message);
                        });
                    });

                    egui::Panel::right("create_panel")
                        .default_size(320.0)
                        .resizable(false)
                        .show(ui, |ui| {
                            ui.heading("New Project");
                            ui.separator();
                            ui.label("Project Name");
                            ui.text_edit_singleline(&mut state.new_project_name);
                            ui.add_space(4.0);
                            ui.label("Location");
                            ui.text_edit_singleline(&mut state.new_project_parent);
                            ui.add_space(8.0);
                            if ui.button("Create Project").clicked() {
                                create_clicked = true;
                            }

                            ui.add_space(20.0);
                            ui.heading("Open Existing");
                            ui.separator();
                            ui.label("Path to folder or project.cairn");
                            ui.text_edit_singleline(&mut state.existing_project_path);
                            ui.add_space(6.0);
                            if ui.button("Add to Hub").clicked() {
                                add_existing_clicked = true;
                            }
                        });

                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.heading("Recent Projects");
                        ui.separator();
                        if state.catalog.projects.is_empty() {
                            ui.label("No recent projects yet. Create one on the right!");
                        } else {
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                for (idx, proj) in state.catalog.projects.iter().enumerate() {
                                    egui::Frame::group(ui.style()).show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.strong(&proj.name);
                                                ui.small(proj.path.display().to_string());
                                                ui.small(format!("Engine v{}", proj.engine_version));
                                            });
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.button("Remove").clicked() {
                                                        remove_idx = Some(idx);
                                                    }
                                                    if ui.button("Run App").clicked() {
                                                        run_app = Some(proj.path.clone());
                                                    }
                                                    if ui.button("Open in Editor").clicked() {
                                                        open_in_editor = Some(proj.path.clone());
                                                    }
                                                },
                                            );
                                        });
                                    });
                                    ui.add_space(4.0);
                                }
                            });
                        }
                    });
                });

                if create_clicked {
                    let name = state.new_project_name.trim().to_string();
                    if name.is_empty() {
                        state.status_message = "Project name cannot be empty.".to_string();
                    } else {
                        let project_dir = PathBuf::from(state.new_project_parent.trim()).join(&name);
                        match ProjectManifest::create_project_dir(&project_dir, &name) {
                            Ok(_) => {
                                state.catalog.add_or_update(RecentProject {
                                    name: name.clone(),
                                    path: project_dir.clone(),
                                    engine_version: env!("CARGO_PKG_VERSION").to_string(),
                                });
                                let _ = state.catalog.save();
                                state.status_message =
                                    format!("Created project '{}' at {}", name, project_dir.display());
                            }
                            Err(err) => {
                                state.status_message = format!("Failed to create project: {err:#}");
                            }
                        }
                    }
                }

                if add_existing_clicked {
                    let raw_path = PathBuf::from(state.existing_project_path.trim());
                    match ProjectManifest::load(&raw_path) {
                        Ok(manifest) => {
                            let root = if raw_path.is_dir() {
                                raw_path
                            } else {
                                raw_path.parent().unwrap_or(&raw_path).to_path_buf()
                            };
                            state.catalog.add_or_update(RecentProject {
                                name: manifest.name.clone(),
                                path: root.clone(),
                                engine_version: manifest.engine_version,
                            });
                            let _ = state.catalog.save();
                            state.status_message = format!("Added '{}' to Hub.", manifest.name);
                        }
                        Err(err) => {
                            state.status_message = format!("Invalid project: {err:#}");
                        }
                    }
                }

                if let Some(idx) = remove_idx {
                    if idx < state.catalog.projects.len() {
                        let removed = state.catalog.projects.remove(idx);
                        let _ = state.catalog.save();
                        state.status_message = format!("Removed '{}' from recent list.", removed.name);
                    }
                }

                if let Some(path) = open_in_editor {
                    match spawn_binary("cairn-editor", &path) {
                        Ok(()) => {
                            state.status_message =
                                format!("Opened '{}' in Cairn Editor.", path.display());
                        }
                        Err(err) => {
                            state.status_message = format!("Failed to launch Cairn Editor: {err}");
                        }
                    }
                }

                if let Some(path) = run_app {
                    match spawn_binary("cairn-app", &path) {
                        Ok(()) => {
                            state.status_message =
                                format!("Launched '{}' in Cairn Runtime.", path.display());
                        }
                        Err(err) => {
                            state.status_message = format!("Failed to launch Cairn Runtime: {err}");
                        }
                    }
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

                let mut encoder =
                    state
                        .gpu
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("Cairn Hub Encoder"),
                        });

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
                        label: Some("Cairn Hub Egui Pass"),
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

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnHubApp { state: None };
    event_loop.run_app(&mut app)?;
    Ok(())
}
