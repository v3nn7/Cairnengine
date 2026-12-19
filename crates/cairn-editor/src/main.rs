mod icons;
mod panels;

use anyhow::Result;
use cairn_core::{CameraInput, FlyCamera, ProjectManifest, Scene, Time};
use cairn_render::{GpuContext, OffscreenTarget, SceneRenderer, readback_texture_rgba};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransformTool {
    View,
    Move,
    Rotate,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CenterTab {
    Scene,
    Game,
    Graph,
    Code,
    Ui,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Project,
    Mcp,
    Profiler,
    Timeline,
    Landscape,
    Tilemap,
    Collab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightTab {
    Inspector,
    Material,
    Lighting,
    Settings,
}

fn parse_cli_args() -> (Option<PathBuf>, Option<PathBuf>, Option<BottomTab>) {
    let mut project = None;
    let mut screenshot = None;
    let mut bottom_tab = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--project" {
            project = args.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--project=") {
            project = Some(PathBuf::from(rest));
        } else if arg == "--screenshot" {
            screenshot = args.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--screenshot=") {
            screenshot = Some(PathBuf::from(rest));
        } else if arg == "--bottom-tab" {
            bottom_tab = args.next().as_deref().and_then(parse_bottom_tab);
        } else if let Some(rest) = arg.strip_prefix("--bottom-tab=") {
            bottom_tab = parse_bottom_tab(rest);
        }
    }
    (project, screenshot, bottom_tab)
}

fn parse_bottom_tab(s: &str) -> Option<BottomTab> {
    match s.to_ascii_lowercase().as_str() {
        "project" | "assets" | "asset-browser" => Some(BottomTab::Project),
        "mcp" => Some(BottomTab::Mcp),
        "profiler" => Some(BottomTab::Profiler),
        "timeline" => Some(BottomTab::Timeline),
        "landscape" => Some(BottomTab::Landscape),
        "tilemap" => Some(BottomTab::Tilemap),
        "collab" => Some(BottomTab::Collab),
        _ => None,
    }
}

fn add_position_keyframe(
    timeline: &mut cairn_core::Timeline,
    entity_id: u64,
    time: f32,
    position: glam::Vec3,
) {
    if let Some(track) = timeline
        .position_tracks
        .iter_mut()
        .find(|t| t.entity_id == entity_id)
    {
        track.add_keyframe(time, position);
    } else {
        let mut track =
            cairn_core::Vec3Track::new(entity_id, cairn_core::InterpolationMode::SmoothStep);
        track.add_keyframe(time, position);
        timeline.position_tracks.push(track);
    }
}

// Cairn Graphite Dark Theme palette (inspired by reference design)
const U_BG_DEEP: egui::Color32 = egui::Color32::from_rgb(17, 20, 25); // #111419
const U_BG_BAR: egui::Color32 = egui::Color32::from_rgb(22, 26, 33); // #161A21
const U_BG_PANEL: egui::Color32 = egui::Color32::from_rgb(28, 32, 41); // #1C2029
const U_BG_INPUT: egui::Color32 = egui::Color32::from_rgb(19, 22, 29); // #13161D
const U_BG_WIDGET: egui::Color32 = egui::Color32::from_rgb(39, 45, 57); // #272D39
const U_BG_HOVER: egui::Color32 = egui::Color32::from_rgb(51, 59, 74); // #333B4A
const U_BORDER: egui::Color32 = egui::Color32::from_rgb(41, 47, 59); // #292F3B
const U_SUB_BORDER: egui::Color32 = egui::Color32::from_rgb(56, 64, 80); // #384050
const U_BLUE: egui::Color32 = egui::Color32::from_rgb(36, 98, 168); // #2462A8
const U_BLUE_BRIGHT: egui::Color32 = egui::Color32::from_rgb(76, 158, 245); // #4C9EF5
const U_SEL_ROW: egui::Color32 = egui::Color32::from_rgb(36, 59, 86); // #243B56
const U_CARD_BG: egui::Color32 = egui::Color32::from_rgb(33, 38, 48); // #212630
const U_TEXT: egui::Color32 = egui::Color32::from_rgb(226, 232, 240); // #E2E8F0
const U_MUTED: egui::Color32 = egui::Color32::from_rgb(138, 148, 166); // #8A94A6
const U_GREEN_OK: egui::Color32 = egui::Color32::from_rgb(52, 211, 153); // #34D399

fn apply_unity_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();

    visuals.window_fill = U_BG_PANEL;
    visuals.panel_fill = U_BG_PANEL;
    visuals.faint_bg_color = U_BG_INPUT;
    visuals.extreme_bg_color = U_BG_DEEP;
    visuals.override_text_color = Some(U_TEXT);
    visuals.selection.bg_fill = U_BLUE;
    visuals.selection.stroke = egui::Stroke::new(1.0, U_BLUE_BRIGHT);

    visuals.widgets.noninteractive.bg_fill = U_BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, U_BORDER);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(2);

    visuals.widgets.inactive.bg_fill = U_BG_WIDGET;
    visuals.widgets.inactive.weak_bg_fill = U_BG_INPUT;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, U_BORDER);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(3);

    visuals.widgets.hovered.bg_fill = U_BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = U_BG_WIDGET;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, U_SUB_BORDER);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(3);

    visuals.widgets.active.bg_fill = U_BLUE;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, U_BLUE_BRIGHT);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(3);

    ctx.set_visuals(visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 3.0);
        style.spacing.window_margin = egui::Margin::same(6);
    });

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter".to_owned(),
        egui::FontData::from_static(include_bytes!("../../../assets/Inter-Medium.ttf")).into(),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".to_owned());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, "inter".to_owned());
    ctx.set_fonts(fonts);
}

fn unity_tab_bar(ui: &mut egui::Ui, tabs: &[(&str, bool)]) -> Option<usize> {
    let mut clicked = None;
    egui::Frame::new()
        .fill(U_BG_BAR)
        .inner_margin(egui::Margin::symmetric(6, 0))
        .show(ui, |ui| {
            ui.set_height(24.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, (label, active)) in tabs.iter().enumerate() {
                    let fill = if *active { U_BG_PANEL } else { U_BG_BAR };
                    let text_col = if *active { U_TEXT } else { U_MUTED };
                    let btn =
                        egui::Button::new(egui::RichText::new(*label).color(text_col).size(12.0))
                            .fill(fill)
                            .stroke(if *active {
                                egui::Stroke::new(1.0, U_BORDER)
                            } else {
                                egui::Stroke::NONE
                            })
                            .corner_radius(egui::CornerRadius {
                                nw: 3,
                                ne: 3,
                                sw: 0,
                                se: 0,
                            });
                    if ui.add(btn).clicked() {
                        clicked = Some(i);
                    }
                    if *active {
                        let r = ui.min_rect();
                        ui.painter().line_segment(
                            [
                                egui::pos2(r.left() + 1.0, r.top()),
                                egui::pos2(r.right() - 1.0, r.top()),
                            ],
                            egui::Stroke::new(2.0, U_BLUE_BRIGHT),
                        );
                    }
                }
            });
        });
    clicked
}

struct LoadedProject {
    root_dir: PathBuf,
    scene_path: PathBuf,
}

struct EditorState {
    egui_renderer: egui_wgpu::Renderer,
    scene_renderer: SceneRenderer,
    offscreen: OffscreenTarget,
    gpu: GpuContext,
    window: Arc<Window>,
    egui_ctx: egui::Context,
    egui_winit: egui_winit::State,
    viewport_tex_id: egui::TextureId,
    viewport_size_px: [u32; 2],
    viewport_hovered: bool,
    camera: FlyCamera,
    scene: Scene,
    project: Option<LoadedProject>,
    selected_entity_id: Option<u64>,
    collapsed_entities: HashSet<u64>,
    dragging_entity_id: Option<u64>,
    dragging_asset: Option<(u8, String)>,
    renaming_entity_id: Option<u64>,
    rename_buffer: String,
    hierarchy_filter: String,
    asset_filter: String,
    selected_asset: Option<panels::asset_inspector::InspectedAsset>,
    active_tool: TransformTool,
    is_playing: bool,
    is_paused: bool,
    play_scene_backup: Option<Scene>,
    play_camera_backup: Option<FlyCamera>,
    play_velocity_y: f32,
    play_grounded: bool,
    show_gizmos: bool,
    grid_snap: bool,
    shading_mode: cairn_render::ShadingMode,
    gizmo_drag_accum: f32,
    center_tab: CenterTab,
    bottom_tab: BottomTab,
    right_tab: RightTab,
    active_gizmo_axis: Option<usize>,
    hovered_gizmo_axis: Option<usize>,
    undo_stack: Vec<Scene>,
    redo_stack: Vec<Scene>,
    dirty: bool,
    console: Vec<ConsoleEntry>,
    time: Time,
    physics: cairn_core::PhysicsWorld,
    profiler: cairn_core::Profiler,
    timeline: cairn_core::Timeline,
    landscape: cairn_core::Landscape,
    game_ui: cairn_core::game_ui::GameUi,
    quick_open: panels::quick_open::QuickOpenState,
    graph_editor: panels::graph_editor::GraphEditorState,
    code_editor: panels::code_editor::CodeEditorState,
    landscape_editor: panels::landscape_editor::LandscapeEditorState,
    tilemap_palette: panels::tilemap_palette::TilemapPaletteState,
    collab_ui: panels::collab_panel::CollabUiState,
    lighting_panel: panels::lighting_panel::LightingPanelState,
    profiler_panel: panels::profiler_panel::ProfilerPanelState,
    editor_settings: panels::settings_panel::EditorSettings,
    ui_editor: panels::ui_editor::UiEditorState,
    pressed_keys: HashSet<KeyCode>,
    modifiers: winit::keyboard::ModifiersState,
    right_mouse_down: bool,
    mouse_delta: Vec2,
    screenshot_path: Option<PathBuf>,
    screenshot_frames: u32,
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

    fn enter_play_mode(&mut self) {
        if self.is_playing {
            return;
        }
        self.play_scene_backup = Some(self.scene.clone());
        self.play_camera_backup = Some(self.camera.clone());
        self.is_playing = true;
        self.is_paused = false;
        self.play_velocity_y = 0.0;
        self.play_grounded = true;
        self.center_tab = CenterTab::Game;

        let main_cam = self
            .scene
            .entities
            .iter()
            .filter(|e| e.visible && e.camera_component.is_some())
            .max_by_key(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main));
        if let Some(ent) = main_cam
            && let Some(cam_comp) = &ent.camera_component
        {
            let mut pos = self.scene.world_position(ent.id);
            pos.y = pos.y.max(1.7);
            self.camera.position = pos;
            self.camera.yaw = ent.rotation_deg.y.to_radians();
            self.camera.pitch = ent.rotation_deg.x.to_radians();
            self.camera.fov_y_radians = cam_comp.fov_deg.clamp(25.0, 110.0).to_radians();
            self.camera.is_2d = false;
            self.log(
                LogLevel::Ok,
                format!("Entered Play Mode via camera '{}'. (Esc to Stop)", ent.name),
            );
        } else {
            self.camera.position.y = 1.7;
            self.camera.is_2d = false;
            self.log(
                LogLevel::Ok,
                "Entered Play Mode (grounded FPS). WASD: Walk, Space: Jump, Shift: Sprint, Mouse: Look, Esc: Stop.",
            );
        }
    }

    fn exit_play_mode(&mut self) {
        if !self.is_playing {
            return;
        }
        self.is_playing = false;
        self.is_paused = false;
        if let Some(scene_bak) = self.play_scene_backup.take() {
            self.scene = scene_bak;
        }
        if let Some(cam_bak) = self.play_camera_backup.take() {
            self.camera = cam_bak;
        }
        self.center_tab = CenterTab::Scene;
        self.log(
            LogLevel::Info,
            "Stopped Play Mode (scene & camera restored).",
        );
    }

    fn push_undo(&mut self) {
        self.undo_stack.push(self.scene.clone());
        if self.undo_stack.len() > 50 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.dirty = true;
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.scene.clone());
            self.scene = prev;
            if let Some(sel) = self.selected_entity_id
                && !self.scene.entities.iter().any(|e| e.id == sel)
            {
                self.selected_entity_id = self.scene.entities.first().map(|e| e.id);
            }
            self.dirty = true;
            self.log(LogLevel::Info, "Undo applied.");
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.scene.clone());
            self.scene = next;
            self.dirty = true;
            self.log(LogLevel::Info, "Redo applied.");
        }
    }

    fn duplicate_selected(&mut self) {
        if let Some(sel_id) = self.selected_entity_id {
            self.push_undo();
            if let Some(new_id) = self.scene.duplicate_entity(sel_id) {
                self.selected_entity_id = Some(new_id);
                self.log(
                    LogLevel::Info,
                    format!("Duplicated entity id={sel_id} -> id={new_id}."),
                );
            }
        }
    }

    fn focus_selected(&mut self) {
        if let Some(sel_id) = self.selected_entity_id
            && let Some(ent) = self.scene.entities.iter().find(|e| e.id == sel_id)
        {
            let extent = ent.scale.max_element();
            let wp = self.scene.world_position(sel_id);
            self.camera.focus_on(wp, extent);
        }
    }

    fn frame_scene(&mut self) {
        if let Some((min_v, max_v)) = self.scene.bounds() {
            let center = (min_v + max_v) * 0.5;
            let extent = ((max_v - min_v).length() * 0.35).max(2.0);
            self.camera.focus_on(center, extent);
            self.log(LogLevel::Info, "Framed entire scene.");
        }
    }

    fn export_scene_obj(&mut self) {
        let out_path = if let Some(proj) = &self.project {
            proj.root_dir.join("export.obj")
        } else {
            PathBuf::from("cairn_scene.obj")
        };
        match self.scene.export_obj(&out_path) {
            Ok(()) => self.log(
                LogLevel::Ok,
                format!("Exported Wavefront OBJ to {}", out_path.display()),
            ),
            Err(err) => self.log(LogLevel::Warn, format!("OBJ export failed: {err:#}")),
        }
    }

    fn export_scene_glb(&mut self) {
        let out_path = if let Some(proj) = &self.project {
            proj.root_dir.join("export.glb")
        } else {
            PathBuf::from("cairn_scene.glb")
        };
        match self.scene.export_glb(&out_path) {
            Ok(()) => self.log(
                LogLevel::Ok,
                format!("Exported glTF 2.0 binary to {}", out_path.display()),
            ),
            Err(err) => self.log(LogLevel::Warn, format!("GLB export failed: {err:#}")),
        }
    }

    fn save_scene(&mut self) {
        if let Some(proj) = &self.project {
            match self.scene.save(&proj.scene_path) {
                Ok(()) => {
                    self.dirty = false;
                    self.log(
                        LogLevel::Ok,
                        format!("Saved scene to {}", proj.scene_path.display()),
                    );
                }
                Err(err) => self.log(LogLevel::Warn, format!("Failed to save scene: {err:#}")),
            }
        } else {
            self.log(
                LogLevel::Warn,
                "No project loaded (--project <path>). Running in sandbox mode.",
            );
        }
    }

    fn launch_standalone(&mut self) {
        if self.project.is_some() {
            self.save_scene();
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        let app_bin = exe_dir.as_ref().map(|d| {
            let name = if cfg!(windows) {
                "cairn-app.exe"
            } else {
                "cairn-app"
            };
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
    screenshot_arg: Option<PathBuf>,
    bottom_tab_arg: Option<BottomTab>,
    state: Option<EditorState>,
}

impl ApplicationHandler for CairnEditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let mut console = vec![ConsoleEntry {
            level: LogLevel::Info,
            message: "Cairn Engine 0.1.0 initialized (wgpu 30 + egui).".to_string(),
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
                                message: format!(
                                    "Loaded project '{}' ({})",
                                    manifest.name,
                                    scene_path.display()
                                ),
                            });
                            s
                        }
                        Err(err) => {
                            console.push(ConsoleEntry {
                                level: LogLevel::Warn,
                                message: format!(
                                    "Could not load scene: {err:#}. Using default scene."
                                ),
                            });
                            Scene::default_demo()
                        }
                    };
                    let title = format!("Cairn Editor — {} — Main Scene", manifest.name);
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
            (
                None,
                Scene::default_demo(),
                "Cairn Editor — Main Scene — Vulkan".to_string(),
            )
        };
        console.push(ConsoleEntry {
            level: LogLevel::Ok,
            message: format!("Loaded {} ({} objects).", scene.name, scene.entities.len()),
        });

        let attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(winit::dpi::LogicalSize::new(1480.0, 900.0));
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("create editor window"),
        );
        let gpu = GpuContext::new(window.clone()).expect("init GPU context");

        let egui_ctx = egui::Context::default();
        apply_unity_theme(&egui_ctx);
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
            if self.screenshot_arg.is_some() {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                gpu.surface_format()
            },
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

        let selected_entity_id = scene
            .entities
            .get(3)
            .or_else(|| scene.entities.first())
            .map(|e| e.id);

        self.state = Some(EditorState {
            egui_renderer,
            scene_renderer,
            offscreen,
            gpu,
            window,
            egui_ctx,
            egui_winit,
            viewport_tex_id,
            viewport_size_px: [960, 540],
            viewport_hovered: false,
            camera: FlyCamera::default(),
            scene,
            project,
            selected_entity_id,
            collapsed_entities: HashSet::new(),
            dragging_entity_id: None,
            dragging_asset: None,
            renaming_entity_id: None,
            rename_buffer: String::new(),
            hierarchy_filter: String::new(),
            asset_filter: String::new(),
            selected_asset: None,
            active_tool: TransformTool::Move,
            is_playing: false,
            is_paused: false,
            play_scene_backup: None,
            play_camera_backup: None,
            play_velocity_y: 0.0,
            play_grounded: true,
            show_gizmos: true,
            grid_snap: false,
            shading_mode: cairn_render::ShadingMode::Shaded,
            gizmo_drag_accum: 0.0,
            center_tab: CenterTab::Scene,
            bottom_tab: self.bottom_tab_arg.unwrap_or(BottomTab::Project),
            right_tab: RightTab::Inspector,
            active_gizmo_axis: None,
            hovered_gizmo_axis: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            dirty: false,
            console,
            time: Time::new(),
            physics: cairn_core::PhysicsWorld::new(),
            profiler: cairn_core::Profiler::new(),
            timeline: cairn_core::Timeline::default(),
            landscape: cairn_core::Landscape::new(32, 32, 1.0),
            game_ui: cairn_core::game_ui::GameUi::default(),
            quick_open: panels::quick_open::QuickOpenState::default(),
            graph_editor: panels::graph_editor::GraphEditorState::default(),
            code_editor: panels::code_editor::CodeEditorState::default(),
            landscape_editor: panels::landscape_editor::LandscapeEditorState::default(),
            tilemap_palette: panels::tilemap_palette::TilemapPaletteState::default(),
            collab_ui: panels::collab_panel::CollabUiState::default(),
            lighting_panel: panels::lighting_panel::LightingPanelState::default(),
            profiler_panel: panels::profiler_panel::ProfilerPanelState::default(),
            editor_settings: panels::settings_panel::EditorSettings::default(),
            ui_editor: panels::ui_editor::UiEditorState::default(),
            pressed_keys: HashSet::new(),
            modifiers: winit::keyboard::ModifiersState::empty(),
            right_mouse_down: false,
            mouse_delta: Vec2::ZERO,
            screenshot_path: self.screenshot_arg.clone(),
            screenshot_frames: 0,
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
            && state.viewport_hovered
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
            WindowEvent::ModifiersChanged(new_mods) => {
                state.modifiers = new_mods.state();
            }
            WindowEvent::Focused(false) => {
                state.pressed_keys.clear();
                state.modifiers = winit::keyboard::ModifiersState::empty();
                state.right_mouse_down = false;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => {
                            let ctrl = state.modifiers.control_key()
                                || state.pressed_keys.contains(&KeyCode::ControlLeft)
                                || state.pressed_keys.contains(&KeyCode::ControlRight);
                            let shift = state.modifiers.shift_key()
                                || state.pressed_keys.contains(&KeyCode::ShiftLeft)
                                || state.pressed_keys.contains(&KeyCode::ShiftRight);
                            if ctrl && shift && code == KeyCode::KeyZ {
                                state.redo();
                            } else if ctrl && code == KeyCode::KeyZ {
                                state.undo();
                            } else if ctrl && code == KeyCode::KeyY {
                                state.redo();
                            } else if ctrl && code == KeyCode::KeyD {
                                state.duplicate_selected();
                            } else if ctrl && code == KeyCode::KeyS {
                                state.save_scene();
                            } else if state.is_playing && code == KeyCode::Escape {
                                state.exit_play_mode();
                            } else if !ctrl
                                && !state.is_playing
                                && !state.right_mouse_down
                                && !state.egui_ctx.egui_wants_keyboard_input()
                            {
                                match code {
                                    KeyCode::KeyF => state.focus_selected(),
                                    KeyCode::Home => state.frame_scene(),
                                    KeyCode::KeyQ => state.active_tool = TransformTool::View,
                                    KeyCode::KeyW => state.active_tool = TransformTool::Move,
                                    KeyCode::KeyE => state.active_tool = TransformTool::Rotate,
                                    KeyCode::KeyR => state.active_tool = TransformTool::Scale,
                                    KeyCode::Delete => {
                                        if let Some(sel_id) = state.selected_entity_id {
                                            state.push_undo();
                                            let removed =
                                                state.scene.delete_entity_recursive(sel_id);
                                            state.selected_entity_id =
                                                state.scene.entities.first().map(|e| e.id);
                                            state.log(
                                                LogLevel::Info,
                                                format!("Deleted GameObject id={sel_id} ({removed} total)."),
                                            );
                                        }
                                    }
                                    _ => {}
                                }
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
                state.profiler_panel.push_frame_ms(dt * 1000.0);

                let play_controls =
                    state.is_playing && !state.is_paused && state.center_tab == CenterTab::Game;
                if play_controls {
                    // Grounded FPS player controller (no flying — XZ walk + gravity + Space jump)
                    if state.viewport_hovered {
                        state.camera.yaw -= state.mouse_delta.x * 0.003;
                        state.camera.pitch =
                            (state.camera.pitch - state.mouse_delta.y * 0.003).clamp(-1.45, 1.45);
                    }
                    let mut fwd = state.camera.forward();
                    fwd.y = 0.0;
                    let fwd = fwd.normalize_or_zero();
                    let right = fwd.cross(glam::Vec3::Y).normalize_or_zero();
                    let mut move_dir = glam::Vec3::ZERO;
                    if state.pressed_keys.contains(&KeyCode::KeyW)
                        || state.pressed_keys.contains(&KeyCode::ArrowUp)
                    {
                        move_dir += fwd;
                    }
                    if state.pressed_keys.contains(&KeyCode::KeyS)
                        || state.pressed_keys.contains(&KeyCode::ArrowDown)
                    {
                        move_dir -= fwd;
                    }
                    if state.pressed_keys.contains(&KeyCode::KeyD)
                        || state.pressed_keys.contains(&KeyCode::ArrowRight)
                    {
                        move_dir += right;
                    }
                    if state.pressed_keys.contains(&KeyCode::KeyA)
                        || state.pressed_keys.contains(&KeyCode::ArrowLeft)
                    {
                        move_dir -= right;
                    }
                    if move_dir.length_squared() > 0.0 {
                        let speed = if state.pressed_keys.contains(&KeyCode::ShiftLeft) {
                            8.5
                        } else {
                            4.5
                        };
                        state.camera.position += move_dir.normalize() * speed * dt;
                    }
                    const EYE_HEIGHT: f32 = 1.7;
                    const GRAVITY: f32 = 18.0;
                    const JUMP_VELOCITY: f32 = 6.5;
                    let prev_y = state.camera.position.y;
                    if state.play_grounded && state.pressed_keys.contains(&KeyCode::Space) {
                        state.play_velocity_y = JUMP_VELOCITY;
                        state.play_grounded = false;
                    }
                    state.play_velocity_y -= GRAVITY * dt;
                    state.camera.position.y += state.play_velocity_y * dt;
                    state.camera.position = resolve_player_collision(
                        state.camera.position,
                        prev_y,
                        EYE_HEIGHT,
                        &mut state.play_velocity_y,
                        &mut state.play_grounded,
                        &state.scene,
                    );
                } else if state.right_mouse_down && state.viewport_hovered {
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

                if state.is_playing && !state.is_paused {
                    let phys_start = std::time::Instant::now();
                    state.physics.step(&mut state.scene, dt);
                    state.profiler.record("Physics", phys_start.elapsed());
                }
                if state.timeline.playing {
                    state.timeline.advance(dt);
                    state.timeline.apply_to_scene(&mut state.scene);
                }

                let render_start = std::time::Instant::now();
                state.scene_renderer.render_to_view_with_mode(
                    &state.gpu.device,
                    &state.gpu.queue,
                    &mut encoder,
                    &state.offscreen.view,
                    &state.offscreen.depth.view,
                    state.offscreen.width,
                    state.offscreen.height,
                    &state.camera,
                    &state.scene,
                    state.shading_mode,
                );
                state
                    .profiler
                    .record("RenderEncode", render_start.elapsed());

                let raw_input = state.egui_winit.take_egui_input(&state.window);
                let mut action_save = false;
                let mut action_reset_demo_scene = false;
                let mut action_add_cube = false;
                let mut action_add_empty: Option<Option<u64>> = None;
                let mut action_add_mesh_child: Option<(
                    Option<u64>,
                    cairn_core::MeshKind,
                    &'static str,
                )> = None;
                let mut action_add_light: Option<Option<u64>> = None;
                let mut action_add_camera: Option<Option<u64>> = None;
                let mut action_add_component: Option<&'static str> = None;
                let mut action_delete_entity: Option<u64> = None;
                let mut action_duplicate_entity: Option<u64> = None;
                let mut action_focus_entity: Option<u64> = None;
                let mut action_reparent: Option<(u64, Option<u64>)> = None;
                let mut action_rename_entity: Option<u64> = None;
                let mut inspector_panel_rect: Option<egui::Rect> = None;
                let mut viewport_panel_rect: Option<egui::Rect> = None;
                let mut dropped_asset_on_scene: Option<(u8, String, egui::Pos2)> = None;
                let mut dropped_asset_on_inspector: Option<(u8, String)> = None;
                let mut action_delete_selected = false;
                let mut action_run = false;
                let mut action_toggle_play = false;
                let mut action_clear_console = false;
                let mut action_timeline_log: Option<String> = None;
                let mut action_step = false;
                let mut action_undo = false;
                let mut action_redo = false;
                let mut action_duplicate = false;
                let mut action_export_obj = false;
                let mut action_export_glb = false;
                let mut action_push_undo = false;
                let mut action_reset_transform = false;
                let mut action_snap_ground = false;
                let mut action_spawn_cairn = false;
                let mut action_toggle_2d = false;
                let mut action_frame_scene = false;
                let mut action_scene_stats = false;
                let mut action_help_controls = false;
                let mut picked_entity_id: Option<Option<u64>> = None;
                let mut gizmo_delta: Option<(usize, f32)> = None;
                let mut ctrl_snap_held = false;
                let mut viewport_scroll_y = 0.0_f32;
                let mut viewport_orbit_delta = egui::Vec2::ZERO;
                let mut viewport_pan_delta = egui::Vec2::ZERO;

                let full_output = state.egui_ctx.run_ui(raw_input, |ui| {
                    // 1. Top Menu Bar (File, Edit, View, GameObject, Component, Tools, Window, Help)
                    egui::Panel::top("menu_bar")
                        .frame(egui::Frame::new().fill(U_BG_DEEP).inner_margin(egui::Margin::symmetric(10, 3)))
                        .show(ui, |ui| {
                            ui.columns(3, |cols| {
                                cols[0].horizontal(|ui| {
                                    ui.menu_button("File", |ui| {
                                        if ui.button("New Demo Scene").clicked() {
                                            action_reset_demo_scene = true;
                                            ui.close();
                                        }
                                        if ui.button("Save Scene").clicked() {
                                            action_save = true;
                                            ui.close();
                                        }
                                        if ui.button("Export Wavefront OBJ").clicked() {
                                            action_export_obj = true;
                                            ui.close();
                                        }
                                        if ui.button("Export glTF (.glb)").clicked() {
                                            action_export_glb = true;
                                            ui.close();
                                        }
                                        if ui.button("Build & Run").clicked() {
                                            action_run = true;
                                            ui.close();
                                        }
                                    });
                                    ui.menu_button("Edit", |ui| {
                                        if ui.button("Undo (Ctrl+Z)").clicked() {
                                            action_undo = true;
                                            ui.close();
                                        }
                                        if ui.button("Redo (Ctrl+Y)").clicked() {
                                            action_redo = true;
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Duplicate (Ctrl+D)").clicked() {
                                            action_duplicate = true;
                                            ui.close();
                                        }
                                        if ui.button("Delete Selected").clicked() {
                                            action_delete_selected = true;
                                            ui.close();
                                        }
                                    });
                                    ui.menu_button("View", |ui| {
                                        if ui.button("Frame Scene (Home)").clicked() {
                                            action_frame_scene = true;
                                            ui.close();
                                        }
                                        if ui.button("Toggle 2D / 3D").clicked() {
                                            action_toggle_2d = true;
                                            ui.close();
                                        }
                                        if ui.button("Toggle Gizmos").clicked() {
                                            state.show_gizmos = !state.show_gizmos;
                                            ui.close();
                                        }
                                    });
                                    ui.menu_button("GameObject", |ui| {
                                        if ui.button("Create Empty").clicked() {
                                            action_add_empty = Some(None);
                                            ui.close();
                                        }
                                        if ui.button("3D Object -> Cube").clicked() {
                                            action_add_cube = true;
                                            ui.close();
                                        }
                                        if ui.button("3D Object -> Plane").clicked() {
                                            action_add_mesh_child = Some((None, cairn_core::MeshKind::Plane, "Plane"));
                                            ui.close();
                                        }
                                        if ui.button("Light -> Point Light").clicked() {
                                            action_add_light = Some(None);
                                            ui.close();
                                        }
                                        if ui.button("Camera").clicked() {
                                            action_add_camera = Some(None);
                                            ui.close();
                                        }
                                        if ui.button("Procedural Cairn Stack").clicked() {
                                            action_spawn_cairn = true;
                                            ui.close();
                                        }
                                    });
                                    ui.menu_button("Component", |ui| {
                                        let has_sel = state.selected_entity_id.is_some();
                                        for (label, key) in [
                                            ("Rendering -> Mesh Renderer", "mesh"),
                                            ("Physics -> Rigidbody", "rigidbody"),
                                            ("Physics -> Box Collider", "collider"),
                                            ("Rendering -> Light", "light"),
                                            ("Rendering -> Camera", "camera"),
                                            ("Scripts -> Script", "script"),
                                            ("Audio -> Audio Source", "audio"),
                                        ] {
                                            if ui.add_enabled(has_sel, egui::Button::new(label)).clicked() {
                                                action_add_component = Some(key);
                                                ui.close();
                                            }
                                        }
                                    });
                                    ui.menu_button("Tools", |ui| {
                                        if ui.button("Scene Stats").clicked() {
                                            action_scene_stats = true;
                                            ui.close();
                                        }
                                    });
                                    ui.menu_button("Window", |ui| {
                                        if ui.button("Quick Open (Ctrl+P)").clicked() {
                                            state.quick_open.open = true;
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Scene View").clicked() {
                                            state.center_tab = CenterTab::Scene;
                                            ui.close();
                                        }
                                        if ui.button("Game View").clicked() {
                                            state.center_tab = CenterTab::Game;
                                            ui.close();
                                        }
                                        if ui.button("Graph Editor (Visual Scripting)").clicked() {
                                            state.center_tab = CenterTab::Graph;
                                            ui.close();
                                        }
                                        if ui.button("Code Editor (Rust Scripts)").clicked() {
                                            state.center_tab = CenterTab::Code;
                                            ui.close();
                                        }
                                        if ui.button("UI Editor").clicked() {
                                            state.center_tab = CenterTab::Ui;
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Inspector").clicked() {
                                            state.right_tab = RightTab::Inspector;
                                            ui.close();
                                        }
                                        if ui.button("Material Editor").clicked() {
                                            state.right_tab = RightTab::Material;
                                            ui.close();
                                        }
                                        if ui.button("Lighting Panel").clicked() {
                                            state.right_tab = RightTab::Lighting;
                                            ui.close();
                                        }
                                        if ui.button("Editor Settings").clicked() {
                                            state.right_tab = RightTab::Settings;
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Asset Browser").clicked() {
                                            state.bottom_tab = BottomTab::Project;
                                            ui.close();
                                        }
                                        if ui.button("MCP Server").clicked() {
                                            state.bottom_tab = BottomTab::Mcp;
                                            ui.close();
                                        }
                                        if ui.button("Profiler").clicked() {
                                            state.bottom_tab = BottomTab::Profiler;
                                            ui.close();
                                        }
                                        if ui.button("Timeline").clicked() {
                                            state.bottom_tab = BottomTab::Timeline;
                                            ui.close();
                                        }
                                        if ui.button("Landscape Editor").clicked() {
                                            state.bottom_tab = BottomTab::Landscape;
                                            ui.close();
                                        }
                                        if ui.button("Tilemap Palette").clicked() {
                                            state.bottom_tab = BottomTab::Tilemap;
                                            ui.close();
                                        }
                                        if ui.button("Collaboration").clicked() {
                                            state.bottom_tab = BottomTab::Collab;
                                            ui.close();
                                        }
                                    });
                                    ui.menu_button("Help", |ui| {
                                        if ui.button("Controls & Shortcuts").clicked() {
                                            action_help_controls = true;
                                            ui.close();
                                        }
                                        let _ = ui.button("Cairn Documentation");
                                    });
                                });
                                cols[1].centered_and_justified(|ui| {
                                    let proj_label = state
                                        .project
                                        .as_ref()
                                        .and_then(|p| p.root_dir.file_name())
                                        .and_then(|n| n.to_str())
                                        .unwrap_or(&state.scene.name);
                                    ui.label(
                                        egui::RichText::new(format!("Project: {proj_label}"))
                                            .color(U_MUTED)
                                            .size(11.5),
                                    );
                                });
                                cols[2].with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(egui::RichText::new("Cairn Engine v0.1.0").color(U_MUTED).size(11.0));
                                });
                            });
                        });

                    // 2. Main Transport Toolbar (File Actions | Play/Pause/Stop + Tools | Telemetry)
                    egui::Panel::top("toolbar")
                        .frame(
                            egui::Frame::new()
                                .fill(U_BG_BAR)
                                .stroke(egui::Stroke::new(1.0, U_BORDER))
                                .inner_margin(egui::Margin::symmetric(10, 4)),
                        )
                        .show(ui, |ui| {
                            ui.columns(3, |cols| {
                                // Left: Save + Undo/Redo + +Cube
                                cols[0].horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    let save_label = if state.dirty { "Save*" } else { "Save" };
                                    if ui.button(egui::RichText::new(save_label).size(11.5)).clicked() {
                                        action_save = true;
                                    }
                                    if ui.button(egui::RichText::new("Undo").size(11.5)).on_hover_text("Undo (Ctrl+Z)").clicked() {
                                        action_undo = true;
                                    }
                                    if ui.button(egui::RichText::new("Redo").size(11.5)).on_hover_text("Redo (Ctrl+Y)").clicked() {
                                        action_redo = true;
                                    }
                                    if ui.button(egui::RichText::new("+ Cube").size(11.5)).clicked() {
                                        action_add_cube = true;
                                    }
                                });

                                // Center: Play | Pause | Step  +  View | Move | Rotate | Scale | Snap
                                cols[1].centered_and_justified(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        let sz = egui::vec2(28.0, 22.0);
                                        let play_tip = if state.is_playing {
                                            "Stop Play Mode (Esc)"
                                        } else {
                                            "Play in Editor (Game View)"
                                        };
                                        if icons::icon_button(ui, sz, state.is_playing, U_BLUE, U_BG_WIDGET, play_tip, icons::draw_play).clicked() {
                                            action_toggle_play = true;
                                        }
                                        if icons::icon_button(ui, sz, state.is_paused, U_BLUE, U_BG_WIDGET, "Pause", icons::draw_pause).clicked() {
                                            state.is_paused = !state.is_paused;
                                        }
                                        if icons::icon_button(ui, sz, false, U_BLUE, U_BG_WIDGET, "Step Frame", icons::draw_step).clicked() {
                                            action_step = true;
                                        }
                                        ui.add_space(6.0);
                                        if icons::icon_button(ui, egui::vec2(26.0, 22.0), state.active_tool == TransformTool::View, U_BLUE, U_BG_WIDGET, "View / Orbit (Q)", icons::draw_pan).clicked() {
                                            state.active_tool = TransformTool::View;
                                        }
                                        if icons::icon_button(ui, egui::vec2(26.0, 22.0), state.active_tool == TransformTool::Move, U_BLUE, U_BG_WIDGET, "Move Tool (W)", icons::draw_move).clicked() {
                                            state.active_tool = TransformTool::Move;
                                        }
                                        if icons::icon_button(ui, egui::vec2(26.0, 22.0), state.active_tool == TransformTool::Rotate, U_BLUE, U_BG_WIDGET, "Rotate Tool (E)", icons::draw_rotate).clicked() {
                                            state.active_tool = TransformTool::Rotate;
                                        }
                                        if icons::icon_button(ui, egui::vec2(26.0, 22.0), state.active_tool == TransformTool::Scale, U_BLUE, U_BG_WIDGET, "Scale Tool (R)", icons::draw_scale).clicked() {
                                            state.active_tool = TransformTool::Scale;
                                        }
                                        let snap_btn = egui::Button::new(
                                            egui::RichText::new("Snap")
                                                .size(11.0)
                                                .color(if state.grid_snap { egui::Color32::WHITE } else { U_MUTED }),
                                        )
                                        .fill(if state.grid_snap { U_BLUE } else { U_BG_WIDGET });
                                        if ui.add(snap_btn).on_hover_text("Toggle Grid Snap (Ctrl-drag)").clicked() {
                                            state.grid_snap = !state.grid_snap;
                                        }
                                    });
                                });

                                // Right: Renderer telemetry + FPS
                                cols[2].with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let fps_val = state.time.fps();
                                        let fps_text = if fps_val < 1.0 {
                                            "--".to_string()
                                        } else {
                                            format!("{fps_val:.0}")
                                        };
                                        ui.label(
                                            egui::RichText::new(format!("FPS: {fps_text}"))
                                                .color(U_TEXT)
                                                .size(11.0),
                                        );
                                        ui.label(
                                            egui::RichText::new("•  MCP: Idle  •")
                                                .color(U_MUTED)
                                                .size(11.0),
                                        );
                                        ui.label(
                                            egui::RichText::new("Renderer: wgpu 30 | Vulkan")
                                                .color(U_MUTED)
                                                .size(11.0),
                                        );
                                    },
                                );
                            });
                        });

                    // 3. Left Panel: Hierarchy
                    egui::Panel::left("hierarchy")
                        .default_size(240.0)
                        .resizable(true)
                        .frame(egui::Frame::new().fill(U_BG_PANEL).stroke(egui::Stroke::new(1.0, U_BORDER)))
                        .show(ui, |ui| {
                            unity_tab_bar(ui, &[("Hierarchy", true)]);
                            ui.add_space(4.0);
                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.menu_button("+", |ui| {
                                            if ui.button("Create Empty").clicked() {
                                                action_add_empty = Some(None);
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui.button("3D Object -> Cube").clicked() {
                                                action_add_mesh_child = Some((None, cairn_core::MeshKind::Cube, "Cube"));
                                                ui.close();
                                            }
                                            if ui.button("3D Object -> Plane").clicked() {
                                                action_add_mesh_child = Some((None, cairn_core::MeshKind::Plane, "Plane"));
                                                ui.close();
                                            }
                                            if ui.button("Procedural Cairn Stack").clicked() {
                                                action_spawn_cairn = true;
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui.button("Light -> Point Light").clicked() {
                                                action_add_light = Some(None);
                                                ui.close();
                                            }
                                            if ui.button("Camera").clicked() {
                                                action_add_camera = Some(None);
                                                ui.close();
                                            }
                                        });
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.hierarchy_filter)
                                                .hint_text("Search...")
                                                .desired_width(f32::INFINITY),
                                        );
                                    });
                                });
                            ui.separator();

                            egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    let header_resp = ui.horizontal(|ui| {
                                        let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                                        icons::draw_cube_icon(ui.painter(), icon_rect, U_BLUE_BRIGHT);
                                        ui.label(
                                            egui::RichText::new(&state.scene.name)
                                                .strong()
                                                .size(12.0),
                                        );
                                    }).response;
                                    header_resp.context_menu(|ui| {
                                        if ui.button("Create Empty").clicked() {
                                            action_add_empty = Some(None);
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Create Cube").clicked() {
                                            action_add_mesh_child = Some((None, cairn_core::MeshKind::Cube, "Cube"));
                                            ui.close();
                                        }
                                        if ui.button("Create Plane").clicked() {
                                            action_add_mesh_child = Some((None, cairn_core::MeshKind::Plane, "Plane"));
                                            ui.close();
                                        }
                                        if ui.button("Create Point Light").clicked() {
                                            action_add_light = Some(None);
                                            ui.close();
                                        }
                                        if ui.button("Create Camera").clicked() {
                                            action_add_camera = Some(None);
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Procedural Cairn Stack").clicked() {
                                            action_spawn_cairn = true;
                                            ui.close();
                                        }
                                    });
                                    ui.add_space(4.0);

                                    let filter = state.hierarchy_filter.to_lowercase();
                                    let all_targets: Vec<(u64, String)> = state
                                        .scene
                                        .entities
                                        .iter()
                                        .map(|e| (e.id, e.name.clone()))
                                        .collect();

                                    let rows = build_hierarchy_rows(
                                        &state.scene,
                                        &state.collapsed_entities,
                                        &filter,
                                    );

                                    egui::ScrollArea::vertical().show(ui, |ui| {
                                        for (entity_id, depth, has_children) in rows {
                                            let Some(ent_snapshot) = state
                                                .scene
                                                .entities
                                                .iter()
                                                .find(|e| e.id == entity_id)
                                                .map(|e| (
                                                    e.name.clone(),
                                                    e.visible,
                                                    e.mesh,
                                                    e.has_mesh_renderer,
                                                    e.parent_id,
                                                    e.light.is_some(),
                                                    e.camera_component.is_some(),
                                                ))
                                            else {
                                                continue;
                                            };
                                            let (ent_name, ent_visible, ent_mesh, ent_has_mesh, ent_parent, has_light, has_cam) = ent_snapshot;
                                            let selected = state.selected_entity_id == Some(entity_id);
                                            let row_fill = if selected {
                                                U_SEL_ROW
                                            } else {
                                                egui::Color32::TRANSPARENT
                                            };
                                            let valid_parents: Vec<(u64, String)> = all_targets
                                                .iter()
                                                .filter(|(tid, _)| {
                                                    *tid != entity_id
                                                        && Some(*tid) != ent_parent
                                                        && !state.scene.is_descendant(*tid, entity_id)
                                                })
                                                .cloned()
                                                .collect();

                                            egui::Frame::new()
                                                .fill(row_fill)
                                                .corner_radius(2.0)
                                                .inner_margin(egui::Margin::symmetric(6, 3))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.add_space(4.0 + depth as f32 * 14.0);
                                                        if has_children && filter.is_empty() {
                                                            let is_collapsed = state.collapsed_entities.contains(&entity_id);
                                                            let arrow = if is_collapsed { "▸" } else { "▾" };
                                                            if ui.add(
                                                                egui::Button::new(egui::RichText::new(arrow).size(10.0).color(U_MUTED))
                                                                    .frame(false)
                                                                    .min_size(egui::vec2(12.0, 12.0)),
                                                            ).clicked() {
                                                                if is_collapsed {
                                                                    state.collapsed_entities.remove(&entity_id);
                                                                } else {
                                                                    state.collapsed_entities.insert(entity_id);
                                                                }
                                                            }
                                                        } else {
                                                            ui.add_space(12.0);
                                                        }
                                                        let (ico_rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                                                        let ico_col = if selected {
                                                            egui::Color32::WHITE
                                                        } else if has_light {
                                                            egui::Color32::from_rgb(245, 208, 105)
                                                        } else if has_cam {
                                                            egui::Color32::from_rgb(165, 220, 165)
                                                        } else if !ent_has_mesh {
                                                            U_MUTED
                                                        } else {
                                                            egui::Color32::from_rgb(150, 185, 220)
                                                        };
                                                        if ent_has_mesh {
                                                            match ent_mesh {
                                                                cairn_core::MeshKind::Cube => icons::draw_cube_icon(ui.painter(), ico_rect, ico_col),
                                                                cairn_core::MeshKind::Plane => icons::draw_plane_icon(ui.painter(), ico_rect, ico_col),
                                                            }
                                                        } else {
                                                            ui.painter().circle_stroke(ico_rect.center(), 4.5, egui::Stroke::new(1.2, ico_col));
                                                        }

                                                        if state.renaming_entity_id == Some(entity_id) {
                                                            let edit = ui.add(
                                                                egui::TextEdit::singleline(
                                                                    &mut state.rename_buffer,
                                                                )
                                                                .desired_width(120.0),
                                                            );
                                                            if !edit.has_focus() {
                                                                edit.request_focus();
                                                            }
                                                            let esc = ui.input(|i| {
                                                                i.key_pressed(egui::Key::Escape)
                                                            });
                                                            let enter = ui.input(|i| {
                                                                i.key_pressed(egui::Key::Enter)
                                                            });
                                                            if esc {
                                                                state.renaming_entity_id = None;
                                                            } else if enter || edit.lost_focus() {
                                                                if let Some(entity) = state.scene.entities.iter_mut().find(|e| e.id == entity_id)
                                                                    && apply_entity_rename(
                                                                        &mut entity.name,
                                                                        &state.rename_buffer,
                                                                    )
                                                                {
                                                                    state.dirty = true;
                                                                }
                                                                state.renaming_entity_id = None;
                                                            }
                                                        } else {
                                                            let resp = ui.add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(&ent_name)
                                                                        .size(12.0)
                                                                        .color(if ent_visible {
                                                                            U_TEXT
                                                                        } else {
                                                                            U_MUTED
                                                                        }),
                                                                )
                                                                .sense(egui::Sense::click_and_drag())
                                                                .selectable(false),
                                                            );
                                                            if resp.clicked() {
                                                                state.selected_entity_id = Some(entity_id);
                                                            }
                                                            if resp.double_clicked() {
                                                                state.selected_entity_id = Some(entity_id);
                                                                state.renaming_entity_id = Some(entity_id);
                                                                state.rename_buffer = ent_name.clone();
                                                            }
                                                            if resp.drag_started_by(egui::PointerButton::Primary) {
                                                                state.dragging_entity_id = Some(entity_id);
                                                            }
                                                            if let Some(drag_id) = state.dragging_entity_id {
                                                                let can_drop = drag_id != entity_id
                                                                    && !state.scene.is_descendant(entity_id, drag_id);
                                                                let ptr_pos = ui.input(|i| i.pointer.hover_pos());
                                                                let row_rect = resp.rect.expand2(egui::vec2(6.0, 2.0));
                                                                if can_drop && ptr_pos.is_some_and(|p| row_rect.contains(p)) {
                                                                    ui.painter().rect_stroke(
                                                                        row_rect,
                                                                        2.0,
                                                                        egui::Stroke::new(1.5, U_BLUE_BRIGHT),
                                                                        egui::StrokeKind::Inside,
                                                                    );
                                                                    if ui.input(|i| i.pointer.any_released()) {
                                                                        action_reparent = Some((drag_id, Some(entity_id)));
                                                                        state.dragging_entity_id = None;
                                                                    }
                                                                }
                                                            }
                                                            resp.context_menu(|ui| {
                                                                state.selected_entity_id = Some(entity_id);
                                                                if ui.button("Create Empty Child").clicked() {
                                                                    action_add_empty = Some(Some(entity_id));
                                                                    ui.close();
                                                                }
                                                                if ui.button("Create Child Cube").clicked() {
                                                                    action_add_mesh_child = Some((Some(entity_id), cairn_core::MeshKind::Cube, "Cube"));
                                                                    ui.close();
                                                                }
                                                                if ui.button("Create Child Plane").clicked() {
                                                                    action_add_mesh_child = Some((Some(entity_id), cairn_core::MeshKind::Plane, "Plane"));
                                                                    ui.close();
                                                                }
                                                                if ui.button("Create Child Light").clicked() {
                                                                    action_add_light = Some(Some(entity_id));
                                                                    ui.close();
                                                                }
                                                                ui.separator();
                                                                if ui.button("Rename").clicked() {
                                                                    action_rename_entity = Some(entity_id);
                                                                    ui.close();
                                                                }
                                                                if ui.button("Duplicate").clicked() {
                                                                    action_duplicate_entity = Some(entity_id);
                                                                    ui.close();
                                                                }
                                                                if ui.button("Focus (F)").clicked() {
                                                                    action_focus_entity = Some(entity_id);
                                                                    ui.close();
                                                                }
                                                                if ent_parent.is_some() && ui.button("Unparent").clicked() {
                                                                    action_reparent = Some((entity_id, None));
                                                                    ui.close();
                                                                }
                                                                if !valid_parents.is_empty() {
                                                                    ui.menu_button("Move Into", |ui| {
                                                                        for (tid, tname) in &valid_parents {
                                                                            if ui.button(tname).clicked() {
                                                                                action_reparent = Some((entity_id, Some(*tid)));
                                                                                ui.close();
                                                                            }
                                                                        }
                                                                    });
                                                                }
                                                                ui.separator();
                                                                if ui.button(egui::RichText::new("Delete").color(egui::Color32::from_rgb(240, 120, 120))).clicked() {
                                                                    action_delete_entity = Some(entity_id);
                                                                    ui.close();
                                                                }
                                                            });
                                                        }
                                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                            let (eye_rect, eye_resp) = ui.allocate_exact_size(egui::vec2(16.0, 14.0), egui::Sense::click());
                                                            icons::draw_eye_icon(ui.painter(), eye_rect, ent_visible);
                                                            if eye_resp.clicked() {
                                                                action_push_undo = true;
                                                                if let Some(entity) = state.scene.entities.iter_mut().find(|e| e.id == entity_id) {
                                                                    entity.visible = !entity.visible;
                                                                }
                                                            }
                                                        });
                                                    });
                                                });
                                        }

                                        // Empty area below rows for right-click context menu & drop-to-unparent
                                        let rem_h = ui.available_height().max(48.0);
                                        let (empty_rect, empty_resp) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), rem_h),
                                            egui::Sense::click(),
                                        );
                                        if let Some(drag_id) = state.dragging_entity_id {
                                            let ptr_pos = ui.input(|i| i.pointer.hover_pos());
                                            if ptr_pos.is_some_and(|p| empty_rect.contains(p)) {
                                                ui.painter().rect_stroke(
                                                    empty_rect.shrink(1.0),
                                                    2.0,
                                                    egui::Stroke::new(1.2, U_BLUE_BRIGHT),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if ui.input(|i| i.pointer.any_released()) {
                                                    action_reparent = Some((drag_id, None));
                                                    state.dragging_entity_id = None;
                                                }
                                            } else if ui.input(|i| i.pointer.any_released()) {
                                                state.dragging_entity_id = None;
                                            }
                                        }
                                        empty_resp.context_menu(|ui| {
                                            if ui.button("Create Empty").clicked() {
                                                action_add_empty = Some(None);
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui.button("3D Object -> Cube").clicked() {
                                                action_add_mesh_child = Some((None, cairn_core::MeshKind::Cube, "Cube"));
                                                ui.close();
                                            }
                                            if ui.button("3D Object -> Plane").clicked() {
                                                action_add_mesh_child = Some((None, cairn_core::MeshKind::Plane, "Plane"));
                                                ui.close();
                                            }
                                            if ui.button("Light -> Point Light").clicked() {
                                                action_add_light = Some(None);
                                                ui.close();
                                            }
                                            if ui.button("Camera").clicked() {
                                                action_add_camera = Some(None);
                                                ui.close();
                                            }
                                            ui.separator();
                                            if ui.button("Procedural Cairn Stack").clicked() {
                                                action_spawn_cairn = true;
                                                ui.close();
                                            }
                                        });
                                    });
                                });
                        });

                    // 4. Right Panel: Inspector / Lighting
                    let inspector_resp = egui::Panel::right("inspector")
                        .default_size(330.0)
                        .resizable(true)
                        .frame(egui::Frame::new().fill(U_BG_PANEL).stroke(egui::Stroke::new(1.0, U_BORDER)))
                        .show(ui, |ui| {
                            if let Some(tab_idx) = unity_tab_bar(
                                ui,
                                &[
                                    ("Inspector", state.right_tab == RightTab::Inspector),
                                    ("Material", state.right_tab == RightTab::Material),
                                    ("Lighting", state.right_tab == RightTab::Lighting),
                                    ("Settings", state.right_tab == RightTab::Settings),
                                ],
                            ) {
                                state.right_tab = match tab_idx {
                                    0 => RightTab::Inspector,
                                    1 => RightTab::Material,
                                    2 => RightTab::Lighting,
                                    _ => RightTab::Settings,
                                };
                            }

                            egui::ScrollArea::vertical().show(ui, |ui| {
                                egui::Frame::new()
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| match state.right_tab {
                                        RightTab::Inspector => {
                                            if let Some(sel_id) = state.selected_entity_id {
                                                let parent_name = state
                                                    .scene
                                                    .entities
                                                    .iter()
                                                    .find(|e| e.id == sel_id)
                                                    .and_then(|e| e.parent_id)
                                                    .and_then(|pid| {
                                                        state.scene.entities.iter().find(|p| p.id == pid).map(|p| p.name.clone())
                                                    });
                                                if let Some(entity) = state
                                                    .scene
                                                    .entities
                                                    .iter_mut()
                                                    .find(|e| e.id == sel_id)
                                                {
                                                    // GameObject Header (matches reference: Entity: + Static + ID)
                                                    ui.horizontal(|ui| {
                                                        ui.label(egui::RichText::new("Entity:").color(U_MUTED).size(11.5));
                                                        ui.label(egui::RichText::new(format!("ID: #{:04}", entity.id)).color(U_MUTED).size(10.5));
                                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                            ui.checkbox(&mut entity.is_static, egui::RichText::new("Static").size(11.5));
                                                        });
                                                    });
                                                    ui.add_space(2.0);
                                                    ui.horizontal(|ui| {
                                                        let (ico_r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                                                        icons::draw_cube_icon(ui.painter(), ico_r, U_BLUE_BRIGHT);
                                                        ui.checkbox(&mut entity.visible, "");
                                                        ui.add(
                                                            egui::TextEdit::singleline(&mut entity.name)
                                                                .desired_width(f32::INFINITY),
                                                        );
                                                    });
                                                    ui.add_space(4.0);
                                                    ui.horizontal(|ui| {
                                                        ui.label(egui::RichText::new("Tag").color(U_MUTED).size(11.5));
                                                        egui::ComboBox::from_id_salt("entity_tag")
                                                            .selected_text(&entity.tag)
                                                            .width(88.0)
                                                            .show_ui(ui, |ui| {
                                                                for tag in ["Untagged", "Player", "MainCamera", "Environment", "Enemy", "Interactable"] {
                                                                    ui.selectable_value(&mut entity.tag, tag.to_string(), tag);
                                                                }
                                                            });
                                                        ui.add_space(6.0);
                                                        ui.label(egui::RichText::new("Layer").color(U_MUTED).size(11.5));
                                                        egui::ComboBox::from_id_salt("entity_layer")
                                                            .selected_text(&entity.layer)
                                                            .width(88.0)
                                                            .show_ui(ui, |ui| {
                                                                for layer in ["Default", "UI", "Ignore Raycast", "Water", "Terrain"] {
                                                                    ui.selectable_value(&mut entity.layer, layer.to_string(), layer);
                                                                }
                                                            });
                                                    });
                                                    if let Some(pname) = parent_name {
                                                        ui.add_space(2.0);
                                                        ui.horizontal(|ui| {
                                                            ui.label(egui::RichText::new(format!("Parent: {pname}")).color(U_MUTED).size(11.0));
                                                            if ui.small_button("Unparent").clicked() {
                                                                action_reparent = Some((sel_id, None));
                                                            }
                                                        });
                                                    }
                                                    ui.separator();

                                                    // Transform Component
                                                    egui::Frame::new()
                                                        .fill(egui::Color32::from_rgb(38, 43, 53))
                                                        .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                        .corner_radius(6.0)
                                                        .inner_margin(egui::Margin::same(10))
                                                        .show(ui, |ui| {
                                                    egui::CollapsingHeader::new(
                                                        egui::RichText::new("Transform").strong().size(12.5),
                                                    )
                                                    .default_open(true)
                                                    .show(ui, |ui| {
                                                        egui::Grid::new("transform_grid")
                                                            .num_columns(2)
                                                            .spacing([12.0, 6.0])
                                                            .show(ui, |ui| {
                                                                ui.label(egui::RichText::new("Position").color(U_MUTED).size(12.0));
                                                                ui.horizontal(|ui| {
                                                                    ui.colored_label(egui::Color32::from_rgb(235, 95, 95), "X");
                                                                    ui.add(egui::DragValue::new(&mut entity.position.x).speed(0.05));
                                                                    ui.colored_label(egui::Color32::from_rgb(100, 205, 120), "Y");
                                                                    ui.add(egui::DragValue::new(&mut entity.position.y).speed(0.05));
                                                                    ui.colored_label(egui::Color32::from_rgb(90, 162, 240), "Z");
                                                                    ui.add(egui::DragValue::new(&mut entity.position.z).speed(0.05));
                                                                });
                                                                ui.end_row();

                                                                ui.label(egui::RichText::new("Rotation").color(U_MUTED).size(12.0));
                                                                ui.horizontal(|ui| {
                                                                    ui.colored_label(egui::Color32::from_rgb(235, 95, 95), "X");
                                                                    ui.add(egui::DragValue::new(&mut entity.rotation_deg.x).speed(0.5));
                                                                    ui.colored_label(egui::Color32::from_rgb(100, 205, 120), "Y");
                                                                    ui.add(egui::DragValue::new(&mut entity.rotation_deg.y).speed(0.5));
                                                                    ui.colored_label(egui::Color32::from_rgb(90, 162, 240), "Z");
                                                                    ui.add(egui::DragValue::new(&mut entity.rotation_deg.z).speed(0.5));
                                                                });
                                                                ui.end_row();

                                                                ui.label(egui::RichText::new("Scale").color(U_MUTED).size(12.0));
                                                                ui.horizontal(|ui| {
                                                                    ui.colored_label(egui::Color32::from_rgb(235, 95, 95), "X");
                                                                    ui.add(egui::DragValue::new(&mut entity.scale.x).speed(0.05));
                                                                    ui.colored_label(egui::Color32::from_rgb(100, 205, 120), "Y");
                                                                    ui.add(egui::DragValue::new(&mut entity.scale.y).speed(0.05));
                                                                    ui.colored_label(egui::Color32::from_rgb(90, 162, 240), "Z");
                                                                    ui.add(egui::DragValue::new(&mut entity.scale.z).speed(0.05));
                                                                });
                                                                ui.end_row();
                                                            });
                                                        ui.add_space(6.0);
                                                        ui.columns(2, |cols| {
                                                            if cols[0]
                                                                .add_sized(
                                                                    [cols[0].available_width(), 22.0],
                                                                    egui::Button::new("Reset"),
                                                                )
                                                                .clicked()
                                                            {
                                                                action_reset_transform = true;
                                                            }
                                                            if cols[1]
                                                                .add_sized(
                                                                    [cols[1].available_width(), 22.0],
                                                                    egui::Button::new("Snap to Ground"),
                                                                )
                                                                .clicked()
                                                            {
                                                                action_snap_ground = true;
                                                            }
                                                        });
                                                    });
                                                    });

                                                    // Mesh Renderer + PBR Material Properties
                                                    if entity.has_mesh_renderer {
                                                        ui.add_space(8.0);
                                                        let mut remove_mesh = false;
                                                        egui::Frame::new()
                                                            .fill(U_CARD_BG)
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new("Mesh Renderer").strong().size(12.5));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").on_hover_text("Remove Component").clicked() {
                                                                            remove_mesh = true;
                                                                        }
                                                                    });
                                                                });
                                                                ui.add_space(4.0);
                                                                egui::Grid::new("mesh_renderer_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                                                                    ui.label(egui::RichText::new("Mesh").color(U_MUTED).size(12.0));
                                                                    egui::ComboBox::from_id_salt("mesh_kind")
                                                                        .selected_text(format!("{:?}", entity.mesh))
                                                                        .width(120.0)
                                                                        .show_ui(ui, |ui| {
                                                                            ui.selectable_value(&mut entity.mesh, cairn_core::MeshKind::Cube, "Cube");
                                                                            ui.selectable_value(&mut entity.mesh, cairn_core::MeshKind::Plane, "Plane");
                                                                        });
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Materials").color(U_MUTED).size(12.0));
                                                                    ui.label(egui::RichText::new("Default-Lit PBR").size(12.0));
                                                                    ui.end_row();
                                                                });
                                                            });

                                                        ui.add_space(8.0);
                                                        egui::Frame::new()
                                                            .fill(U_CARD_BG)
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.label(egui::RichText::new("PBR Material Properties").strong().size(12.5));
                                                                ui.add_space(4.0);
                                                                egui::Grid::new("pbr_grid").num_columns(2).spacing([12.0, 5.0]).show(ui, |ui| {
                                                                    ui.label(egui::RichText::new("Albedo").color(U_MUTED).size(12.0));
                                                                    ui.color_edit_button_rgb(&mut entity.color);
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Roughness").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::Slider::new(&mut entity.roughness, 0.0..=1.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Metallic").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::Slider::new(&mut entity.metallic, 0.0..=1.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Normal Map").color(U_MUTED).size(12.0));
                                                                    ui.checkbox(&mut entity.normal_map, "");
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("AO").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::Slider::new(&mut entity.ao, 0.0..=1.0));
                                                                    ui.end_row();
                                                                });
                                                            });

                                                        if remove_mesh {
                                                            entity.has_mesh_renderer = false;
                                                            state.dirty = true;
                                                        }
                                                    }

                                                    // Rigidbody Component
                                                    let mut remove_rb = false;
                                                    if let Some(rb) = &mut entity.rigidbody {
                                                        ui.add_space(8.0);
                                                        egui::Frame::new()
                                                            .fill(egui::Color32::from_rgb(38, 43, 53))
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new("Rigidbody").strong().size(12.5));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").on_hover_text("Remove Component").clicked() {
                                                                            remove_rb = true;
                                                                        }
                                                                    });
                                                                });
                                                                ui.add_space(4.0);
                                                                egui::Grid::new("rb_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                                                                    ui.label(egui::RichText::new("Mass").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::DragValue::new(&mut rb.mass).speed(0.1).range(0.01..=10000.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Drag").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::DragValue::new(&mut rb.drag).speed(0.05).range(0.0..=100.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Use Gravity").color(U_MUTED).size(12.0));
                                                                    ui.checkbox(&mut rb.use_gravity, "");
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Is Kinematic").color(U_MUTED).size(12.0));
                                                                    ui.checkbox(&mut rb.is_kinematic, "");
                                                                    ui.end_row();
                                                                });
                                                            });
                                                    }
                                                    if remove_rb {
                                                        entity.rigidbody = None;
                                                        state.dirty = true;
                                                    }

                                                    // Box Collider Component
                                                    let mut remove_col = false;
                                                    if let Some(col) = &mut entity.box_collider {
                                                        ui.add_space(8.0);
                                                        egui::Frame::new()
                                                            .fill(egui::Color32::from_rgb(38, 43, 53))
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new("Box Collider").strong().size(12.5));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").on_hover_text("Remove Component").clicked() {
                                                                            remove_col = true;
                                                                        }
                                                                    });
                                                                });
                                                                ui.add_space(4.0);
                                                                egui::Grid::new("col_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                                                                    ui.label(egui::RichText::new("Is Trigger").color(U_MUTED).size(12.0));
                                                                    ui.checkbox(&mut col.is_trigger, "");
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Center").color(U_MUTED).size(12.0));
                                                                    ui.horizontal(|ui| {
                                                                        ui.add(egui::DragValue::new(&mut col.center.x).speed(0.05));
                                                                        ui.add(egui::DragValue::new(&mut col.center.y).speed(0.05));
                                                                        ui.add(egui::DragValue::new(&mut col.center.z).speed(0.05));
                                                                    });
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Size").color(U_MUTED).size(12.0));
                                                                    ui.horizontal(|ui| {
                                                                        ui.add(egui::DragValue::new(&mut col.size.x).speed(0.05).range(0.01..=1000.0));
                                                                        ui.add(egui::DragValue::new(&mut col.size.y).speed(0.05).range(0.01..=1000.0));
                                                                        ui.add(egui::DragValue::new(&mut col.size.z).speed(0.05).range(0.01..=1000.0));
                                                                    });
                                                                    ui.end_row();
                                                                });
                                                            });
                                                    }
                                                    if remove_col {
                                                        entity.box_collider = None;
                                                        state.dirty = true;
                                                    }

                                                    // Light Component
                                                    let mut remove_light = false;
                                                    if let Some(light) = &mut entity.light {
                                                        ui.add_space(8.0);
                                                        egui::Frame::new()
                                                            .fill(egui::Color32::from_rgb(38, 43, 53))
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new("Light").strong().size(12.5));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").on_hover_text("Remove Component").clicked() {
                                                                            remove_light = true;
                                                                        }
                                                                    });
                                                                });
                                                                ui.add_space(4.0);
                                                                egui::Grid::new("light_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                                                                    ui.label(egui::RichText::new("Type").color(U_MUTED).size(12.0));
                                                                    egui::ComboBox::from_id_salt("light_kind")
                                                                        .selected_text(format!("{:?}", light.kind))
                                                                        .width(100.0)
                                                                        .show_ui(ui, |ui| {
                                                                            ui.selectable_value(&mut light.kind, cairn_core::LightKind::Directional, "Directional");
                                                                            ui.selectable_value(&mut light.kind, cairn_core::LightKind::Point, "Point");
                                                                            ui.selectable_value(&mut light.kind, cairn_core::LightKind::Spot, "Spot");
                                                                        });
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Color").color(U_MUTED).size(12.0));
                                                                    ui.color_edit_button_rgb(&mut light.color);
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Intensity").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::DragValue::new(&mut light.intensity).speed(0.1).range(0.0..=100.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Range").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::DragValue::new(&mut light.range).speed(0.25).range(0.1..=500.0));
                                                                    ui.end_row();
                                                                });
                                                            });
                                                    }
                                                    if remove_light {
                                                        entity.light = None;
                                                        state.dirty = true;
                                                    }

                                                    // Camera Component
                                                    let mut remove_cam = false;
                                                    if let Some(cam) = &mut entity.camera_component {
                                                        ui.add_space(8.0);
                                                        egui::Frame::new()
                                                            .fill(egui::Color32::from_rgb(38, 43, 53))
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new("Camera").strong().size(12.5));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").on_hover_text("Remove Component").clicked() {
                                                                            remove_cam = true;
                                                                        }
                                                                    });
                                                                });
                                                                ui.add_space(4.0);
                                                                egui::Grid::new("cam_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                                                                    ui.label(egui::RichText::new("FOV").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::Slider::new(&mut cam.fov_deg, 15.0..=120.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Near").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::DragValue::new(&mut cam.near).speed(0.01).range(0.01..=10.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Far").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::DragValue::new(&mut cam.far).speed(1.0).range(10.0..=10000.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Main Camera").color(U_MUTED).size(12.0));
                                                                    ui.checkbox(&mut cam.is_main, "");
                                                                    ui.end_row();
                                                                });
                                                                ui.add_space(6.0);
                                                                ui.horizontal(|ui| {
                                                                    if ui
                                                                        .button("Align With View")
                                                                        .on_hover_text("Copy current Scene View camera transform onto this Camera")
                                                                        .clicked()
                                                                    {
                                                                        entity.position = state.camera.position;
                                                                        entity.rotation_deg.y = state.camera.yaw.to_degrees();
                                                                        entity.rotation_deg.x = state.camera.pitch.to_degrees();
                                                                        cam.fov_deg = state.camera.fov_y_radians.to_degrees().clamp(15.0, 120.0);
                                                                        action_push_undo = true;
                                                                    }
                                                                    if ui
                                                                        .button("Preview View")
                                                                        .on_hover_text("Move Scene View camera to preview through this Camera")
                                                                        .clicked()
                                                                    {
                                                                        state.camera.position = entity.position;
                                                                        state.camera.yaw = entity.rotation_deg.y.to_radians();
                                                                        state.camera.pitch = entity.rotation_deg.x.to_radians();
                                                                        state.camera.fov_y_radians = cam.fov_deg.clamp(15.0, 120.0).to_radians();
                                                                        state.camera.is_2d = false;
                                                                    }
                                                                });
                                                            });
                                                    }
                                                    if remove_cam {
                                                        entity.camera_component = None;
                                                        state.dirty = true;
                                                    }

                                                    // Script Component
                                                    let mut remove_script = false;
                                                    if let Some(script) = &mut entity.script {
                                                        ui.add_space(8.0);
                                                        egui::Frame::new()
                                                            .fill(egui::Color32::from_rgb(38, 43, 53))
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.checkbox(&mut script.enabled, "");
                                                                    ui.label(egui::RichText::new("Script").strong().size(12.5));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").on_hover_text("Remove Component").clicked() {
                                                                            remove_script = true;
                                                                        }
                                                                    });
                                                                });
                                                                ui.add_space(4.0);
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new("Class").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::TextEdit::singleline(&mut script.name).desired_width(f32::INFINITY));
                                                                });
                                                            });
                                                    }
                                                    if remove_script {
                                                        entity.script = None;
                                                        state.dirty = true;
                                                    }

                                                    // Audio Source Component
                                                    let mut remove_audio = false;
                                                    if let Some(audio) = &mut entity.audio_source {
                                                        ui.add_space(8.0);
                                                        egui::Frame::new()
                                                            .fill(egui::Color32::from_rgb(38, 43, 53))
                                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                            .corner_radius(6.0)
                                                            .inner_margin(egui::Margin::same(10))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new("Audio Source").strong().size(12.5));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").on_hover_text("Remove Component").clicked() {
                                                                            remove_audio = true;
                                                                        }
                                                                    });
                                                                });
                                                                ui.add_space(4.0);
                                                                egui::Grid::new("audio_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                                                                    ui.label(egui::RichText::new("Clip").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::TextEdit::singleline(&mut audio.clip).hint_text("sound.wav").desired_width(140.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Volume").color(U_MUTED).size(12.0));
                                                                    ui.add(egui::Slider::new(&mut audio.volume, 0.0..=1.0));
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Loop").color(U_MUTED).size(12.0));
                                                                    ui.checkbox(&mut audio.looping, "");
                                                                    ui.end_row();
                                                                    ui.label(egui::RichText::new("Play On Awake").color(U_MUTED).size(12.0));
                                                                    ui.checkbox(&mut audio.play_on_awake, "");
                                                                    ui.end_row();
                                                                });
                                                            });
                                                    }
                                                    if remove_audio {
                                                        entity.audio_source = None;
                                                        state.dirty = true;
                                                    }

                                                    // Add Component Menu (deletion is per-component via × on each card, or Del / Hierarchy PPM for the GameObject)
                                                    ui.add_space(12.0);
                                                    ui.vertical_centered_justified(|ui| {
                                                        ui.menu_button(
                                                            egui::RichText::new("+ Add Component").size(12.0),
                                                            |ui| {
                                                                if !entity.has_mesh_renderer && ui.button("Rendering -> Mesh Renderer").clicked() {
                                                                    entity.has_mesh_renderer = true;
                                                                    state.dirty = true;
                                                                    ui.close();
                                                                }
                                                                if entity.rigidbody.is_none() && ui.button("Physics -> Rigidbody").clicked() {
                                                                    entity.rigidbody = Some(cairn_core::RigidbodyComponent::default());
                                                                    state.dirty = true;
                                                                    ui.close();
                                                                }
                                                                if entity.box_collider.is_none() && ui.button("Physics -> Box Collider").clicked() {
                                                                    entity.box_collider = Some(cairn_core::BoxColliderComponent::default());
                                                                    state.dirty = true;
                                                                    ui.close();
                                                                }
                                                                if entity.light.is_none() && ui.button("Rendering -> Light").clicked() {
                                                                    entity.light = Some(cairn_core::LightComponent::default());
                                                                    state.dirty = true;
                                                                    ui.close();
                                                                }
                                                                if entity.camera_component.is_none() && ui.button("Rendering -> Camera").clicked() {
                                                                    entity.camera_component = Some(cairn_core::CameraComponent::default());
                                                                    state.dirty = true;
                                                                    ui.close();
                                                                }
                                                                if entity.script.is_none() && ui.button("Scripts -> Script").clicked() {
                                                                    entity.script = Some(cairn_core::ScriptComponent::default());
                                                                    state.dirty = true;
                                                                    ui.close();
                                                                }
                                                                if entity.audio_source.is_none() && ui.button("Audio -> Audio Source").clicked() {
                                                                    entity.audio_source = Some(cairn_core::AudioSourceComponent::default());
                                                                    state.dirty = true;
                                                                    ui.close();
                                                                }
                                                            },
                                                        );
                                                    });
                                                }
                                            } else {
                                                ui.label("Select a GameObject in the Hierarchy.");
                                            }
                                        }
                                        RightTab::Material => {
                                            if let Some(sel_id) = state.selected_entity_id
                                                && let Some(ent) = state
                                                    .scene
                                                    .entities
                                                    .iter_mut()
                                                    .find(|e| e.id == sel_id)
                                            {
                                                if panels::material_editor::show_material_editor(ui, ent) {
                                                    action_push_undo = true;
                                                }
                                            } else {
                                                ui.label(
                                                    egui::RichText::new("Select an entity to edit its PBR material.")
                                                        .color(U_MUTED)
                                                        .size(11.5),
                                                );
                                            }
                                        }
                                        RightTab::Settings => {
                                            if panels::settings_panel::show_settings_panel(
                                                ui,
                                                &mut state.editor_settings,
                                            ) {
                                                state.dirty = true;
                                            }
                                        }
                                        RightTab::Lighting => {
                                            panels::lighting_panel::show_lighting_panel(
                                                ui,
                                                &mut state.lighting_panel,
                                                &mut state.scene,
                                            );
                                            ui.separator();
                                            egui::CollapsingHeader::new(
                                                egui::RichText::new("Scene Camera").strong().size(12.5),
                                            )
                                            .default_open(true)
                                            .show(ui, |ui| {
                                                let mut fov_deg = state.camera.fov_y_radians.to_degrees();
                                                ui.horizontal(|ui| {
                                                    ui.label("FOV (deg)");
                                                    if ui.add(egui::Slider::new(&mut fov_deg, 25.0..=110.0)).changed() {
                                                        state.camera.fov_y_radians = fov_deg.to_radians();
                                                    }
                                                });
                                            });
                                        }
                                    });
                            });
                        });
                    inspector_panel_rect = Some(inspector_resp.response.rect);

                    // 5. Split Bottom Dock: Asset Browser / MCP / Profiler / Timeline (Left) | Console (Right)
                    egui::Panel::bottom("bottom_dock")
                        .default_size(190.0)
                        .resizable(true)
                        .frame(egui::Frame::new().fill(U_BG_PANEL).stroke(egui::Stroke::new(1.0, U_BORDER)))
                        .show(ui, |ui| {
                            ui.columns(2, |cols| {
                                // Left half: Asset Browser / MCP Server / Profiler / Timeline
                                let left_ui = &mut cols[0];
                                if let Some(tab_idx) = unity_tab_bar(
                                    left_ui,
                                    &[
                                        ("Assets", state.bottom_tab == BottomTab::Project),
                                        ("MCP", state.bottom_tab == BottomTab::Mcp),
                                        ("Profiler", state.bottom_tab == BottomTab::Profiler),
                                        ("Timeline", state.bottom_tab == BottomTab::Timeline),
                                        ("Terrain", state.bottom_tab == BottomTab::Landscape),
                                        ("Tilemap", state.bottom_tab == BottomTab::Tilemap),
                                        ("Collab", state.bottom_tab == BottomTab::Collab),
                                    ],
                                ) {
                                    state.bottom_tab = match tab_idx {
                                        0 => BottomTab::Project,
                                        1 => BottomTab::Mcp,
                                        2 => BottomTab::Profiler,
                                        3 => BottomTab::Timeline,
                                        4 => BottomTab::Landscape,
                                        5 => BottomTab::Tilemap,
                                        _ => BottomTab::Collab,
                                    };
                                }
                                match state.bottom_tab {
                                    BottomTab::Project => {
                                        egui::Frame::new()
                                            .inner_margin(egui::Margin::symmetric(8, 6))
                                            .show(left_ui, |ui| {
                                                let asset_label = state
                                                    .project
                                                    .as_ref()
                                                    .and_then(|p| p.root_dir.file_name())
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("Sandbox");
                                                ui.horizontal(|ui| {
                                                    ui.label(egui::RichText::new(format!("{asset_label}/")).color(U_MUTED).size(10.5));
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        ui.add(
                                                            egui::TextEdit::singleline(&mut state.asset_filter)
                                                                .hint_text("Search assets...")
                                                                .desired_width(130.0),
                                                        );
                                                    });
                                                });
                                                ui.add_space(5.0);
                                                let filter_l = state.asset_filter.to_lowercase();
                                                let entries: Vec<(u8, String)> = if let Some(proj) = &state.project {
                                                    list_asset_entries(&proj.root_dir)
                                                } else {
                                                    vec![
                                                        (0u8, "scenes/".to_string()),
                                                        (0u8, "textures/".to_string()),
                                                        (0u8, "shaders/".to_string()),
                                                        (1u8, "MainScene.cairn".to_string()),
                                                        (2u8, "DefaultLit.mat".to_string()),
                                                        (3u8, "shader.wgsl".to_string()),
                                                        (4u8, "PlayerController.rs".to_string()),
                                                    ]
                                                };
                                                egui::ScrollArea::vertical()
                                                    .id_salt("asset_browser_scroll")
                                                    .show(ui, |ui| {
                                                        ui.horizontal_wrapped(|ui| {
                                                            ui.spacing_mut().item_spacing = egui::vec2(7.0, 7.0);
                                                            for (kind, name) in entries {
                                                                if !filter_l.is_empty() && !name.to_lowercase().contains(&filter_l) {
                                                                    continue;
                                                                }
                                                                let is_selected = state
                                                                    .selected_asset
                                                                    .as_ref()
                                                                    .is_some_and(|a| a.path.ends_with(&name));
                                                                let card_resp = egui::Frame::new()
                                                                    .fill(if is_selected { U_SEL_ROW } else { U_BG_INPUT })
                                                                    .stroke(egui::Stroke::new(
                                                                        1.0,
                                                                        if is_selected { U_BLUE_BRIGHT } else { U_BORDER },
                                                                    ))
                                                                    .corner_radius(6.0)
                                                                    .inner_margin(egui::Margin::symmetric(4, 6))
                                                                    .show(ui, |ui| {
                                                                        ui.set_width(72.0);
                                                                        ui.vertical_centered(|ui| {
                                                                            let (thumb_r, _) = ui.allocate_exact_size(egui::vec2(24.0, 20.0), egui::Sense::hover());
                                                                            match kind {
                                                                                0 => icons::draw_folder_icon(ui.painter(), thumb_r, egui::Color32::from_rgb(180, 190, 205)),
                                                                                1 => icons::draw_cube_icon(ui.painter(), thumb_r, U_BLUE_BRIGHT),
                                                                                2 => icons::draw_material_sphere(ui.painter(), thumb_r, egui::Color32::from_rgb(220, 150, 82)),
                                                                                4 => icons::draw_shader_icon(ui.painter(), thumb_r, egui::Color32::from_rgb(76, 209, 178)),
                                                                                _ => icons::draw_shader_icon(ui.painter(), thumb_r, egui::Color32::from_rgb(166, 128, 224)),
                                                                            }
                                                                            ui.add_space(3.0);
                                                                            ui.add(
                                                                                egui::Label::new(
                                                                                    egui::RichText::new(&name).size(9.5).color(U_TEXT),
                                                                                )
                                                                                .truncate(),
                                                                            );
                                                                        });
                                                                    })
                                                                    .response
                                                                    .interact(egui::Sense::click_and_drag());
                                                                if card_resp.drag_started() && kind != 0 {
                                                                    state.dragging_asset = Some((kind, name.clone()));
                                                                }
                                                                if card_resp.clicked() {
                                                                    let kind_label = match kind {
                                                                        0 => "Folder",
                                                                        1 => "Scene",
                                                                        2 => "Material",
                                                                        4 => "Script",
                                                                        _ => "Shader",
                                                                    };
                                                                    let full_path = if let Some(proj) = &state.project {
                                                                        proj.root_dir.join(name.trim_end_matches('/'))
                                                                    } else {
                                                                        PathBuf::from(name.trim_end_matches('/'))
                                                                    };
                                                                    let byte_size = std::fs::metadata(&full_path)
                                                                        .map(|m| m.len())
                                                                        .unwrap_or(0);
                                                                    state.selected_asset = Some(
                                                                        panels::asset_inspector::InspectedAsset::new(
                                                                            format!("{asset_label}/{name}"),
                                                                            kind_label,
                                                                            byte_size,
                                                                        ),
                                                                    );
                                                                }
                                                            }
                                                        });
                                                        if state.selected_asset.is_some() {
                                                            ui.add_space(6.0);
                                                            panels::asset_inspector::show_asset_inspector(
                                                                ui,
                                                                state.selected_asset.as_ref(),
                                                            );
                                                        }
                                                    });
                                            });
                                    }
                                    BottomTab::Mcp => {
                                        egui::Frame::new()
                                            .inner_margin(egui::Margin::same(10))
                                            .show(left_ui, |ui| {
                                                ui.label(egui::RichText::new("Headless MCP Server (cairn-mcp)").strong().size(12.0));
                                                ui.add_space(4.0);
                                                ui.label(egui::RichText::new("Transport: stdio / JSON-RPC 2.0").color(U_MUTED).size(11.5));
                                                ui.label(egui::RichText::new("Command: cargo run --quiet -p cairn-mcp").color(U_MUTED).size(11.5));
                                                ui.add_space(6.0);
                                                ui.label(egui::RichText::new("Tools: scene_tree, entity_spawn, batch_spawn, render_frame, check_shaders, export_glb").color(U_TEXT).size(11.0));
                                            });
                                    }
                                    BottomTab::Profiler => {
                                        egui::ScrollArea::vertical()
                                            .id_salt("bottom_profiler_scroll")
                                            .show(left_ui, |ui| {
                                                egui::Frame::new()
                                                    .inner_margin(egui::Margin::same(8))
                                                    .show(ui, |ui| {
                                                        panels::profiler_panel::show_profiler_panel(
                                                            ui,
                                                            &mut state.profiler_panel,
                                                            &state.profiler,
                                                        );
                                                    });
                                            });
                                    }
                                    BottomTab::Landscape => {
                                        egui::ScrollArea::vertical()
                                            .id_salt("bottom_landscape_scroll")
                                            .show(left_ui, |ui| {
                                                egui::Frame::new()
                                                    .inner_margin(egui::Margin::same(8))
                                                    .show(ui, |ui| {
                                                        panels::landscape_editor::show_landscape_editor(
                                                            ui,
                                                            &mut state.landscape_editor,
                                                            &mut state.landscape,
                                                        );
                                                    });
                                            });
                                    }
                                    BottomTab::Tilemap => {
                                        egui::ScrollArea::vertical()
                                            .id_salt("bottom_tilemap_scroll")
                                            .show(left_ui, |ui| {
                                                egui::Frame::new()
                                                    .inner_margin(egui::Margin::same(8))
                                                    .show(ui, |ui| {
                                                        panels::tilemap_palette::show_tilemap_palette(
                                                            ui,
                                                            &mut state.tilemap_palette,
                                                        );
                                                    });
                                            });
                                    }
                                    BottomTab::Collab => {
                                        egui::ScrollArea::vertical()
                                            .id_salt("bottom_collab_scroll")
                                            .show(left_ui, |ui| {
                                                egui::Frame::new()
                                                    .inner_margin(egui::Margin::same(8))
                                                    .show(ui, |ui| {
                                                        panels::collab_panel::show_collab_panel(
                                                            ui,
                                                            &mut state.collab_ui,
                                                        );
                                                    });
                                            });
                                    }
                                    BottomTab::Timeline => {
                                        egui::Frame::new()
                                            .inner_margin(egui::Margin::symmetric(10, 8))
                                            .show(left_ui, |ui| {
                                                let track_count = state.timeline.position_tracks.len();
                                                let key_count: usize = state
                                                    .timeline
                                                    .position_tracks
                                                    .iter()
                                                    .map(|t| t.keyframes.len())
                                                    .sum();
                                                ui.horizontal(|ui| {
                                                    ui.label(egui::RichText::new("Timeline").strong().size(12.0));
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "Tracks: {track_count}  •  Keys: {key_count}"
                                                            ))
                                                            .color(U_MUTED)
                                                            .size(11.0),
                                                        );
                                                    });
                                                });
                                                ui.add_space(4.0);
                                                let mut log_kf: Option<String> = None;
                                                ui.horizontal(|ui| {
                                                    let play_label = if state.timeline.playing {
                                                        "Pause"
                                                    } else {
                                                        "Play"
                                                    };
                                                    let play_btn = egui::Button::new(
                                                        egui::RichText::new(play_label)
                                                            .color(U_TEXT)
                                                            .size(11.0),
                                                    )
                                                    .fill(if state.timeline.playing {
                                                        U_BLUE
                                                    } else {
                                                        U_BG_WIDGET
                                                    })
                                                    .stroke(egui::Stroke::new(
                                                        1.0,
                                                        if state.timeline.playing {
                                                            U_BLUE_BRIGHT
                                                        } else {
                                                            U_BORDER
                                                        },
                                                    ));
                                                    if ui.add(play_btn).clicked() {
                                                        state.timeline.playing = !state.timeline.playing;
                                                    }
                                                    ui.checkbox(
                                                        &mut state.timeline.looping,
                                                        egui::RichText::new("Loop").size(11.0),
                                                    );
                                                    ui.separator();
                                                    let selected_ent = state.selected_entity_id.and_then(|id| {
                                                        state.scene.entities.iter().find(|e| e.id == id)
                                                    });
                                                    let can_key = selected_ent.is_some();
                                                    let kf_btn = egui::Button::new(
                                                        egui::RichText::new("+ Add Keyframe")
                                                            .color(if can_key { U_TEXT } else { U_MUTED })
                                                            .size(11.0),
                                                    );
                                                    if ui.add_enabled(can_key, kf_btn).clicked()
                                                        && let Some(ent) = selected_ent
                                                    {
                                                        let t = state.timeline.current_time;
                                                        let eid = ent.id;
                                                        let ename = ent.name.clone();
                                                        let pos = ent.position;
                                                        add_position_keyframe(&mut state.timeline, eid, t, pos);
                                                        log_kf = Some(format!(
                                                            "Added keyframe for '{ename}' at t={t:.2}s ({:.2}, {:.2}, {:.2}).",
                                                            pos.x, pos.y, pos.z
                                                        ));
                                                    }
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        ui.add(
                                                            egui::DragValue::new(&mut state.timeline.duration)
                                                                .range(0.1..=600.0)
                                                                .speed(0.1)
                                                                .suffix("s"),
                                                        );
                                                        ui.label(
                                                            egui::RichText::new("Dur")
                                                                .color(U_MUTED)
                                                                .size(10.5),
                                                        );
                                                    });
                                                });
                                                if let Some(msg) = log_kf {
                                                    action_timeline_log = Some(msg);
                                                }
                                                let max_t = state.timeline.duration.max(0.1);
                                                state.timeline.current_time =
                                                    state.timeline.current_time.clamp(0.0, max_t);
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().slider_width =
                                                        (ui.available_width() - 88.0).max(80.0);
                                                    let scrub = ui.add(
                                                        egui::Slider::new(
                                                            &mut state.timeline.current_time,
                                                            0.0..=max_t,
                                                        )
                                                        .suffix("s")
                                                        .max_decimals(2),
                                                    );
                                                    if scrub.changed() {
                                                        state.timeline.apply_to_scene(&mut state.scene);
                                                    }
                                                });
                                                ui.add_space(6.0);
                                                egui::Frame::new()
                                                    .fill(U_BG_INPUT)
                                                    .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                    .corner_radius(3.0)
                                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                                    .show(ui, |ui| {
                                                        let bar_w = ui.available_width().max(60.0);
                                                        let bar_h = 44.0;
                                                        let (rect, _) = ui.allocate_exact_size(
                                                            egui::vec2(bar_w, bar_h),
                                                            egui::Sense::hover(),
                                                        );
                                                        let p = ui.painter();
                                                        let playhead_x = rect.left()
                                                            + (state.timeline.current_time / max_t)
                                                                .clamp(0.0, 1.0)
                                                                * rect.width();
                                                        // Subtle vertical grid ticks
                                                        for step in 0..=4 {
                                                            let x = rect.left()
                                                                + (step as f32 / 4.0) * rect.width();
                                                            p.line_segment(
                                                                [
                                                                    egui::pos2(x, rect.top()),
                                                                    egui::pos2(x, rect.bottom()),
                                                                ],
                                                                egui::Stroke::new(1.0, U_BORDER),
                                                            );
                                                        }
                                                        if state.timeline.position_tracks.is_empty() {
                                                            p.text(
                                                                rect.center(),
                                                                egui::Align2::CENTER_CENTER,
                                                                "Select an entity and click + Add Keyframe",
                                                                egui::FontId::proportional(11.0),
                                                                U_MUTED,
                                                            );
                                                        } else {
                                                            let row_h = (rect.height()
                                                                / state.timeline.position_tracks.len() as f32)
                                                                .clamp(8.0, 16.0);
                                                            for (idx, track) in state
                                                                .timeline
                                                                .position_tracks
                                                                .iter()
                                                                .enumerate()
                                                            {
                                                                let y = rect.top()
                                                                    + row_h * (idx as f32 + 0.5);
                                                                if y > rect.bottom() {
                                                                    break;
                                                                }
                                                                p.line_segment(
                                                                    [
                                                                        egui::pos2(rect.left(), y),
                                                                        egui::pos2(rect.right(), y),
                                                                    ],
                                                                    egui::Stroke::new(1.0, U_SUB_BORDER),
                                                                );
                                                                for kf in &track.keyframes {
                                                                    let kx = rect.left()
                                                                        + (kf.time / max_t)
                                                                            .clamp(0.0, 1.0)
                                                                            * rect.width();
                                                                    let r = 3.5;
                                                                    p.add(egui::Shape::convex_polygon(
                                                                        vec![
                                                                            egui::pos2(kx, y - r),
                                                                            egui::pos2(kx + r, y),
                                                                            egui::pos2(kx, y + r),
                                                                            egui::pos2(kx - r, y),
                                                                        ],
                                                                        U_GREEN_OK,
                                                                        egui::Stroke::new(1.0, U_BG_DEEP),
                                                                    ));
                                                                }
                                                            }
                                                        }
                                                        p.line_segment(
                                                            [
                                                                egui::pos2(playhead_x, rect.top()),
                                                                egui::pos2(playhead_x, rect.bottom()),
                                                            ],
                                                            egui::Stroke::new(1.5, U_BLUE_BRIGHT),
                                                        );
                                                    });
                                            });
                                    }
                                }

                                // Right half: Console (always visible beside Asset Browser)
                                let right_ui = &mut cols[1];
                                unity_tab_bar(right_ui, &[("Console", true)]);
                                egui::Frame::new()
                                    .fill(U_BG_INPUT)
                                    .inner_margin(egui::Margin::symmetric(10, 6))
                                    .show(right_ui, |ui| {
                                        ui.set_height(ui.available_height());
                                        egui::ScrollArea::vertical()
                                            .id_salt("console_scroll")
                                            .stick_to_bottom(true)
                                            .max_height((ui.available_height() - 28.0).max(40.0))
                                            .show(ui, |ui| {
                                                for entry in &state.console {
                                                    let (tag, color) = match entry.level {
                                                        LogLevel::Info => ("INFO", egui::Color32::from_rgb(107, 184, 255)),
                                                        LogLevel::Ok => ("OK", U_GREEN_OK),
                                                        LogLevel::Warn => ("WARN", egui::Color32::from_rgb(240, 201, 84)),
                                                    };
                                                    ui.horizontal(|ui| {
                                                        ui.colored_label(
                                                            color,
                                                            egui::RichText::new(format!("[{tag}]")).strong().size(11.0),
                                                        );
                                                        ui.label(egui::RichText::new(&entry.message).size(11.0).color(U_TEXT));
                                                    });
                                                }
                                            });
                                        ui.horizontal(|ui| {
                                            if ui.small_button("Clear").clicked() {
                                                action_clear_console = true;
                                            }
                                            ui.label(egui::RichText::new(format!("{} msgs", state.console.len())).color(U_MUTED).size(10.5));
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.add_space(6.0);
                                                egui::Frame::new()
                                                    .fill(egui::Color32::from_rgb(22, 46, 42))
                                                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(44, 120, 96)))
                                                    .corner_radius(4.0)
                                                    .inner_margin(egui::Margin::symmetric(8, 2))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new("● MCP: Ready")
                                                                .color(U_GREEN_OK)
                                                                .size(10.5),
                                                        );
                                                    });
                                            });
                                        });
                                    });
                            });
                        });

                    // 6. Center Panel: # Scene | Game
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().fill(U_BG_DEEP).stroke(egui::Stroke::new(1.0, U_BORDER)))
                        .show(ui, |ui| {
                            if let Some(tab_idx) = unity_tab_bar(
                                ui,
                                &[
                                    ("# Scene", state.center_tab == CenterTab::Scene),
                                    ("Game", state.center_tab == CenterTab::Game),
                                    ("Graph", state.center_tab == CenterTab::Graph),
                                    ("Code", state.center_tab == CenterTab::Code),
                                    ("UI", state.center_tab == CenterTab::Ui),
                                ],
                            ) {
                                state.center_tab = match tab_idx {
                                    0 => CenterTab::Scene,
                                    1 => CenterTab::Game,
                                    2 => CenterTab::Graph,
                                    3 => CenterTab::Code,
                                    _ => CenterTab::Ui,
                                };
                            }

                            if matches!(
                                state.center_tab,
                                CenterTab::Graph | CenterTab::Code | CenterTab::Ui
                            ) {
                                state.viewport_hovered = false;
                                egui::Frame::new()
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| match state.center_tab {
                                        CenterTab::Graph => {
                                            panels::graph_editor::show_graph_editor(
                                                ui,
                                                &mut state.graph_editor,
                                            );
                                        }
                                        CenterTab::Code => {
                                            panels::code_editor::show_code_editor(
                                                ui,
                                                &mut state.code_editor,
                                            );
                                        }
                                        CenterTab::Ui => {
                                            panels::ui_editor::show_ui_editor_panel(
                                                ui,
                                                &mut state.game_ui,
                                                &mut state.ui_editor,
                                            );
                                        }
                                        _ => {}
                                    });
                                return;
                            }

                            // Scene View sub-toolbar (Shaded | 2D | Lighting | Gizmos)
                            egui::Frame::new()
                                .fill(U_BG_BAR)
                                .stroke(egui::Stroke::new(1.0, U_BORDER))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let shade_btn = egui::Button::new(
                                            egui::RichText::new(state.shading_mode.label())
                                                .size(11.0)
                                                .color(
                                                    if state.shading_mode
                                                        != cairn_render::ShadingMode::Shaded
                                                    {
                                                        U_TEXT
                                                    } else {
                                                        U_MUTED
                                                    },
                                                ),
                                        )
                                        .fill(
                                            if state.shading_mode
                                                != cairn_render::ShadingMode::Shaded
                                            {
                                                U_BLUE
                                            } else {
                                                U_BG_WIDGET
                                            },
                                        );
                                        if ui
                                            .add(shade_btn)
                                            .on_hover_text(
                                                "Cycle Viewport Shading (Shaded / Wireframe / Shaded+Wire)",
                                            )
                                            .clicked()
                                        {
                                            state.shading_mode = state.shading_mode.next();
                                        }
                                        ui.separator();
                                        let btn_2d = egui::Button::new(
                                            egui::RichText::new("2D").size(11.0).color(
                                                if state.camera.is_2d { U_TEXT } else { U_MUTED },
                                            ),
                                        )
                                        .fill(if state.camera.is_2d {
                                            U_BLUE
                                        } else {
                                            U_BG_WIDGET
                                        });
                                        if ui
                                            .add(btn_2d)
                                            .on_hover_text("Toggle 2D Orthographic / 3D Perspective Camera")
                                            .clicked()
                                        {
                                            action_toggle_2d = true;
                                        }
                                        let lighting_active = state.right_tab == RightTab::Lighting;
                                        let lighting_btn = egui::Button::new(
                                            egui::RichText::new("Lighting").size(11.0).color(
                                                if lighting_active { U_TEXT } else { U_MUTED },
                                            ),
                                        )
                                        .fill(if lighting_active {
                                            U_BLUE
                                        } else {
                                            U_BG_WIDGET
                                        });
                                        if ui
                                            .add(lighting_btn)
                                            .on_hover_text("Toggle Environment & Sun Lighting Panel")
                                            .clicked()
                                        {
                                            state.right_tab = if lighting_active {
                                                RightTab::Inspector
                                            } else {
                                                RightTab::Lighting
                                            };
                                        }
                                        let gizmo_btn = egui::Button::new(
                                            egui::RichText::new("Gizmos").size(11.0).color(if state.show_gizmos {
                                                U_TEXT
                                            } else {
                                                U_MUTED
                                            }),
                                        )
                                        .fill(if state.show_gizmos { U_BLUE } else { U_BG_WIDGET });
                                        if ui.add(gizmo_btn).clicked() {
                                            state.show_gizmos = !state.show_gizmos;
                                        }
                                        let snap_btn = egui::Button::new(
                                            egui::RichText::new("Snap").size(11.0).color(if state.grid_snap {
                                                U_TEXT
                                            } else {
                                                U_MUTED
                                            }),
                                        )
                                        .fill(if state.grid_snap { U_BLUE } else { U_BG_WIDGET });
                                        if ui
                                            .add(snap_btn)
                                            .on_hover_text("Grid Snap (0.5m / 15° / 0.25x) — or hold Ctrl while dragging")
                                            .clicked()
                                        {
                                            state.grid_snap = !state.grid_snap;
                                        }
                                        ui.separator();
                                        ui.label(egui::RichText::new("Cam Speed").color(U_MUTED).size(11.0));
                                        ui.add(
                                            egui::DragValue::new(&mut state.camera.speed)
                                                .range(1.0..=30.0)
                                                .speed(0.2),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new("Right-Drag + WASD/Q/E  •  F: Focus  •  Ctrl+D: Duplicate")
                                                        .color(U_MUTED)
                                                        .size(11.0),
                                                );
                                            },
                                        );
                                    });
                                });

                            let avail = ui.available_size();
                            let ppp = ui.ctx().pixels_per_point();
                            let target_w = (avail.x * ppp).round().max(64.0) as u32;
                            let target_h = (avail.y * ppp).round().max(64.0) as u32;
                            state.viewport_size_px = [target_w, target_h];

                            let img = egui::Image::new((state.viewport_tex_id, avail))
                                .sense(egui::Sense::click_and_drag());
                            let resp = ui.add(img);
                            viewport_panel_rect = Some(resp.rect);
                            state.viewport_hovered = resp.hovered();
                            if state.viewport_hovered && state.center_tab == CenterTab::Scene {
                                viewport_scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
                            }

                            if state.center_tab == CenterTab::Scene && state.show_gizmos {
                                // Draw viewport icons for all visible Light and Camera entities
                                for ent in &state.scene.entities {
                                    if !state.scene.is_effectively_visible(ent.id) {
                                        continue;
                                    }
                                    let is_sel = state.selected_entity_id == Some(ent.id);
                                    if let Some(light) = &ent.light {
                                        let wp = state.scene.world_position(ent.id);
                                        icons::draw_light_gizmo(
                                            ui.painter(),
                                            resp.rect,
                                            &state.camera,
                                            wp,
                                            light.color,
                                            is_sel,
                                        );
                                        if is_sel {
                                            if light.kind == cairn_core::LightKind::Directional {
                                                icons::draw_directional_light_rays(
                                                    ui.painter(),
                                                    resp.rect,
                                                    &state.camera,
                                                    wp,
                                                    state.scene.sun_direction,
                                                    light.color,
                                                );
                                            } else {
                                                icons::draw_light_range_wireframe(
                                                    ui.painter(),
                                                    resp.rect,
                                                    &state.camera,
                                                    wp,
                                                    light.range,
                                                    light.color,
                                                );
                                            }
                                        }
                                    }
                                    if ent.camera_component.is_some() {
                                        let wp = state.scene.world_position(ent.id);
                                        icons::draw_camera_gizmo(
                                            ui.painter(),
                                            resp.rect,
                                            &state.camera,
                                            wp,
                                            is_sel,
                                        );
                                        if is_sel && let Some(cam_c) = &ent.camera_component {
                                            icons::draw_camera_frustum(
                                                ui.painter(),
                                                resp.rect,
                                                &state.camera,
                                                wp,
                                                ent.rotation_deg,
                                                cam_c.fov_deg,
                                            );
                                        }
                                    }
                                }
                            }

                            let mut gizmo_segments = None;
                            let mut rotate_rings = None;
                            if state.center_tab == CenterTab::Scene && state.show_gizmos
                                && let Some(sel_id) = state.selected_entity_id
                                    && let Some(sel_ent) =
                                        state.scene.entities.iter().find(|e| e.id == sel_id)
                                        && state.scene.is_effectively_visible(sel_id) {
                                            let world_mat = state.scene.world_matrix(sel_id);
                                            let world_pos = state.scene.world_position(sel_id);
                                            if sel_ent.has_mesh_renderer {
                                                icons::draw_selection_wireframe(
                                                    ui.painter(),
                                                    resp.rect,
                                                    &state.camera,
                                                    world_mat,
                                                );
                                            }
                                            if let Some(col) = &sel_ent.box_collider {
                                                let col_local = glam::Mat4::from_scale_rotation_translation(
                                                    col.size,
                                                    glam::Quat::IDENTITY,
                                                    col.center,
                                                );
                                                let col_color = if col.is_trigger {
                                                    egui::Color32::from_rgb(245, 220, 80)
                                                } else {
                                                    egui::Color32::from_rgb(95, 225, 120)
                                                };
                                                icons::draw_box_wireframe(
                                                    ui.painter(),
                                                    resp.rect,
                                                    &state.camera,
                                                    world_mat * col_local,
                                                    col_color,
                                                    1.2,
                                                );
                                            }
                                            let hot = state
                                                .active_gizmo_axis
                                                .or(state.hovered_gizmo_axis);
                                            match state.active_tool {
                                                TransformTool::Move => {
                                                    gizmo_segments = icons::draw_move_gizmo(
                                                        ui.painter(),
                                                        resp.rect,
                                                        &state.camera,
                                                        world_pos,
                                                        hot,
                                                    );
                                                }
                                                TransformTool::Scale => {
                                                    gizmo_segments = icons::draw_scale_gizmo(
                                                        ui.painter(),
                                                        resp.rect,
                                                        &state.camera,
                                                        world_pos,
                                                        hot,
                                                    );
                                                }
                                                TransformTool::Rotate => {
                                                    rotate_rings = icons::draw_rotate_gizmo(
                                                        ui.painter(),
                                                        resp.rect,
                                                        &state.camera,
                                                        world_pos,
                                                        hot,
                                                    );
                                                }
                                                TransformTool::View => {}
                                            }
                                        }

                            if let Some(pos) = resp.hover_pos() {
                                if let Some(segs) = gizmo_segments {
                                    state.hovered_gizmo_axis =
                                        icons::hit_test_gizmo_axis(pos, &segs);
                                } else if let Some(rings) = &rotate_rings {
                                    state.hovered_gizmo_axis =
                                        icons::hit_test_rotate_ring(pos, rings);
                                } else {
                                    state.hovered_gizmo_axis = None;
                                }
                            } else {
                                state.hovered_gizmo_axis = None;
                            }

                            if resp.drag_started_by(egui::PointerButton::Primary) {
                                state.active_gizmo_axis = state.hovered_gizmo_axis;
                                state.gizmo_drag_accum = 0.0;
                                if state.active_gizmo_axis.is_some() {
                                    action_push_undo = true;
                                }
                            }
                            if resp.drag_stopped_by(egui::PointerButton::Primary) {
                                state.active_gizmo_axis = None;
                                state.gizmo_drag_accum = 0.0;
                            }

                            if let Some(axis) = state.active_gizmo_axis
                                && resp.dragged_by(egui::PointerButton::Primary) {
                                    ctrl_snap_held = ui.input(|i| i.modifiers.ctrl);
                                    if let Some(segs) = gizmo_segments {
                                        let (a, b) = segs[axis];
                                        let dir_2d = (b - a).normalized();
                                        let delta_px = resp.drag_delta().dot(dir_2d);
                                        if delta_px.abs() > 0.0 {
                                            let dist = state
                                                .selected_entity_id
                                                .map(|id| state.camera.position.distance(state.scene.world_position(id)))
                                                .unwrap_or(5.0);
                                            gizmo_delta = Some((axis, delta_px * dist * 0.0025));
                                        }
                                    } else if rotate_rings.is_some() {
                                        let d = resp.drag_delta();
                                        let delta_deg = (d.x - d.y) * 0.6;
                                        if delta_deg.abs() > 0.0 {
                                            gizmo_delta = Some((axis, delta_deg));
                                        }
                                    }
                                }

                            if state.active_gizmo_axis.is_none()
                                && resp.dragged_by(egui::PointerButton::Primary)
                                && ui.input(|i| i.modifiers.alt)
                                && !state.camera.is_2d
                            {
                                viewport_orbit_delta = resp.drag_delta();
                            }
                            if resp.dragged_by(egui::PointerButton::Middle) {
                                viewport_pan_delta = resp.drag_delta();
                            }

                            if resp.clicked() && state.hovered_gizmo_axis.is_none()
                                && let Some(pos) = resp.interact_pointer_pos() {
                                    let icon_hit = if state.show_gizmos {
                                        state
                                            .scene
                                            .entities
                                            .iter()
                                            .filter(|e| {
                                                state.scene.is_effectively_visible(e.id)
                                                    && (e.light.is_some()
                                                        || e.camera_component.is_some())
                                            })
                                            .filter_map(|e| {
                                                let wp = state.scene.world_position(e.id);
                                                icons::hit_test_gizmo_icon(
                                                    resp.rect,
                                                    &state.camera,
                                                    wp,
                                                    pos,
                                                    18.0,
                                                )
                                                .map(|d| (e.id, d))
                                            })
                                            .min_by(|a, b| a.1.total_cmp(&b.1))
                                            .map(|(id, _)| id)
                                    } else {
                                        None
                                    };
                                    if let Some(id) = icon_hit {
                                        picked_entity_id = Some(Some(id));
                                    } else {
                                        let uv = Vec2::new(
                                            (pos.x - resp.rect.left()) / resp.rect.width().max(1.0),
                                            (pos.y - resp.rect.top()) / resp.rect.height().max(1.0),
                                        );
                                        let aspect = (resp.rect.width() / resp.rect.height().max(1.0))
                                            .max(0.01);
                                        let (origin, dir) = state.camera.screen_ray(uv, aspect);
                                        picked_entity_id = Some(state.scene.pick_entity(origin, dir));
                                    }
                                }

                            if state.center_tab == CenterTab::Scene {
                                icons::draw_orientation_gizmo(ui.painter(), resp.rect, &state.camera);

                                let tool_name = match state.active_tool {
                                    TransformTool::View => "Tool: View (Q)",
                                    TransformTool::Move => "Tool: Move (W)",
                                    TransformTool::Rotate => "Tool: Rotate (E)",
                                    TransformTool::Scale => "Tool: Scale (R)",
                                };
                                let sel_name = state
                                    .selected_entity_id
                                    .and_then(|id| state.scene.entities.iter().find(|e| e.id == id))
                                    .map(|e| e.name.as_str())
                                    .unwrap_or("None");
                                let pill_text = format!("{tool_name}  •  {sel_name}");
                                let pill_w = (pill_text.len() as f32 * 6.4 + 20.0).clamp(160.0, 340.0);
                                let pill_pos = egui::pos2(resp.rect.left() + 10.0, resp.rect.bottom() - 30.0);
                                let pill_rect = egui::Rect::from_min_size(pill_pos, egui::vec2(pill_w, 22.0));
                                ui.painter().rect_filled(
                                    pill_rect,
                                    5.0,
                                    egui::Color32::from_rgba_unmultiplied(22, 24, 29, 205),
                                );
                                ui.painter().rect_stroke(
                                    pill_rect,
                                    5.0,
                                    egui::Stroke::new(
                                        1.0,
                                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    egui::pos2(pill_rect.left() + 10.0, pill_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    pill_text,
                                    egui::FontId::proportional(11.0),
                                    U_TEXT,
                                );
                            } else {
                                if state.is_playing {
                                    // Subtle crosshair in center of Game View during Play Mode
                                    let c = resp.rect.center();
                                    let ch_col = egui::Color32::from_rgba_unmultiplied(240, 245, 255, 190);
                                    ui.painter().circle_filled(c, 2.5, ch_col);
                                    ui.painter().circle_stroke(c, 7.0, egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(76, 158, 245, 150)));
                                }
                                let hud_text = if state.is_playing {
                                    format!(
                                        "● PLAYING  •  WASD: Walk  •  Space: Jump  •  Shift: Sprint  •  Mouse: Look  •  Esc: Stop  •  FOV {:.0}°",
                                        state.camera.fov_y_radians.to_degrees()
                                    )
                                } else {
                                    format!(
                                        "GAME VIEW  •  {}x{}  •  FOV {:.0}°",
                                        state.offscreen.width,
                                        state.offscreen.height,
                                        state.camera.fov_y_radians.to_degrees()
                                    )
                                };
                                let pill_w = (hud_text.len() as f32 * 6.0 + 22.0).clamp(200.0, resp.rect.width() - 24.0);
                                let pill_rect = egui::Rect::from_min_size(
                                    egui::pos2(resp.rect.left() + 10.0, resp.rect.top() + 10.0),
                                    egui::vec2(pill_w, 22.0),
                                );
                                ui.painter().rect_filled(
                                    pill_rect,
                                    5.0,
                                    egui::Color32::from_rgba_unmultiplied(20, 24, 30, 200),
                                );
                                ui.painter().rect_stroke(
                                    pill_rect,
                                    5.0,
                                    egui::Stroke::new(
                                        1.0,
                                        if state.is_playing { U_GREEN_OK } else { egui::Color32::from_rgba_unmultiplied(255, 255, 255, 28) },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    egui::pos2(pill_rect.left() + 10.0, pill_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    hud_text,
                                    egui::FontId::proportional(11.0),
                                    if state.is_playing { U_GREEN_OK } else { egui::Color32::from_rgba_unmultiplied(220, 220, 220, 200) },
                                );
                            }
                        });

                    // Drag-and-drop overlay & release handling for Asset Browser -> Scene / Inspector
                    if let Some((drag_kind, drag_name)) = state.dragging_asset.clone() {
                        let ptr_pos = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
                        let any_down = ui.input(|i| i.pointer.any_down());

                        if let Some(pos) = ptr_pos {
                            let over_inspector = inspector_panel_rect
                                .is_some_and(|r| r.contains(pos))
                                && state.right_tab == RightTab::Inspector;
                            let over_viewport = viewport_panel_rect
                                .is_some_and(|r| r.contains(pos))
                                && state.center_tab == CenterTab::Scene;

                            let fg = ui.ctx().layer_painter(egui::LayerId::new(
                                egui::Order::Foreground,
                                egui::Id::unique("asset_drag_overlay"),
                            ));

                            if over_inspector && let Some(r) = inspector_panel_rect {
                                fg.rect_stroke(
                                    r.shrink(2.0),
                                    4.0,
                                    egui::Stroke::new(2.0, egui::Color32::from_rgb(76, 209, 178)),
                                    egui::StrokeKind::Inside,
                                );
                                if !any_down {
                                    dropped_asset_on_inspector = Some((drag_kind, drag_name.clone()));
                                }
                            } else if over_viewport && let Some(r) = viewport_panel_rect {
                                fg.rect_stroke(
                                    r.shrink(2.0),
                                    4.0,
                                    egui::Stroke::new(2.0, U_BLUE_BRIGHT),
                                    egui::StrokeKind::Inside,
                                );
                                if !any_down {
                                    dropped_asset_on_scene = Some((drag_kind, drag_name.clone(), pos));
                                }
                            }

                            let badge_label = if over_inspector {
                                format!("Attach to Inspector: {drag_name}")
                            } else if over_viewport {
                                format!("Drop into Scene: {drag_name}")
                            } else {
                                drag_name.clone()
                            };
                            let badge_pos = pos + egui::vec2(14.0, 12.0);
                            let badge_w = (badge_label.len() as f32 * 6.5 + 20.0).clamp(100.0, 280.0);
                            let badge_rect = egui::Rect::from_min_size(badge_pos, egui::vec2(badge_w, 22.0));
                            fg.rect_filled(badge_rect, 5.0, U_BG_PANEL);
                            fg.rect_stroke(
                                badge_rect,
                                5.0,
                                egui::Stroke::new(1.0, if drag_kind == 4 { egui::Color32::from_rgb(76, 209, 178) } else { U_BLUE_BRIGHT }),
                                egui::StrokeKind::Inside,
                            );
                            fg.text(
                                egui::pos2(badge_rect.left() + 10.0, badge_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                badge_label,
                                egui::FontId::proportional(11.0),
                                U_TEXT,
                            );
                        }

                        if !any_down {
                            state.dragging_asset = None;
                        }
                    }

                    // Quick Open (Ctrl+P) command & entity palette
                    let mut qo_items = vec![
                        panels::quick_open::QuickOpenItem::new("cmd:save", "Save Scene", "Command", "Ctrl+S"),
                        panels::quick_open::QuickOpenItem::new("cmd:add_cube", "Add Cube", "Command", "Create primitive"),
                        panels::quick_open::QuickOpenItem::new("cmd:frame", "Frame Scene", "Command", "Home"),
                        panels::quick_open::QuickOpenItem::new("tab:scene", "Switch to Scene View", "Tab", "Center"),
                        panels::quick_open::QuickOpenItem::new("tab:graph", "Switch to Graph Editor", "Tab", "Visual Scripting"),
                        panels::quick_open::QuickOpenItem::new("tab:code", "Switch to Code Editor", "Tab", "Rust Script"),
                        panels::quick_open::QuickOpenItem::new("tab:ui", "Switch to UI Editor", "Tab", "Game UI"),
                        panels::quick_open::QuickOpenItem::new("tab:material", "Open Material Editor", "Tab", "Inspector"),
                        panels::quick_open::QuickOpenItem::new("tab:lighting", "Open Lighting Panel", "Tab", "Inspector"),
                        panels::quick_open::QuickOpenItem::new("tab:settings", "Open Editor Settings", "Tab", "Inspector"),
                        panels::quick_open::QuickOpenItem::new("tab:terrain", "Open Landscape Editor", "Tab", "Bottom"),
                        panels::quick_open::QuickOpenItem::new("tab:tilemap", "Open Tilemap Palette", "Tab", "Bottom"),
                        panels::quick_open::QuickOpenItem::new("tab:collab", "Open Collab Panel", "Tab", "Bottom"),
                        panels::quick_open::QuickOpenItem::new("tab:profiler", "Open Frame Profiler", "Tab", "Bottom"),
                    ];
                    for ent in &state.scene.entities {
                        qo_items.push(panels::quick_open::QuickOpenItem::new(
                            format!("ent:{}", ent.id),
                            ent.name.clone(),
                            "Entity",
                            format!("id={}", ent.id),
                        ));
                    }
                    if let Some(picked) = panels::quick_open::show_quick_open(
                        ui.ctx(),
                        &mut state.quick_open,
                        &qo_items,
                    ) {
                        if let Some(id_str) = picked.strip_prefix("ent:") {
                            if let Ok(id) = id_str.parse::<u64>() {
                                state.selected_entity_id = Some(id);
                                state.center_tab = CenterTab::Scene;
                            }
                        } else {
                            match picked.as_str() {
                                "cmd:save" => action_save = true,
                                "cmd:add_cube" => action_add_cube = true,
                                "cmd:frame" => action_frame_scene = true,
                                "tab:scene" => state.center_tab = CenterTab::Scene,
                                "tab:graph" => state.center_tab = CenterTab::Graph,
                                "tab:code" => state.center_tab = CenterTab::Code,
                                "tab:ui" => state.center_tab = CenterTab::Ui,
                                "tab:material" => state.right_tab = RightTab::Material,
                                "tab:lighting" => state.right_tab = RightTab::Lighting,
                                "tab:settings" => state.right_tab = RightTab::Settings,
                                "tab:terrain" => state.bottom_tab = BottomTab::Landscape,
                                "tab:tilemap" => state.bottom_tab = BottomTab::Tilemap,
                                "tab:collab" => state.bottom_tab = BottomTab::Collab,
                                "tab:profiler" => state.bottom_tab = BottomTab::Profiler,
                                _ => {}
                            }
                        }
                    }
                });

                if action_push_undo {
                    state.push_undo();
                }
                if action_reset_transform && let Some(sel_id) = state.selected_entity_id {
                    state.push_undo();
                    if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id) {
                        ent.position = glam::Vec3::ZERO;
                        ent.rotation_deg = glam::Vec3::ZERO;
                        ent.scale = glam::Vec3::ONE;
                        state.log(LogLevel::Info, format!("Reset Transform for id={sel_id}."));
                    }
                }
                if action_snap_ground && let Some(sel_id) = state.selected_entity_id {
                    state.push_undo();
                    if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id) {
                        ent.position.y = ent.scale.y * 0.5;
                        state.log(
                            LogLevel::Info,
                            format!("Snapped id={sel_id} to ground (Y=0)."),
                        );
                    }
                }
                if action_undo {
                    state.undo();
                }
                if action_redo {
                    state.redo();
                }
                if action_duplicate {
                    state.duplicate_selected();
                }
                if action_export_obj {
                    state.export_scene_obj();
                }
                if action_export_glb {
                    state.export_scene_glb();
                }
                if action_reset_demo_scene {
                    state.push_undo();
                    state.scene = Scene::default_demo();
                    state.selected_entity_id = state
                        .scene
                        .entities
                        .iter()
                        .find(|e| e.id == 4)
                        .map(|e| e.id);
                    state.log(LogLevel::Info, "Reset scene to Default Demo Scene.");
                }
                if let Some(comp_key) = action_add_component
                    && let Some(sel_id) = state.selected_entity_id
                {
                    state.push_undo();
                    let attached_name = state
                        .scene
                        .entities
                        .iter_mut()
                        .find(|e| e.id == sel_id)
                        .map(|ent| {
                            match comp_key {
                                "mesh" => ent.has_mesh_renderer = true,
                                "rigidbody" => {
                                    ent.rigidbody.get_or_insert_with(
                                        cairn_core::RigidbodyComponent::default,
                                    );
                                }
                                "collider" => {
                                    ent.box_collider.get_or_insert_with(
                                        cairn_core::BoxColliderComponent::default,
                                    );
                                }
                                "light" => {
                                    ent.light
                                        .get_or_insert_with(cairn_core::LightComponent::default);
                                }
                                "camera" => {
                                    ent.camera_component
                                        .get_or_insert_with(cairn_core::CameraComponent::default);
                                }
                                "script" => {
                                    ent.script
                                        .get_or_insert_with(cairn_core::ScriptComponent::default);
                                }
                                "audio" => {
                                    ent.audio_source.get_or_insert_with(
                                        cairn_core::AudioSourceComponent::default,
                                    );
                                }
                                _ => {}
                            }
                            ent.name.clone()
                        });
                    if let Some(ent_name) = attached_name {
                        state.log(
                            LogLevel::Ok,
                            format!("Added component '{comp_key}' to '{ent_name}'."),
                        );
                    }
                }
                if action_save {
                    state.save_scene();
                }
                if let Some((kind, name)) = dropped_asset_on_inspector {
                    if let Some(sel_id) = state.selected_entity_id {
                        let stem = asset_stem_name(&name);
                        match kind {
                            4 => {
                                state.push_undo();
                                if let Some(ent) =
                                    state.scene.entities.iter_mut().find(|e| e.id == sel_id)
                                {
                                    ent.script = Some(cairn_core::ScriptComponent {
                                        name: stem.clone(),
                                        enabled: true,
                                    });
                                    let ent_name = ent.name.clone();
                                    state.log(
                                        LogLevel::Ok,
                                        format!("Attached script '{stem}' to '{ent_name}'."),
                                    );
                                }
                            }
                            2 => {
                                state.push_undo();
                                if let Some(ent) =
                                    state.scene.entities.iter_mut().find(|e| e.id == sel_id)
                                {
                                    ent.roughness = 0.45;
                                    ent.metallic = 0.35;
                                    ent.ao = 0.95;
                                    let ent_name = ent.name.clone();
                                    state.log(
                                        LogLevel::Ok,
                                        format!("Applied material '{name}' to '{ent_name}'."),
                                    );
                                }
                            }
                            _ => {
                                state.log(
                                    LogLevel::Info,
                                    format!("Asset '{name}' dropped on Inspector (select a Script or Material to attach)."),
                                );
                            }
                        }
                    } else {
                        state.log(
                            LogLevel::Warn,
                            format!("Select a GameObject before dropping '{name}' onto Inspector."),
                        );
                    }
                }
                if let Some((kind, name, drop_pos)) = dropped_asset_on_scene
                    && let Some(vr) = viewport_panel_rect
                {
                    let uv_x = ((drop_pos.x - vr.left()) / vr.width().max(1.0)).clamp(0.0, 1.0);
                    let uv_y = ((drop_pos.y - vr.top()) / vr.height().max(1.0)).clamp(0.0, 1.0);
                    let aspect = vr.width() / vr.height().max(1.0);
                    let (origin, dir) = state.camera.screen_ray(Vec2::new(uv_x, uv_y), aspect);
                    let hit_id = state.scene.pick_entity(origin, dir);
                    let stem = asset_stem_name(&name);

                    if kind == 4 {
                        if let Some(id) = hit_id {
                            state.push_undo();
                            state.selected_entity_id = Some(id);
                            if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == id)
                            {
                                ent.script = Some(cairn_core::ScriptComponent {
                                    name: stem.clone(),
                                    enabled: true,
                                });
                                let ent_name = ent.name.clone();
                                state.log(
                                    LogLevel::Ok,
                                    format!("Attached script '{stem}' to '{ent_name}'."),
                                );
                            }
                        } else {
                            state.log(
                                LogLevel::Warn,
                                format!(
                                    "Drop script '{name}' directly onto an entity or the Inspector."
                                ),
                            );
                        }
                    } else if kind == 2 {
                        if let Some(id) = hit_id {
                            state.push_undo();
                            state.selected_entity_id = Some(id);
                            if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == id)
                            {
                                ent.roughness = 0.45;
                                ent.metallic = 0.35;
                                ent.ao = 0.95;
                                let ent_name = ent.name.clone();
                                state.log(
                                    LogLevel::Ok,
                                    format!("Applied material '{name}' to '{ent_name}'."),
                                );
                            }
                        } else {
                            state.log(
                                LogLevel::Warn,
                                format!(
                                    "Drop material '{name}' directly onto an entity in Scene View."
                                ),
                            );
                        }
                    } else {
                        let spawn_pos = if dir.y.abs() > 0.001 && (-origin.y / dir.y) > 0.0 {
                            let t = (-origin.y / dir.y).clamp(1.0, 24.0);
                            origin + dir * t + glam::Vec3::new(0.0, 0.5, 0.0)
                        } else {
                            origin + dir * 6.0
                        };
                        state.push_undo();
                        let id = state.scene.add_cube(stem.clone(), spawn_pos);
                        state.selected_entity_id = Some(id);
                        state.log(
                            LogLevel::Ok,
                            format!("Spawned '{stem}' [id={id}] from Asset Browser."),
                        );
                    }
                }
                if action_add_cube {
                    state.push_undo();
                    let count = state.scene.entities.len() + 1;
                    let id = state
                        .scene
                        .add_cube(format!("Cube ({count})"), glam::Vec3::new(0.0, 2.5, 0.0));
                    state.selected_entity_id = Some(id);
                    state.log(LogLevel::Info, format!("Created Cube ({count}) [id={id}]."));
                }
                if let Some(parent_id) = action_add_empty {
                    state.push_undo();
                    let count = state.scene.entities.len() + 1;
                    let id = state
                        .scene
                        .add_empty(format!("GameObject ({count})"), parent_id);
                    if let Some(pid) = parent_id {
                        state.collapsed_entities.remove(&pid);
                    }
                    state.selected_entity_id = Some(id);
                    state.log(
                        LogLevel::Info,
                        format!("Created empty GameObject ({count}) [id={id}]."),
                    );
                }
                if let Some((parent_id, mesh, label)) = action_add_mesh_child {
                    state.push_undo();
                    let count = state.scene.entities.len() + 1;
                    let pos = if parent_id.is_some() {
                        glam::Vec3::new(0.0, 1.0, 0.0)
                    } else {
                        glam::Vec3::new(0.0, 2.0, 0.0)
                    };
                    let id = state.scene.add_entity_with_mesh(
                        format!("{label} ({count})"),
                        pos,
                        mesh,
                        parent_id,
                    );
                    if let Some(pid) = parent_id {
                        state.collapsed_entities.remove(&pid);
                    }
                    state.selected_entity_id = Some(id);
                    state.log(
                        LogLevel::Info,
                        format!("Created {label} ({count}) [id={id}]."),
                    );
                }
                if let Some(parent_id) = action_add_light {
                    state.push_undo();
                    let count = state.scene.entities.len() + 1;
                    let id = state
                        .scene
                        .add_empty(format!("Point Light ({count})"), parent_id);
                    if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == id) {
                        ent.position = glam::Vec3::new(0.0, 3.0, 0.0);
                        ent.light = Some(cairn_core::LightComponent::default());
                    }
                    if let Some(pid) = parent_id {
                        state.collapsed_entities.remove(&pid);
                    }
                    state.selected_entity_id = Some(id);
                    state.log(
                        LogLevel::Info,
                        format!("Created Point Light ({count}) [id={id}]."),
                    );
                }
                if let Some(parent_id) = action_add_camera {
                    state.push_undo();
                    let count = state.scene.entities.len() + 1;
                    let id = state
                        .scene
                        .add_empty(format!("Camera ({count})"), parent_id);
                    if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == id) {
                        ent.position = glam::Vec3::new(0.0, 2.0, 6.0);
                        ent.camera_component = Some(cairn_core::CameraComponent::default());
                    }
                    if let Some(pid) = parent_id {
                        state.collapsed_entities.remove(&pid);
                    }
                    state.selected_entity_id = Some(id);
                    state.log(
                        LogLevel::Info,
                        format!("Created Camera ({count}) [id={id}]."),
                    );
                }
                if let Some(eid) = action_rename_entity
                    && let Some(ent) = state.scene.entities.iter().find(|e| e.id == eid)
                {
                    state.selected_entity_id = Some(eid);
                    state.renaming_entity_id = Some(eid);
                    state.rename_buffer = ent.name.clone();
                }
                if let Some(eid) = action_duplicate_entity {
                    state.selected_entity_id = Some(eid);
                    state.duplicate_selected();
                }
                if let Some(eid) = action_focus_entity {
                    state.selected_entity_id = Some(eid);
                    state.focus_selected();
                }
                if let Some((child_id, new_parent)) = action_reparent {
                    state.push_undo();
                    if state.scene.set_parent(child_id, new_parent) {
                        if let Some(pid) = new_parent {
                            state.collapsed_entities.remove(&pid);
                        }
                        state.log(
                            LogLevel::Info,
                            format!("Reparented id={child_id} -> {new_parent:?}."),
                        );
                    }
                }
                if let Some(eid) = action_delete_entity {
                    state.push_undo();
                    let removed = state.scene.delete_entity_recursive(eid);
                    state.selected_entity_id = state.scene.entities.first().map(|e| e.id);
                    state.log(
                        LogLevel::Info,
                        format!("Deleted GameObject id={eid} ({removed} total)."),
                    );
                }
                if action_spawn_cairn {
                    state.push_undo();
                    let seed = state.time.frame_count().wrapping_add(17);
                    let offset_x = ((seed % 7) as f32 - 3.0) * 1.6;
                    let offset_z = (((seed / 7) % 5) as f32 - 2.0) * 1.6;
                    let top_id = state.scene.spawn_procedural_cairn(offset_x, offset_z, seed);
                    state.selected_entity_id = Some(top_id);
                    state.log(
                        LogLevel::Ok,
                        format!(
                            "Generated procedural 5-stone Cairn at ({offset_x:.1}, {offset_z:.1})."
                        ),
                    );
                }
                if action_delete_selected && let Some(sel_id) = state.selected_entity_id {
                    state.push_undo();
                    let removed = state.scene.delete_entity_recursive(sel_id);
                    state.selected_entity_id = state.scene.entities.first().map(|e| e.id);
                    state.log(
                        LogLevel::Info,
                        format!("Deleted GameObject id={sel_id} ({removed} total)."),
                    );
                }
                if action_toggle_play {
                    if state.is_playing {
                        state.exit_play_mode();
                    } else {
                        state.enter_play_mode();
                    }
                }
                if action_run {
                    state.launch_standalone();
                }
                if action_clear_console {
                    state.console.clear();
                }
                if let Some(msg) = action_timeline_log {
                    state.log(LogLevel::Info, msg);
                }
                if action_step {
                    let phys_start = std::time::Instant::now();
                    state.physics.step(&mut state.scene, 1.0 / 60.0);
                    state.profiler.record("Physics", phys_start.elapsed());
                    state.log(LogLevel::Info, "Stepped 1 frame (physics dt=1/60s).");
                }
                if action_frame_scene {
                    state.frame_scene();
                }
                if action_scene_stats {
                    let total = state.scene.entities.len();
                    let visible = state.scene.entities.iter().filter(|e| e.visible).count();
                    let extent = state
                        .scene
                        .bounds()
                        .map(|(min_v, max_v)| (max_v - min_v).max_element())
                        .unwrap_or(0.0);
                    let cam_mode = if state.camera.is_2d {
                        "2D Ortho"
                    } else {
                        "3D Perspective"
                    };
                    let shading = state.shading_mode.label();
                    state.log(
                        LogLevel::Info,
                        format!(
                            "Stats: {visible}/{total} visible | extent={extent:.1}m | {cam_mode} | {shading}"
                        ),
                    );
                }
                if action_help_controls {
                    state.log(
                        LogLevel::Info,
                        "Controls: Right-Drag+WASD/Q/E fly | Alt+Left-Drag orbit | Middle-Drag pan | Scroll zoom | F focus | Home frame | Q/W/E/R tools | Ctrl+Z/Shift+Z/Y/D/S/P | Play: WASD+Space+Shift+Esc | Del delete",
                    );
                }
                if viewport_scroll_y.abs() > 0.0 {
                    state.camera.zoom(viewport_scroll_y);
                }
                if viewport_orbit_delta.length_sq() > 0.0 {
                    let pivot = state
                        .selected_entity_id
                        .map(|id| state.scene.world_position(id))
                        .unwrap_or(glam::Vec3::ZERO);
                    state.camera.orbit(
                        pivot,
                        glam::Vec2::new(viewport_orbit_delta.x, viewport_orbit_delta.y),
                    );
                }
                if viewport_pan_delta.length_sq() > 0.0 {
                    let ref_dist = state
                        .selected_entity_id
                        .map(|id| {
                            state
                                .camera
                                .position
                                .distance(state.scene.world_position(id))
                        })
                        .unwrap_or(8.0);
                    state.camera.pan(
                        glam::Vec2::new(viewport_pan_delta.x, viewport_pan_delta.y),
                        ref_dist,
                    );
                }
                if action_toggle_2d {
                    if state.camera.is_2d {
                        state.camera = FlyCamera::default();
                        state.log(LogLevel::Info, "Switched Scene View to 3D Perspective.");
                    } else {
                        state.camera.is_2d = true;
                        state.camera.position = glam::Vec3::new(0.0, 1.8, 12.0);
                        state.camera.yaw = -std::f32::consts::FRAC_PI_2;
                        state.camera.pitch = 0.0;
                        state.log(LogLevel::Info, "Switched Scene View to 2D Orthographic.");
                    }
                }
                if let Some((axis, delta)) = gizmo_delta
                    && let Some(sel_id) = state.selected_entity_id
                    && let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id)
                {
                    let snap_active = state.grid_snap || ctrl_snap_held;
                    match state.active_tool {
                        TransformTool::Rotate => {
                            let step = snap_active.then_some(state.editor_settings.rotate_snap_deg);
                            match axis {
                                0 => {
                                    ent.rotation_deg.x = apply_snapped_delta(
                                        ent.rotation_deg.x,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    );
                                }
                                1 => {
                                    ent.rotation_deg.y = apply_snapped_delta(
                                        ent.rotation_deg.y,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    );
                                }
                                _ => {
                                    ent.rotation_deg.z = apply_snapped_delta(
                                        ent.rotation_deg.z,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    );
                                }
                            }
                        }
                        TransformTool::Scale => {
                            let step = snap_active.then_some(state.editor_settings.scale_snap);
                            match axis {
                                0 => {
                                    ent.scale.x = apply_snapped_delta(
                                        ent.scale.x,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    )
                                    .max(0.05);
                                }
                                1 => {
                                    ent.scale.y = apply_snapped_delta(
                                        ent.scale.y,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    )
                                    .max(0.05);
                                }
                                _ => {
                                    ent.scale.z = apply_snapped_delta(
                                        ent.scale.z,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    )
                                    .max(0.05);
                                }
                            }
                        }
                        _ => {
                            let step = snap_active.then_some(state.editor_settings.move_snap);
                            match axis {
                                0 => {
                                    ent.position.x = apply_snapped_delta(
                                        ent.position.x,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    );
                                }
                                1 => {
                                    ent.position.y = apply_snapped_delta(
                                        ent.position.y,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    );
                                }
                                _ => {
                                    ent.position.z = apply_snapped_delta(
                                        ent.position.z,
                                        &mut state.gizmo_drag_accum,
                                        delta,
                                        step,
                                    );
                                }
                            }
                        }
                    }
                }
                if let Some(hit) = picked_entity_id {
                    state.selected_entity_id = hit;
                    if let Some(id) = hit
                        && let Some(ent) = state.scene.entities.iter().find(|e| e.id == id)
                    {
                        let name = ent.name.clone();
                        state.log(LogLevel::Info, format!("Selected '{name}' (id={id})."));
                    }
                }

                state
                    .egui_winit
                    .handle_platform_output(&state.window, full_output.platform_output);

                let tris = state
                    .egui_ctx
                    .tessellate(full_output.shapes, full_output.pixels_per_point);

                let mut textures_delta = full_output.textures_delta;
                for (id, deltas) in &textures_delta.set {
                    for delta in deltas {
                        state.egui_renderer.update_texture(
                            &state.gpu.device,
                            &state.gpu.queue,
                            *id,
                            delta,
                        );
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

                if let Some(shot_path) = state.screenshot_path.clone() {
                    let w = state.gpu.surface_config.width.max(1);
                    let h = state.gpu.surface_config.height.max(1);
                    let shot_target = OffscreenTarget::new(
                        &state.gpu.device,
                        w,
                        h,
                        wgpu::TextureFormat::Rgba8Unorm,
                    );
                    {
                        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("Cairn Editor Screenshot Pass"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &shot_target.view,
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
                    state.gpu.queue.submit(Some(encoder.finish()));

                    for id in &textures_delta.free {
                        state.egui_renderer.free_texture(id);
                    }
                    textures_delta.clear();

                    state.screenshot_frames += 1;
                    if state.screenshot_frames >= 2 {
                        let rgba = readback_texture_rgba(
                            &state.gpu.device,
                            &state.gpu.queue,
                            &shot_target.texture,
                            w,
                            h,
                        );
                        if let Some(parent) = shot_path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Err(err) =
                            image::save_buffer(&shot_path, &rgba, w, h, image::ColorType::Rgba8)
                        {
                            log::error!("Failed to save screenshot: {err}");
                        } else {
                            log::info!("Saved screenshot to {}", shot_path.display());
                        }
                        event_loop.exit();
                    }
                    return;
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

                for id in &textures_delta.free {
                    state.egui_renderer.free_texture(id);
                }
                textures_delta.clear();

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

fn build_hierarchy_rows(
    scene: &Scene,
    collapsed: &HashSet<u64>,
    filter_lower: &str,
) -> Vec<(u64, usize, bool)> {
    let mut rows = Vec::new();
    if !filter_lower.is_empty() {
        for ent in &scene.entities {
            if ent.name.to_lowercase().contains(filter_lower) {
                rows.push((ent.id, 0, false));
            }
        }
        return rows;
    }

    fn walk(
        scene: &Scene,
        collapsed: &HashSet<u64>,
        parent_id: Option<u64>,
        depth: usize,
        out: &mut Vec<(u64, usize, bool)>,
    ) {
        if depth > 64 {
            return;
        }
        for id in scene.children_of(parent_id) {
            let children = scene.children_of(Some(id));
            let has_children = !children.is_empty();
            out.push((id, depth, has_children));
            if has_children && !collapsed.contains(&id) {
                walk(scene, collapsed, Some(id), depth + 1, out);
            }
        }
    }

    walk(scene, collapsed, None, 0, &mut rows);
    rows
}

fn resolve_player_collision(
    mut pos: glam::Vec3,
    prev_y: f32,
    eye_height: f32,
    vel_y: &mut f32,
    grounded: &mut bool,
    scene: &Scene,
) -> glam::Vec3 {
    const HALF_W: f32 = 0.32;
    const STEP_SNAP: f32 = 0.2;
    let prev_feet = prev_y - eye_height;
    let mut support_y = 0.0_f32;

    for ent in &scene.entities {
        if !ent.has_mesh_renderer
            || ent.mesh != cairn_core::MeshKind::Cube
            || !scene.is_effectively_visible(ent.id)
        {
            continue;
        }
        let center = scene.world_position(ent.id);
        let half = ent.scale.abs() * 0.5;
        let min_x = center.x - half.x;
        let max_x = center.x + half.x;
        let min_z = center.z - half.z;
        let max_z = center.z + half.z;
        let box_bot = center.y - half.y;
        let box_top = center.y + half.y;

        let overlap_x = (pos.x + HALF_W > min_x) && (pos.x - HALF_W < max_x);
        let overlap_z = (pos.z + HALF_W > min_z) && (pos.z - HALF_W < max_z);
        if !overlap_x || !overlap_z {
            continue;
        }

        if prev_feet >= box_top - STEP_SNAP && *vel_y <= 0.0 {
            support_y = support_y.max(box_top);
            continue;
        }

        let feet = pos.y - eye_height;
        let head = pos.y + 0.1;
        if head > box_bot && feet < box_top {
            let push_left = (pos.x + HALF_W) - min_x;
            let push_right = max_x - (pos.x - HALF_W);
            let push_back = (pos.z + HALF_W) - min_z;
            let push_front = max_z - (pos.z - HALF_W);
            let min_push = push_left.min(push_right).min(push_back).min(push_front);
            if (min_push - push_left).abs() < 1e-4 {
                pos.x -= push_left;
            } else if (min_push - push_right).abs() < 1e-4 {
                pos.x += push_right;
            } else if (min_push - push_back).abs() < 1e-4 {
                pos.z -= push_back;
            } else {
                pos.z += push_front;
            }
        }
    }

    if pos.y - eye_height <= support_y {
        pos.y = support_y + eye_height;
        *vel_y = 0.0;
        *grounded = true;
    } else {
        *grounded = false;
    }
    pos
}

fn asset_stem_name(name: &str) -> String {
    let clean = name.trim_end_matches('/');
    std::path::Path::new(clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(clean)
        .to_string()
}

fn classify_asset_kind(name: &str, is_dir: bool) -> u8 {
    if is_dir {
        return 0;
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".cairn")
        || lower.ends_with(".json")
        || lower.ends_with(".glb")
        || lower.ends_with(".obj")
    {
        1
    } else if lower.ends_with(".mat") {
        2
    } else if lower.ends_with(".rs")
        || lower.ends_with(".wasm")
        || lower.ends_with(".dll")
        || lower.ends_with(".so")
    {
        4
    } else {
        3
    }
}

fn list_asset_entries(dir: &std::path::Path) -> Vec<(u8, String)> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir());
            if is_dir {
                dirs.push((0u8, format!("{name}/")));
            } else {
                files.push((classify_asset_kind(&name, false), name));
            }
        }
    }
    dirs.sort_by(|a, b| a.1.cmp(&b.1));
    files.sort_by(|a, b| a.1.cmp(&b.1));
    dirs.extend(files);
    dirs
}

fn apply_entity_rename(target: &mut String, candidate: &str) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() || trimmed == target {
        return false;
    }
    *target = trimmed.to_string();
    true
}

fn snap_step(val: f32, step: f32) -> f32 {
    (val / step).round() * step
}

fn apply_snapped_delta(current: f32, accum: &mut f32, delta: f32, step: Option<f32>) -> f32 {
    match step {
        None => {
            *accum = 0.0;
            current + delta
        }
        Some(s) => {
            *accum += delta;
            if accum.abs() >= s {
                let snapped_delta = (*accum / s).trunc() * s;
                *accum -= snapped_delta;
                snap_step(current + snapped_delta, s)
            } else {
                current
            }
        }
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let (project_arg, screenshot_arg, bottom_tab_arg) = parse_cli_args();

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnEditorApp {
        project_arg,
        screenshot_arg,
        bottom_tab_arg,
        state: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        add_position_keyframe, apply_entity_rename, apply_snapped_delta, asset_stem_name,
        build_hierarchy_rows, classify_asset_kind, resolve_player_collision,
    };
    use cairn_core::{MeshKind, Scene};
    use std::collections::HashSet;

    #[test]
    fn build_hierarchy_rows_respects_collapse_and_filter() {
        let mut scene = Scene::default_demo();
        let parent = scene.add_empty("Group", None);
        let child =
            scene.add_entity_with_mesh("ChildCube", glam::Vec3::Y, MeshKind::Cube, Some(parent));

        let mut collapsed = HashSet::new();
        let expanded_rows = build_hierarchy_rows(&scene, &collapsed, "");
        assert!(expanded_rows.contains(&(parent, 0, true)));
        assert!(expanded_rows.contains(&(child, 1, false)));

        collapsed.insert(parent);
        let collapsed_rows = build_hierarchy_rows(&scene, &collapsed, "");
        assert!(collapsed_rows.contains(&(parent, 0, true)));
        assert!(!collapsed_rows.iter().any(|(id, _, _)| *id == child));

        let filtered = build_hierarchy_rows(&scene, &collapsed, "child");
        assert_eq!(filtered, vec![(child, 0, false)]);
    }

    #[test]
    fn player_collision_pushes_out_of_wall_and_lands_on_cube() {
        let scene = Scene::default_demo();
        // Cairn Base is at (0, 0.45, 0) with scale (2.2, 0.9, 2.2) -> top at y=0.9, x/z in [-1.1, 1.1]
        let mut vel_y = 0.0;
        let mut grounded = false;
        let pushed = resolve_player_collision(
            glam::Vec3::new(1.25, 1.7, 0.0),
            1.7,
            1.7,
            &mut vel_y,
            &mut grounded,
            &scene,
        );
        assert!(pushed.x >= 1.1 + 0.31);
        assert!(grounded);

        // Landing cleanly on top of Cairn Base (top = 0.9 -> eye_y = 2.6)
        let mut fall_v = -2.0;
        let mut on_ground = false;
        let landed = resolve_player_collision(
            glam::Vec3::new(0.0, 2.55, 0.0),
            2.75,
            1.7,
            &mut fall_v,
            &mut on_ground,
            &scene,
        );
        assert!((landed.y - 2.6).abs() < 1e-4);
        assert!(on_ground);
        assert_eq!(fall_v, 0.0);
    }

    #[test]
    fn classify_asset_kind_maps_extensions() {
        assert_eq!(classify_asset_kind("scenes", true), 0);
        assert_eq!(classify_asset_kind("MainScene.cairn", false), 1);
        assert_eq!(classify_asset_kind("model.glb", false), 1);
        assert_eq!(classify_asset_kind("DefaultLit.mat", false), 2);
        assert_eq!(classify_asset_kind("shader.wgsl", false), 3);
        assert_eq!(classify_asset_kind("PlayerController.rs", false), 4);
        assert_eq!(asset_stem_name("PlayerController.rs"), "PlayerController");
    }

    #[test]
    fn entity_rename_trims_and_ignores_blank() {
        let mut name = "Cube".to_string();
        assert!(!apply_entity_rename(&mut name, "   "));
        assert_eq!(name, "Cube");
        assert!(apply_entity_rename(&mut name, "  Pillar  "));
        assert_eq!(name, "Pillar");
    }

    #[test]
    fn unsnapped_delta_applies_directly() {
        let mut accum = 0.25;
        let out = apply_snapped_delta(1.0, &mut accum, 0.125, None);
        assert!((out - 1.125).abs() < 1e-6);
        assert_eq!(accum, 0.0);
    }

    #[test]
    fn snapped_delta_accumulates_and_snaps_to_grid() {
        let mut accum = 0.0;
        let mut pos = 0.0;
        pos = apply_snapped_delta(pos, &mut accum, 0.2, Some(0.5));
        assert_eq!(pos, 0.0);
        pos = apply_snapped_delta(pos, &mut accum, 0.2, Some(0.5));
        assert_eq!(pos, 0.0);
        pos = apply_snapped_delta(pos, &mut accum, 0.2, Some(0.5));
        assert!((pos - 0.5).abs() < 1e-6);
        assert!((accum - 0.1).abs() < 1e-6);
    }

    #[test]
    fn add_position_keyframe_creates_and_appends_track() {
        let mut tl = cairn_core::Timeline::default();
        add_position_keyframe(&mut tl, 7, 0.0, glam::Vec3::new(1.0, 2.0, 3.0));
        add_position_keyframe(&mut tl, 7, 2.0, glam::Vec3::new(4.0, 5.0, 6.0));
        add_position_keyframe(&mut tl, 9, 1.0, glam::Vec3::ZERO);

        assert_eq!(tl.position_tracks.len(), 2);
        assert_eq!(tl.position_tracks[0].entity_id, 7);
        assert_eq!(tl.position_tracks[0].keyframes.len(), 2);
        assert_eq!(tl.position_tracks[1].entity_id, 9);
        assert_eq!(tl.position_tracks[1].keyframes.len(), 1);
    }
}
