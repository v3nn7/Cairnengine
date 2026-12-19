#[allow(dead_code)]
mod discord_presence;
#[allow(dead_code)]
mod editor_installer;
#[allow(dead_code)]
mod game_exporter;
#[allow(dead_code)]
mod hub_update;
#[allow(dead_code)]
mod registry;
#[allow(dead_code)]
mod signature;
#[allow(dead_code)]
mod zip_extractor;
#[allow(dead_code)]
mod crash_report;
#[allow(dead_code)]
mod download_queue;
#[allow(dead_code)]
mod plugin_manifest;
#[allow(dead_code)]
mod project_tags;
#[allow(dead_code)]
mod telemetry;
#[allow(dead_code)]
mod template_gallery;
#[allow(dead_code)]
mod asset_store_index;
#[allow(dead_code)]
mod changelog_parser;
#[allow(dead_code)]
mod doctor;
#[allow(dead_code)]
mod shortcut_registry;
#[allow(dead_code)]
mod workspace_launcher;

use anyhow::Result;
use cairn_core::{
    DEFAULT_UPDATE_MANIFEST_URL, ProjectManifest, ProjectTemplate, UpdateStatus, check_for_updates,
};
use cairn_render::{GpuContext, OffscreenTarget, readback_texture_rgba};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HubNav {
    Projects,
    Create,
    Updates,
}

#[derive(Debug, Clone)]
enum UpdateCheckUiState {
    Idle,
    Checking,
    Result(Result<UpdateStatus, String>),
}

fn catalog_file_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg)
            .join("cairn-engine")
            .join("hub_projects.json");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("cairn-engine")
            .join("hub_projects.json");
    }
    PathBuf::from(".cairn_hub_projects.json")
}

fn default_projects_root() -> PathBuf {
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home).join("CairnProjects");
    }
    PathBuf::from("./projects")
}

impl HubCatalog {
    fn load() -> Self {
        let path = catalog_file_path();
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(cat) = serde_json::from_str(&raw)
        {
            return cat;
        }
        Self::default()
    }

    fn save(&self) -> Result<()> {
        let path = catalog_file_path();
        let json = serde_json::to_string_pretty(self)?;
        cairn_core::atomic_write(&path, json.as_bytes())
    }

    fn add_or_update(&mut self, entry: RecentProject) {
        self.projects.retain(|p| p.path != entry.path);
        self.projects.insert(0, entry);
    }
}

fn spawn_binary(bin_name: &str, project_dir: Option<&Path>) -> Result<()> {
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

    if let Some(dir) = project_dir {
        cmd.arg("--project").arg(dir);
    }
    cmd.spawn()?;
    Ok(())
}

fn unique_project_dir(parent: &Path, base_name: &str) -> (String, PathBuf) {
    let candidate = parent.join(base_name);
    if !candidate.exists() {
        return (base_name.to_string(), candidate);
    }
    for idx in 2..=999 {
        let name = format!("{base_name}-{idx}");
        let path = parent.join(&name);
        if !path.exists() {
            return (name, path);
        }
    }
    (base_name.to_string(), candidate)
}

fn project_initials(name: &str) -> String {
    let mut chars = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.chars().next());
    let first = chars.next().unwrap_or('C');
    let second = chars.next().or_else(|| name.chars().nth(1)).unwrap_or('E');
    format!(
        "{}{}",
        first.to_ascii_uppercase(),
        second.to_ascii_uppercase()
    )
}

struct HubCliArgs {
    create_dir: Option<PathBuf>,
    remove_path: Option<PathBuf>,
    template: ProjectTemplate,
    list_json: bool,
    screenshot: Option<PathBuf>,
}

fn parse_template_flag(raw: &str) -> ProjectTemplate {
    match raw.to_ascii_lowercase().as_str() {
        "empty" | "empty3d" | "empty_3d_world" => ProjectTemplate::Empty3DWorld,
        _ => ProjectTemplate::Cairn3DDemo,
    }
}

fn parse_hub_cli_args_from<I>(args: I) -> HubCliArgs
where
    I: IntoIterator<Item = String>,
{
    let mut out = HubCliArgs {
        create_dir: None,
        remove_path: None,
        template: ProjectTemplate::Cairn3DDemo,
        list_json: false,
        screenshot: None,
    };
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if arg == "--list" {
            out.list_json = true;
        } else if arg == "--remove" {
            out.remove_path = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--remove=") {
            out.remove_path = Some(PathBuf::from(rest));
        } else if arg == "--screenshot" {
            out.screenshot = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--screenshot=") {
            out.screenshot = Some(PathBuf::from(rest));
        } else if arg == "--create" {
            out.create_dir = iter.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--create=") {
            out.create_dir = Some(PathBuf::from(rest));
        } else if arg == "--template"
            && let Some(val) = iter.next()
        {
            out.template = parse_template_flag(&val);
        } else if let Some(rest) = arg.strip_prefix("--template=") {
            out.template = parse_template_flag(rest);
        }
    }
    out
}

const U_BG_DEEP: egui::Color32 = egui::Color32::from_rgb(20, 22, 27);
const U_BG_SIDE: egui::Color32 = egui::Color32::from_rgb(24, 27, 34);
const U_BG_PANEL: egui::Color32 = egui::Color32::from_rgb(31, 35, 43);
const U_BG_CARD: egui::Color32 = egui::Color32::from_rgb(38, 43, 53);
const U_BG_INPUT: egui::Color32 = egui::Color32::from_rgb(23, 26, 32);
const U_BG_WIDGET: egui::Color32 = egui::Color32::from_rgb(46, 52, 64);
const U_BG_HOVER: egui::Color32 = egui::Color32::from_rgb(58, 66, 82);
const U_BORDER: egui::Color32 = egui::Color32::from_rgb(46, 52, 64);
const U_BLUE: egui::Color32 = egui::Color32::from_rgb(47, 116, 192);
const U_BLUE_BRIGHT: egui::Color32 = egui::Color32::from_rgb(90, 162, 240);
const U_TEXT: egui::Color32 = egui::Color32::from_rgb(228, 232, 240);
const U_MUTED: egui::Color32 = egui::Color32::from_rgb(139, 148, 166);

fn apply_cairn_theme(ctx: &egui::Context) {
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
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = U_BG_WIDGET;
    visuals.widgets.inactive.weak_bg_fill = U_BG_INPUT;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, U_BORDER);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = U_BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = U_BG_WIDGET;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, U_BLUE_BRIGHT);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.active.bg_fill = U_BLUE;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, U_BLUE_BRIGHT);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(4);

    ctx.set_visuals(visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.window_margin = egui::Margin::same(10);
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
    ctx.set_fonts(fonts);
}

fn draw_cairn_logo(painter: &egui::Painter, rect: egui::Rect) {
    let cx = rect.center().x;
    let pts = vec![
        egui::pos2(cx, rect.top() + 2.0),
        egui::pos2(rect.right() - 2.0, rect.bottom() - 2.0),
        egui::pos2(rect.left() + 2.0, rect.bottom() - 2.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        U_BLUE_BRIGHT,
        egui::Stroke::NONE,
    ));
}

struct HubState {
    egui_renderer: egui_wgpu::Renderer,
    gpu: GpuContext,
    window: Arc<Window>,
    egui_ctx: egui::Context,
    egui_winit: egui_winit::State,
    catalog: HubCatalog,
    editor_registry: registry::EditorRegistry,
    nav: HubNav,
    search_query: String,
    new_project_name: String,
    new_project_parent: String,
    existing_project_path: String,
    update_manifest_url: String,
    update_state: UpdateCheckUiState,
    update_rx: Option<mpsc::Receiver<Result<UpdateStatus, String>>>,
    status_message: String,
    screenshot_path: Option<PathBuf>,
    screenshot_frames: u32,
}

impl HubState {
    fn trigger_update_check(&mut self) {
        let url = self.update_manifest_url.trim().to_string();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let (tx, rx) = mpsc::channel();
        self.update_state = UpdateCheckUiState::Checking;
        self.update_rx = Some(rx);
        self.status_message = format!("Checking updates at {url}...");

        std::thread::spawn(move || {
            let res = check_for_updates(&current, &url).map_err(|e| format!("{e:#}"));
            let _ = tx.send(res);
        });
    }
}

struct CairnHubApp {
    screenshot_arg: Option<PathBuf>,
    state: Option<HubState>,
}

impl ApplicationHandler for CairnHubApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let attrs = Window::default_attributes()
            .with_title("Cairn Hub — Project & Update Manager")
            .with_inner_size(winit::dpi::LogicalSize::new(1040.0, 660.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create hub window"));
        let gpu = GpuContext::new(window.clone()).expect("init GPU context");

        let egui_ctx = egui::Context::default();
        apply_cairn_theme(&egui_ctx);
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
            if self.screenshot_arg.is_some() {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                gpu.surface_format()
            },
            egui_wgpu::RendererOptions::default(),
        );

        let catalog = HubCatalog::load();
        let default_parent = default_projects_root().display().to_string();

        let editor_registry =
            registry::EditorRegistry::load(&registry::EditorRegistry::default_path())
                .unwrap_or_default();
        self.state = Some(HubState {
            egui_renderer,
            gpu,
            window,
            egui_ctx,
            egui_winit,
            catalog,
            editor_registry,
            nav: HubNav::Projects,
            search_query: String::new(),
            new_project_name: "MyCairnProject".to_string(),
            new_project_parent: default_parent,
            existing_project_path: String::new(),
            update_manifest_url: DEFAULT_UPDATE_MANIFEST_URL.to_string(),
            update_state: UpdateCheckUiState::Idle,
            update_rx: None,
            status_message: "Ready.".to_string(),
            screenshot_path: self.screenshot_arg.clone(),
            screenshot_frames: 0,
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
                if let Some(rx) = &state.update_rx
                    && let Ok(res) = rx.try_recv()
                {
                    state.status_message = match &res {
                        Ok(UpdateStatus::UpToDate { current }) => {
                            format!("Cairn Engine v{current} is up to date.")
                        }
                        Ok(UpdateStatus::UpdateAvailable { latest, .. }) => {
                            format!("Update available: v{latest}!")
                        }
                        Err(err) => format!("Update check failed: {err}"),
                    };
                    state.update_state = UpdateCheckUiState::Result(res);
                    state.update_rx = None;
                }

                let raw_input = state.egui_winit.take_egui_input(&state.window);
                let mut open_in_editor: Option<PathBuf> = None;
                let mut open_sandbox_editor = false;
                let mut quick_create_template: Option<(&'static str, cairn_core::ProjectTemplate)> =
                    None;
                let mut run_app: Option<PathBuf> = None;
                let mut remove_idx: Option<usize> = None;
                let mut create_clicked = false;
                let mut add_existing_clicked = false;
                let mut check_updates_clicked = false;

                let full_output = state.egui_ctx.run_ui(raw_input, |ui| {
                    // Left Navigation Rail
                    egui::Panel::left("hub_nav")
                        .default_size(210.0)
                        .resizable(false)
                        .frame(
                            egui::Frame::new()
                                .fill(U_BG_SIDE)
                                .stroke(egui::Stroke::new(1.0, U_BORDER))
                                .inner_margin(egui::Margin::same(12)),
                        )
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (logo_r, _) = ui
                                    .allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                                draw_cairn_logo(ui.painter(), logo_r);
                                ui.label(egui::RichText::new("CAIRN HUB").strong().size(16.0));
                            });
                            ui.add_space(16.0);

                            for (nav_item, label) in [
                                (HubNav::Projects, "Projects"),
                                (HubNav::Create, "New Project"),
                                (HubNav::Updates, "Updates"),
                            ] {
                                let active = state.nav == nav_item;
                                let btn = egui::Button::new(
                                    egui::RichText::new(label)
                                        .size(13.5)
                                        .strong()
                                        .color(if active { egui::Color32::WHITE } else { U_MUTED }),
                                )
                                .fill(if active { U_BLUE } else { egui::Color32::TRANSPARENT })
                                .stroke(egui::Stroke::NONE)
                                .corner_radius(6.0)
                                .min_size(egui::vec2(ui.available_width(), 34.0));
                                if ui.add(btn).clicked() {
                                    state.nav = nav_item;
                                }
                                ui.add_space(3.0);
                            }

                            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                                if ui.button("Check for Updates").clicked() {
                                    state.nav = HubNav::Updates;
                                    check_updates_clicked = true;
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Engine v{}",
                                        env!("CARGO_PKG_VERSION")
                                    ))
                                    .color(U_MUTED)
                                    .small(),
                                );
                            });
                        });

                    // Bottom Status Bar
                    egui::Panel::bottom("hub_status")
                        .frame(
                            egui::Frame::new()
                                .fill(U_BG_DEEP)
                                .stroke(egui::Stroke::new(1.0, U_BORDER))
                                .inner_margin(egui::Margin::symmetric(14, 6)),
                        )
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dot_r, _) = ui.allocate_exact_size(
                                    egui::vec2(8.0, 8.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(
                                    dot_r.center(),
                                    3.5,
                                    egui::Color32::from_rgb(72, 187, 120),
                                );
                                ui.label(
                                    egui::RichText::new(&state.status_message)
                                        .color(U_MUTED)
                                        .size(11.5),
                                );
                            });
                        });

                    // Main Content
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(U_BG_PANEL)
                                .inner_margin(egui::Margin::same(20)),
                        )
                        .show(ui, |ui| match state.nav {
                            HubNav::Projects => {
                                ui.horizontal(|ui| {
                                    ui.heading("Projects");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("+ New Project")
                                                            .color(egui::Color32::WHITE)
                                                            .strong(),
                                                    )
                                                    .fill(U_BLUE),
                                                )
                                                .clicked()
                                            {
                                                state.nav = HubNav::Create;
                                            }
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.search_query)
                                                    .hint_text("Filter projects...")
                                                    .desired_width(220.0),
                                            );
                                        },
                                    );
                                });
                                ui.add_space(10.0);

                                // Studio Hero Banner
                                egui::Frame::new()
                                    .fill(egui::Color32::from_rgb(28, 38, 56))
                                    .stroke(egui::Stroke::new(
                                        1.0,
                                        egui::Color32::from_rgb(56, 86, 128),
                                    ))
                                    .corner_radius(10.0)
                                    .inner_margin(egui::Margin::same(18))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (accent_r, _) = ui.allocate_exact_size(
                                                egui::vec2(4.0, 48.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().rect_filled(accent_r, 2.0, U_BLUE_BRIGHT);
                                            ui.add_space(8.0);
                                            let (hero_logo_r, _) = ui.allocate_exact_size(
                                                egui::vec2(38.0, 38.0),
                                                egui::Sense::hover(),
                                            );
                                            draw_cairn_logo(ui.painter(), hero_logo_r);
                                            ui.add_space(12.0);
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "Cairn Engine {}  ·  Studio Workspace",
                                                        env!("CARGO_PKG_VERSION")
                                                    ))
                                                    .strong()
                                                    .size(15.5)
                                                    .color(egui::Color32::WHITE),
                                                );
                                                ui.label(
                                                    egui::RichText::new(
                                                        "Modular Rust 3D/2D engine with PBR viewport & live inspector.",
                                                    )
                                                    .color(U_MUTED)
                                                    .size(12.0),
                                                );
                                                ui.add_space(5.0);
                                                ui.horizontal(|ui| {
                                                    for badge in ["Rust 2024", "wgpu 30", "MCP Ready"] {
                                                        egui::Frame::new()
                                                            .fill(egui::Color32::from_rgb(38, 52, 74))
                                                            .stroke(egui::Stroke::new(
                                                                1.0,
                                                                egui::Color32::from_rgb(66, 98, 142),
                                                            ))
                                                            .corner_radius(4.0)
                                                            .inner_margin(egui::Margin::symmetric(6, 2))
                                                            .show(ui, |ui| {
                                                                ui.label(
                                                                    egui::RichText::new(badge)
                                                                        .color(U_BLUE_BRIGHT)
                                                                        .size(10.5)
                                                                        .strong(),
                                                                );
                                                            });
                                                    }
                                                });
                                            });
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                egui::RichText::new(
                                                                    "Open Sandbox Editor",
                                                                )
                                                                .color(egui::Color32::WHITE)
                                                                .strong(),
                                                            )
                                                            .fill(U_BLUE),
                                                        )
                                                        .clicked()
                                                    {
                                                        open_sandbox_editor = true;
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(12.0);

                                // Starter Templates
                                ui.label(
                                    egui::RichText::new("STARTER TEMPLATES")
                                        .color(U_MUTED)
                                        .strong()
                                        .size(11.0),
                                );
                                ui.add_space(6.0);
                                ui.columns(2, |cols| {
                                    for (col_idx, (title, desc, preset_name, badge_color, tpl)) in [
                                        (
                                            "3D Cairn Demo",
                                            "Monoliths, studio grid & PBR sky.",
                                            "Cairn3DDemo",
                                            U_BLUE,
                                            cairn_core::ProjectTemplate::Cairn3DDemo,
                                        ),
                                        (
                                            "Empty 3D World",
                                            "Minimal clean 3D scene manifest.",
                                            "Empty3DWorld",
                                            egui::Color32::from_rgb(56, 118, 92),
                                            cairn_core::ProjectTemplate::Empty3DWorld,
                                        ),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    {
                                        egui::Frame::new()
                                            .fill(U_BG_CARD)
                                            .stroke(egui::Stroke::new(1.0, U_BORDER))
                                            .corner_radius(8.0)
                                            .inner_margin(egui::Margin::same(14))
                                            .show(&mut cols[col_idx], |ui| {
                                            ui.horizontal(|ui| {
                                                let (badge_rect, _) = ui.allocate_exact_size(
                                                    egui::vec2(8.0, 32.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().rect_filled(badge_rect, 3.0, badge_color);
                                                ui.vertical(|ui| {
                                                    ui.label(egui::RichText::new(title).strong().size(13.0));
                                                    ui.label(
                                                        egui::RichText::new(desc)
                                                            .color(U_MUTED)
                                                            .size(11.5),
                                                    );
                                                });
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new("Launch")
                                                                        .color(egui::Color32::WHITE),
                                                                )
                                                                .fill(U_BLUE),
                                                            )
                                                            .on_hover_text("Create project from template & open in Cairn Editor")
                                                            .clicked()
                                                        {
                                                            quick_create_template = Some((preset_name, tpl));
                                                        }
                                                        if ui.button("Use").clicked() {
                                                            state.new_project_name =
                                                                preset_name.to_string();
                                                            state.nav = HubNav::Create;
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    }
                                });
                                ui.add_space(12.0);
                                ui.label(
                                    egui::RichText::new("RECENT PROJECTS")
                                        .color(U_MUTED)
                                        .strong()
                                        .size(11.0),
                                );
                                ui.add_space(6.0);

                                let filter = state.search_query.to_lowercase();
                                if state.catalog.projects.is_empty() {
                                    egui::Frame::new()
                                        .fill(U_BG_CARD)
                                        .stroke(egui::Stroke::new(1.0, U_BORDER))
                                        .corner_radius(6.0)
                                        .inner_margin(egui::Margin::same(24))
                                        .show(ui, |ui| {
                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    egui::RichText::new("No projects yet")
                                                        .strong()
                                                        .size(15.0),
                                                );
                                                ui.add_space(4.0);
                                                ui.label(
                                                    egui::RichText::new(
                                                        "Create a new Cairn 3D project or add an existing project.cairn folder.",
                                                    )
                                                    .color(U_MUTED),
                                                );
                                                ui.add_space(12.0);
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new("Create First Project")
                                                                .color(egui::Color32::WHITE),
                                                        )
                                                        .fill(U_BLUE),
                                                    )
                                                    .clicked()
                                                {
                                                    state.nav = HubNav::Create;
                                                }
                                            });
                                        });
                                } else {
                                    egui::ScrollArea::vertical().show(ui, |ui| {
                                        for (idx, proj) in state.catalog.projects.iter().enumerate() {
                                            if !filter.is_empty()
                                                && !proj.name.to_lowercase().contains(&filter)
                                            {
                                                continue;
                                            }
                                            egui::Frame::new()
                                                .fill(U_BG_CARD)
                                                .stroke(egui::Stroke::new(1.0, U_BORDER))
                                                .corner_radius(6.0)
                                                .inner_margin(egui::Margin::same(14))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        let (badge_rect, _) = ui
                                                            .allocate_exact_size(
                                                                egui::vec2(38.0, 38.0),
                                                                egui::Sense::hover(),
                                                            );
                                                        ui.painter().rect_filled(
                                                            badge_rect,
                                                            6.0,
                                                            U_BLUE,
                                                        );
                                                        ui.painter().text(
                                                            badge_rect.center(),
                                                            egui::Align2::CENTER_CENTER,
                                                            project_initials(&proj.name),
                                                            egui::FontId::proportional(14.0),
                                                            egui::Color32::WHITE,
                                                        );
                                                        ui.add_space(8.0);
                                                        ui.vertical(|ui| {
                                                            ui.label(
                                                                egui::RichText::new(&proj.name)
                                                                    .strong()
                                                                    .size(14.5),
                                                            );
                                                            ui.label(
                                                                egui::RichText::new(
                                                                    proj.path.display().to_string(),
                                                                )
                                                                .color(U_MUTED)
                                                                .size(11.5),
                                                            );
                                                            ui.label(
                                                                egui::RichText::new(format!(
                                                                    "Engine v{}",
                                                                    proj.engine_version
                                                                ))
                                                                .color(U_BLUE_BRIGHT)
                                                                .size(11.0),
                                                            );
                                                        });
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if ui.button("Remove").clicked() {
                                                                    remove_idx = Some(idx);
                                                                }
                                                                if ui.button("Run App").clicked() {
                                                                    run_app = Some(proj.path.clone());
                                                                }
                                                                if ui
                                                                    .add(
                                                                        egui::Button::new(
                                                                            egui::RichText::new(
                                                                                "Open in Editor",
                                                                            )
                                                                            .color(egui::Color32::WHITE),
                                                                        )
                                                                        .fill(U_BLUE),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    open_in_editor =
                                                                        Some(proj.path.clone());
                                                                }
                                                            },
                                                        );
                                                    });
                                                });
                                            ui.add_space(6.0);
                                        }
                                    });
                                }
                            }
                            HubNav::Create => {
                                ui.heading("Create or Add Project");
                                ui.add_space(12.0);
                                egui::Frame::new()
                                    .fill(U_BG_CARD)
                                    .stroke(egui::Stroke::new(1.0, U_BORDER))
                                    .corner_radius(6.0)
                                    .inner_margin(egui::Margin::same(16))
                                    .show(ui, |ui| {
                                        ui.label(egui::RichText::new("New 3D Project").strong());
                                        ui.add_space(6.0);
                                        ui.label("Project Name");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.new_project_name)
                                                .desired_width(420.0),
                                        );
                                        ui.add_space(4.0);
                                        ui.label("Location");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.new_project_parent)
                                                .desired_width(420.0),
                                        );
                                        ui.add_space(10.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Create Project")
                                                        .color(egui::Color32::WHITE)
                                                        .strong(),
                                                )
                                                .fill(U_BLUE),
                                            )
                                            .clicked()
                                        {
                                            create_clicked = true;
                                        }
                                    });

                                ui.add_space(14.0);
                                egui::Frame::new()
                                    .fill(U_BG_CARD)
                                    .stroke(egui::Stroke::new(1.0, U_BORDER))
                                    .corner_radius(6.0)
                                    .inner_margin(egui::Margin::same(16))
                                    .show(ui, |ui| {
                                        ui.label(egui::RichText::new("Open Existing Project").strong());
                                        ui.add_space(6.0);
                                        ui.label("Path to project folder or project.cairn");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut state.existing_project_path,
                                            )
                                            .desired_width(420.0),
                                        );
                                        ui.add_space(8.0);
                                        if ui.button("Add to Hub").clicked() {
                                            add_existing_clicked = true;
                                        }
                                    });
                            }
                            HubNav::Updates => {
                                ui.heading("Engine Updates");
                                ui.add_space(12.0);
                                egui::Frame::new()
                                    .fill(U_BG_CARD)
                                    .stroke(egui::Stroke::new(1.0, U_BORDER))
                                    .corner_radius(6.0)
                                    .inner_margin(egui::Margin::same(16))
                                    .show(ui, |ui| {
                                        ui.label(format!(
                                            "Installed Version: Cairn Engine v{}",
                                            env!("CARGO_PKG_VERSION")
                                        ));
                                        ui.add_space(6.0);
                                        ui.label("Update Manifest URL (GitHub Pages / Cloudflare R2)");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut state.update_manifest_url,
                                            )
                                            .desired_width(f32::INFINITY),
                                        );
                                        ui.add_space(10.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Check for Updates")
                                                        .color(egui::Color32::WHITE)
                                                        .strong(),
                                                )
                                                .fill(U_BLUE),
                                            )
                                            .clicked()
                                        {
                                            check_updates_clicked = true;
                                        }

                                        ui.add_space(12.0);
                                        ui.separator();
                                        ui.add_space(8.0);
                                        match &state.update_state {
                                            UpdateCheckUiState::Idle => {
                                                ui.label(
                                                    egui::RichText::new(
                                                        "Click 'Check for Updates' to query the release manifest.",
                                                    )
                                                    .color(U_MUTED),
                                                );
                                            }
                                            UpdateCheckUiState::Checking => {
                                                ui.horizontal(|ui| {
                                                    ui.spinner();
                                                    ui.label("Checking for updates...");
                                                });
                                            }
                                            UpdateCheckUiState::Result(Ok(
                                                UpdateStatus::UpToDate { current },
                                            )) => {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(107, 224, 143),
                                                    format!("You are up to date (v{current})."),
                                                );
                                            }
                                            UpdateCheckUiState::Result(Ok(
                                                UpdateStatus::UpdateAvailable {
                                                    latest,
                                                    notes,
                                                    download_url,
                                                    ..
                                                },
                                            )) => {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(240, 190, 80),
                                                    format!("New version available: v{latest}"),
                                                );
                                                ui.label(notes);
                                                ui.add_space(6.0);
                                                ui.hyperlink_to(
                                                    "Download Release Archive",
                                                    download_url,
                                                );
                                            }
                                            UpdateCheckUiState::Result(Err(err)) => {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(235, 105, 105),
                                                    format!("Update check failed: {err}"),
                                                );
                                            }
                                        }
                                    });
                                ui.add_space(12.0);
                                egui::Frame::new()
                                    .fill(U_BG_CARD)
                                    .stroke(egui::Stroke::new(1.0, U_BORDER))
                                    .corner_radius(6.0)
                                    .inner_margin(egui::Margin::same(16))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new("Installed Editor Versions")
                                                .strong()
                                                .size(13.0),
                                        );
                                        ui.add_space(6.0);
                                        if state.editor_registry.installs.is_empty() {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "No external installs registered — using workspace build v{}.",
                                                    env!("CARGO_PKG_VERSION")
                                                ))
                                                .color(U_MUTED),
                                            );
                                        } else {
                                            let default_ver =
                                                state.editor_registry.default_version.as_deref();
                                            for install in &state.editor_registry.installs {
                                                let is_default =
                                                    default_ver == Some(install.version.as_str());
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "v{}",
                                                            install.version
                                                        ))
                                                        .strong()
                                                        .color(U_BLUE_BRIGHT),
                                                    );
                                                    if is_default {
                                                        ui.label(
                                                            egui::RichText::new("[default]")
                                                                .color(egui::Color32::from_rgb(
                                                                    107, 224, 143,
                                                                ))
                                                                .size(11.0),
                                                        );
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(
                                                            install.path.display().to_string(),
                                                        )
                                                        .color(U_MUTED)
                                                        .size(11.0),
                                                    );
                                                });
                                            }
                                        }
                                    });
                            }
                        });
                });

                if check_updates_clicked {
                    state.trigger_update_check();
                }

                if create_clicked {
                    let name = state.new_project_name.trim().to_string();
                    if name.is_empty() {
                        state.status_message = "Project name cannot be empty.".to_string();
                    } else {
                        let project_dir =
                            PathBuf::from(state.new_project_parent.trim()).join(&name);
                        match ProjectManifest::create_project_dir(&project_dir, &name) {
                            Ok(_) => {
                                state.catalog.add_or_update(RecentProject {
                                    name: name.clone(),
                                    path: project_dir.clone(),
                                    engine_version: env!("CARGO_PKG_VERSION").to_string(),
                                });
                                let _ = state.catalog.save();
                                state.nav = HubNav::Projects;
                                state.status_message = format!(
                                    "Created project '{}' at {}",
                                    name,
                                    project_dir.display()
                                );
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
                                path: root,
                                engine_version: manifest.engine_version,
                            });
                            let _ = state.catalog.save();
                            state.nav = HubNav::Projects;
                            state.status_message = format!("Added '{}' to Hub.", manifest.name);
                        }
                        Err(err) => {
                            state.status_message = format!("Invalid project: {err:#}");
                        }
                    }
                }

                if let Some(idx) = remove_idx
                    && idx < state.catalog.projects.len()
                {
                    let removed = state.catalog.projects.remove(idx);
                    let _ = state.catalog.save();
                    state.status_message = format!("Removed '{}' from recent list.", removed.name);
                }

                if let Some((base_name, template)) = quick_create_template {
                    let parent = PathBuf::from(state.new_project_parent.trim());
                    let (name, project_dir) = unique_project_dir(&parent, base_name);
                    match ProjectManifest::create_project_dir_with_template(
                        &project_dir,
                        &name,
                        template,
                    ) {
                        Ok(_) => {
                            state.catalog.add_or_update(RecentProject {
                                name: name.clone(),
                                path: project_dir.clone(),
                                engine_version: env!("CARGO_PKG_VERSION").to_string(),
                            });
                            let _ = state.catalog.save();
                            match spawn_binary("cairn-editor", Some(&project_dir)) {
                                Ok(()) => {
                                    state.status_message = format!(
                                        "Created & opened '{name}' at {}",
                                        project_dir.display()
                                    );
                                }
                                Err(err) => {
                                    state.status_message =
                                        format!("Created '{name}', failed to launch Editor: {err}");
                                }
                            }
                        }
                        Err(err) => {
                            state.status_message = format!("Failed to create template: {err:#}");
                        }
                    }
                }

                if open_sandbox_editor {
                    match spawn_binary("cairn-editor", None) {
                        Ok(()) => {
                            state.status_message = "Opened Sandbox in Cairn Editor.".to_string();
                        }
                        Err(err) => {
                            state.status_message = format!("Failed to launch Cairn Editor: {err}");
                        }
                    }
                }

                if let Some(path) = open_in_editor {
                    match spawn_binary("cairn-editor", Some(&path)) {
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
                    match spawn_binary("cairn-app", Some(&path)) {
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
                            label: Some("Cairn Hub Screenshot Pass"),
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

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = parse_hub_cli_args_from(std::env::args().skip(1));

    if cli.list_json {
        let catalog = HubCatalog::load();
        println!("{}", serde_json::to_string_pretty(&catalog)?);
        return Ok(());
    }

    if let Some(remove_path) = cli.remove_path {
        let mut catalog = HubCatalog::load();
        let before = catalog.projects.len();
        catalog.projects.retain(|p| p.path != remove_path);
        let removed = before - catalog.projects.len();
        let _ = catalog.save();
        log::info!(
            "Removed {removed} catalog entry(ies) matching {}",
            remove_path.display()
        );
        return Ok(());
    }

    if let Some(create_dir) = cli.create_dir {
        let name = create_dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("CairnProject")
            .to_string();
        let manifest_path =
            ProjectManifest::create_project_dir_with_template(&create_dir, &name, cli.template)?;
        let mut catalog = HubCatalog::load();
        catalog.add_or_update(RecentProject {
            name: name.clone(),
            path: create_dir.clone(),
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
        });
        let _ = catalog.save();
        log::info!(
            "Created Cairn project '{}' at {}",
            name,
            manifest_path.display()
        );
        return Ok(());
    }

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnHubApp {
        screenshot_arg: cli.screenshot,
        state: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{parse_hub_cli_args_from, unique_project_dir};
    use cairn_core::ProjectTemplate;
    use std::path::PathBuf;

    #[test]
    fn cli_parses_create_template_and_screenshot() {
        let args = parse_hub_cli_args_from([
            "--create".to_string(),
            "/tmp/MyGame".to_string(),
            "--remove=/tmp/OldGame".to_string(),
            "--template=empty".to_string(),
            "--list".to_string(),
            "--screenshot=/tmp/hub.png".to_string(),
        ]);
        assert_eq!(args.create_dir, Some(PathBuf::from("/tmp/MyGame")));
        assert_eq!(args.remove_path, Some(PathBuf::from("/tmp/OldGame")));
        assert_eq!(args.template, ProjectTemplate::Empty3DWorld);
        assert!(args.list_json);
        assert_eq!(args.screenshot, Some(PathBuf::from("/tmp/hub.png")));
    }

    #[test]
    fn unique_project_dir_appends_suffix_when_exists() {
        let base = std::env::temp_dir().join("cairn_hub_unique_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Demo")).unwrap();

        let (name, path) = unique_project_dir(&base, "Demo");
        assert_eq!(name, "Demo-2");
        assert_eq!(path, base.join("Demo-2"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
