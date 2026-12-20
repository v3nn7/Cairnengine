#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_out;
#[allow(dead_code)]
mod prefs_audio;
#[allow(dead_code)]
mod prefs_general;
#[allow(dead_code)]
mod prefs_graphics;
#[allow(dead_code)]
mod prefs_input;
#[allow(dead_code)]
mod prefs_physics;
#[allow(dead_code)]
mod prefs_scripting;
#[allow(dead_code)]
mod prefs_store;
mod script_runtime;

const CAIRN_SDK_SRC: &str = include_str!("../../cairn-sdk/src/lib.rs");

use anyhow::Result;
use cairn_base::{JobSystem, Time};
use cairn_components::comp_checkpoint::{CheckpointComponent, SpawnTransform};
use cairn_components::comp_health::HealthComponent;
use cairn_components::comp_spawner::{SpawnEntry, SpawnWave, SpawnerComponent};
use cairn_components::comp_trigger::{TriggerShape, TriggerVolumeComponent};
use cairn_dynamics::PhysicsWorld;
use cairn_scene::{
    AudioSourceComponent, BoxColliderComponent, CameraComponent, CameraInput, FlyCamera,
    LightComponent, PlayEvent, PlayInput, PlaySession, RigidbodyComponent, Scene, ScriptComponent,
    Timeline,
};
use cairn_sound::audio_mixer::{AttenuationParams, AudioBus, MixerListener, VoiceParams};
use cairn_sound::{decode_wav, resample_mono};
use cairn_tools::{CarinProjectBundle, CepakArchive, Profiler, ProjectManifest};

use cairn_render::{
    GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba,
};
use glam::{Vec2 as GVec2, Vec3};
use rimgui::engine::image_widgets::image;
use rimgui::{
    Col, Cond, Context, InputTextFlags, MouseButton as ImMouseButton, Rect, StyleVar, Vec2, Vec4,
    WindowFlags, begin_menu, begin_menu_bar, begin_tab_bar, begin_tab_item, button, checkbox,
    collapsing_header_closable, collapsing_header_ex, color_edit3, drag_float, drag_float3,
    end_menu, end_menu_bar, end_tab_bar, end_tab_item, im_col32, input_text_hint,
    input_text_multiline, menu_item, plot_lines, selectable, separator, slider_float, small_button,
    text, text_colored, text_disabled,
};
use rimgui_ttf::{FontRequest, POLISH_CHARS, build_multi_font_atlas};
use rimgui_wgpu::Renderer as ImRenderer;
use rimgui_winit::WinitPlatform;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

const TEX_ID_FONTS: u64 = 1;
const TEX_ID_VIEWPORT: u64 = 3;

const U_BG_PANEL: Vec4 = Vec4::new(0.220, 0.220, 0.220, 1.0); // #383838 Unity panel
const U_BG_BAR: Vec4 = Vec4::new(0.157, 0.157, 0.157, 1.0); // #282828 Unity bar
const U_BG_INPUT: Vec4 = Vec4::new(0.141, 0.141, 0.141, 1.0); // #242424 Unity input
const U_BG_WIDGET: Vec4 = Vec4::new(0.294, 0.294, 0.294, 1.0); // #4B4B4B Unity button
const U_BG_HOVER: Vec4 = Vec4::new(0.357, 0.357, 0.357, 1.0); // #5B5B5B hover
const U_BLUE: Vec4 = Vec4::new(0.173, 0.365, 0.529, 1.0); // #2C5D87 Unity selection blue
const U_BLUE_BRIGHT: Vec4 = Vec4::new(0.294, 0.541, 0.784, 1.0); // #4B8AC8 accent
const U_BORDER: Vec4 = Vec4::new(0.118, 0.118, 0.118, 1.0); // #1E1E1E crisp dark border
const U_TEXT: Vec4 = Vec4::new(0.863, 0.863, 0.863, 1.0); // #DCDCDC light gray text
const U_MUTED: Vec4 = Vec4::new(0.600, 0.600, 0.600, 1.0); // #999999 muted gray

const C_MUTED: u32 = im_col32(153, 153, 153, 255);
const C_GREEN_OK: u32 = im_col32(107, 212, 140, 255);
const C_WARN: u32 = im_col32(238, 190, 92, 255);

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

#[derive(Debug, Clone)]
struct CollabPeerCamera {
    name: String,
    position: Vec3,
    yaw_rad: f32,
    pitch_rad: f32,
    color: [u8; 3],
}

fn draw_camera_billboard_icon(dl: &mut rimgui::DrawList, c: Vec2, col: u32, selected: bool) {
    if selected {
        dl.add_circle_filled(c, 15.0, im_col32(255, 166, 52, 70));
    }
    let shadow = im_col32(18, 18, 18, 220);
    // Body
    dl.add_rect_filled_ex(
        Vec2::new(c.x - 10.0, c.y - 6.0),
        Vec2::new(c.x + 4.0, c.y + 6.0),
        shadow,
        3.0,
        rimgui::DrawFlags::NONE,
    );
    dl.add_rect_filled_ex(
        Vec2::new(c.x - 9.0, c.y - 5.0),
        Vec2::new(c.x + 3.0, c.y + 5.0),
        col,
        2.5,
        rimgui::DrawFlags::NONE,
    );
    // Lens cone (right side)
    dl.add_line(
        Vec2::new(c.x + 3.0, c.y - 2.5),
        Vec2::new(c.x + 10.0, c.y - 6.0),
        col,
        2.2,
    );
    dl.add_line(
        Vec2::new(c.x + 3.0, c.y + 2.5),
        Vec2::new(c.x + 10.0, c.y + 6.0),
        col,
        2.2,
    );
    dl.add_line(
        Vec2::new(c.x + 10.0, c.y - 6.0),
        Vec2::new(c.x + 10.0, c.y + 6.0),
        col,
        2.2,
    );
    // Small top dot
    dl.add_circle_filled(
        Vec2::new(c.x - 4.0, c.y - 1.5),
        2.0,
        im_col32(28, 32, 38, 220),
    );
}

fn draw_light_billboard_icon(dl: &mut rimgui::DrawList, c: Vec2, col: u32, selected: bool) {
    if selected {
        dl.add_circle_filled(c, 15.0, im_col32(255, 166, 52, 70));
    }
    dl.add_circle_filled(c, 6.2, im_col32(22, 22, 22, 190));
    dl.add_circle_filled(c, 5.0, col);
    for i in 0..8 {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4;
        let p0 = Vec2::new(c.x + a.cos() * 7.2, c.y + a.sin() * 7.2);
        let p1 = Vec2::new(c.x + a.cos() * 11.2, c.y + a.sin() * 11.2);
        dl.add_line(p0, p1, col, 1.8);
    }
}

fn draw_audio_billboard_icon(dl: &mut rimgui::DrawList, c: Vec2, col: u32, selected: bool) {
    if selected {
        dl.add_circle_filled(c, 15.0, im_col32(255, 166, 52, 70));
    }
    dl.add_rect_filled_ex(
        Vec2::new(c.x - 8.0, c.y - 4.0),
        Vec2::new(c.x - 2.0, c.y + 4.0),
        col,
        1.5,
        rimgui::DrawFlags::NONE,
    );
    dl.add_line(
        Vec2::new(c.x - 2.0, c.y - 4.0),
        Vec2::new(c.x + 3.0, c.y - 8.0),
        col,
        2.0,
    );
    dl.add_line(
        Vec2::new(c.x - 2.0, c.y + 4.0),
        Vec2::new(c.x + 3.0, c.y + 8.0),
        col,
        2.0,
    );
    dl.add_line(
        Vec2::new(c.x + 3.0, c.y - 8.0),
        Vec2::new(c.x + 3.0, c.y + 8.0),
        col,
        2.0,
    );
    // Sound wave arcs
    dl.add_line(
        Vec2::new(c.x + 6.5, c.y - 3.5),
        Vec2::new(c.x + 7.5, c.y),
        col,
        1.5,
    );
    dl.add_line(
        Vec2::new(c.x + 7.5, c.y),
        Vec2::new(c.x + 6.5, c.y + 3.5),
        col,
        1.5,
    );
    dl.add_line(
        Vec2::new(c.x + 9.5, c.y - 6.0),
        Vec2::new(c.x + 11.2, c.y),
        col,
        1.4,
    );
    dl.add_line(
        Vec2::new(c.x + 11.2, c.y),
        Vec2::new(c.x + 9.5, c.y + 6.0),
        col,
        1.4,
    );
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
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DockPanel {
    Hierarchy,
    Viewport,
    Inspector,
    Project,
}

struct LoadedProject {
    root_dir: PathBuf,
    scene_path: PathBuf,
}

#[derive(Default)]
struct EditorCliArgs {
    project: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    collab_addr: Option<String>,
    collab_room: Option<String>,
    collab_name: Option<String>,
}

fn parse_cli_args() -> EditorCliArgs {
    let mut out = EditorCliArgs::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--project" {
            out.project = args.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--project=") {
            out.project = Some(PathBuf::from(rest));
        } else if arg == "--screenshot" {
            out.screenshot = args.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--screenshot=") {
            out.screenshot = Some(PathBuf::from(rest));
        } else if arg == "--collab" {
            out.collab_addr = args.next();
        } else if let Some(rest) = arg.strip_prefix("--collab=") {
            out.collab_addr = Some(rest.to_string());
        } else if arg == "--collab-room" {
            out.collab_room = args.next();
        } else if let Some(rest) = arg.strip_prefix("--collab-room=") {
            out.collab_room = Some(rest.to_string());
        } else if arg == "--collab-name" {
            out.collab_name = args.next();
        } else if let Some(rest) = arg.strip_prefix("--collab-name=") {
            out.collab_name = Some(rest.to_string());
        }
    }
    out
}

fn configure_theme(ctx: &mut Context) {
    let s = &mut ctx.style;
    s.window_rounding = 0.0;
    s.frame_rounding = 4.0;
    s.grab_rounding = 3.0;
    s.tab_rounding = 3.0;
    s.window_padding = Vec2::new(8.0, 6.0);
    s.frame_padding = Vec2::new(7.0, 4.0);
    s.item_spacing = Vec2::new(6.0, 5.0);
    s.window_border_size = 1.0;

    s.colors[Col::WindowBg as usize] = U_BG_PANEL;
    s.colors[Col::ChildBg as usize] = U_BG_BAR;
    s.colors[Col::PopupBg as usize] = U_BG_PANEL;
    s.colors[Col::Border as usize] = U_BORDER;
    s.colors[Col::FrameBg as usize] = U_BG_INPUT;
    s.colors[Col::FrameBgHovered as usize] = U_BG_WIDGET;
    s.colors[Col::FrameBgActive as usize] = U_BG_HOVER;
    s.colors[Col::TitleBg as usize] = U_BG_BAR;
    s.colors[Col::TitleBgActive as usize] = U_BG_BAR;
    s.colors[Col::MenuBarBg as usize] = U_BG_BAR;
    s.colors[Col::Button as usize] = U_BG_WIDGET;
    s.colors[Col::ButtonHovered as usize] = U_BG_HOVER;
    s.colors[Col::ButtonActive as usize] = U_BLUE;
    s.colors[Col::Header as usize] = Vec4::new(0.173, 0.365, 0.529, 1.0);
    s.colors[Col::HeaderHovered as usize] = U_BG_HOVER;
    s.colors[Col::HeaderActive as usize] = U_BLUE;
    s.colors[Col::Tab as usize] = U_BG_BAR;
    s.colors[Col::TabHovered as usize] = U_BG_HOVER;
    s.colors[Col::TabSelected as usize] = U_BG_PANEL;
    s.colors[Col::SliderGrab as usize] = U_BLUE_BRIGHT;
    s.colors[Col::SliderGrabActive as usize] = U_BLUE;
    s.colors[Col::CheckMark as usize] = U_BLUE_BRIGHT;
    s.colors[Col::Text as usize] = U_TEXT;
    s.colors[Col::TextDisabled as usize] = U_MUTED;
    s.colors[Col::Separator as usize] = U_BORDER;
}

fn load_editor_font(ctx: &mut Context, renderer: &mut ImRenderer, gpu: &GpuContext) {
    let bytes = include_bytes!("../../../assets/Inter-Medium.ttf");
    let reqs = [FontRequest {
        name: "inter_14",
        bytes,
        px_size: 14.0,
        extra_chars: POLISH_CHARS,
    }];
    if let Some(multi) = build_multi_font_atlas(TEX_ID_FONTS, &reqs)
        && let Some(font) = multi.fonts.into_iter().next()
    {
        ctx.fonts = font;
        renderer.register_texture_rgba8_filtered(
            &gpu.device,
            &gpu.queue,
            TEX_ID_FONTS,
            multi.texture.width,
            multi.texture.height,
            &multi.texture.rgba8,
            true,
        );
    }
}

fn build_hierarchy_rows(
    scene: &Scene,
    collapsed: &HashSet<u64>,
    filter: &str,
) -> Vec<(u64, usize, bool)> {
    let filter_l = filter.trim().to_lowercase();
    let mut rows = Vec::new();
    let ids: HashSet<u64> = scene.entities.iter().map(|e| e.id).collect();
    fn visit(
        scene: &Scene,
        parent_id: Option<u64>,
        depth: usize,
        collapsed: &HashSet<u64>,
        filter_l: &str,
        rows: &mut Vec<(u64, usize, bool)>,
    ) {
        for ent in scene.entities.iter().filter(|e| e.parent_id == parent_id) {
            let has_children = scene.entities.iter().any(|c| c.parent_id == Some(ent.id));
            if filter_l.is_empty() || ent.name.to_lowercase().contains(filter_l) {
                rows.push((ent.id, depth, has_children));
            }
            if has_children && (!collapsed.contains(&ent.id) || !filter_l.is_empty()) {
                visit(scene, Some(ent.id), depth + 1, collapsed, filter_l, rows);
            }
        }
    }
    for ent in &scene.entities {
        let orphan = ent.parent_id.is_none_or(|pid| !ids.contains(&pid));
        if orphan {
            let has_children = scene.entities.iter().any(|c| c.parent_id == Some(ent.id));
            if filter_l.is_empty() || ent.name.to_lowercase().contains(&filter_l) {
                rows.push((ent.id, 0, has_children));
            }
            if has_children && (!collapsed.contains(&ent.id) || !filter_l.is_empty()) {
                visit(scene, Some(ent.id), 1, collapsed, &filter_l, &mut rows);
            }
        }
    }
    rows
}

fn list_asset_entries(dir: &Path) -> Vec<(u8, String)> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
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

fn classify_asset_kind(name: &str, is_dir: bool) -> u8 {
    if is_dir {
        return 0;
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".glb") || lower.ends_with(".gltf") {
        5
    } else if lower.ends_with(".wav") {
        6
    } else if lower.ends_with(".cairn") || lower.ends_with(".json") || lower.ends_with(".obj") {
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

fn resolve_project_path(project: Option<&LoadedProject>, raw: &str) -> PathBuf {
    let path = PathBuf::from(raw.trim());
    if path.is_absolute() {
        path
    } else if let Some(project) = project {
        project.root_dir.join(path)
    } else {
        path
    }
}

fn asset_stem_name(name: &str) -> String {
    let clean = name.trim_end_matches('/');
    Path::new(clean)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(clean)
        .to_string()
}

struct EditorState {
    gpu: GpuContext,
    window: Arc<Window>,
    scene_renderer: SceneRenderer,
    offscreen: OffscreenTarget,
    im_renderer: ImRenderer,
    im_platform: WinitPlatform,
    im_ctx: Context,
    viewport_size_px: [u32; 2],
    viewport_hovered: bool,
    camera: FlyCamera,
    scene: Scene,
    project: Option<LoadedProject>,
    selected_entity_id: Option<u64>,
    collapsed_entities: HashSet<u64>,
    hierarchy_filter: String,
    asset_filter: String,
    split_left_frac: f32,
    split_right_frac: f32,
    split_bottom_frac: f32,
    active_splitter: Option<u8>,
    panel_slots: [DockPanel; 4],
    dragging_panel_slot: Option<usize>,
    reset_layout: bool,
    component_search: String,
    add_comp_popup_pos: Vec2,
    add_comp_popup_open: bool,
    dragging_asset: Option<(u8, String)>,
    #[allow(dead_code)]
    collab_peers: Vec<CollabPeerCamera>,
    active_tool: TransformTool,
    active_gizmo_axis: Option<usize>,
    gizmo_last_mouse: Vec2,
    is_playing: bool,
    is_paused: bool,
    play_scene_backup: Option<Scene>,
    play_camera_backup: Option<FlyCamera>,
    play_session: Option<PlaySession>,
    play_hp_text: String,
    play_voices: Vec<(u64, u64)>,
    audio: audio_out::AudioOutput,
    #[allow(dead_code)]
    play_velocity_y: f32,
    #[allow(dead_code)]
    play_grounded: bool,
    #[allow(dead_code)]
    grid_snap: bool,
    shading_mode: ShadingMode,
    center_tab: CenterTab,
    sun_azimuth_deg: f32,
    sun_elevation_deg: f32,
    undo_stack: Vec<Scene>,
    redo_stack: Vec<Scene>,
    dirty: bool,
    console: Vec<ConsoleEntry>,
    frame_times: Vec<f32>,
    time: Time,
    physics: PhysicsWorld,
    profiler: Profiler,
    timeline: Timeline,
    pressed_keys: HashSet<KeyCode>,
    modifiers: ModifiersState,
    right_mouse_down: bool,
    mouse_delta: GVec2,
    screenshot_path: Option<PathBuf>,
    screenshot_frames: u32,
    script_editor_path: String,
    script_editor_buffer: String,
    script_build_status: String,
    export_passphrase: String,
    job_system: JobSystem,
    worker_threads: usize,
    script_build_rx: Option<mpsc::Receiver<(LogLevel, String, String)>>,
    export_rx: Option<mpsc::Receiver<(LogLevel, String)>>,
    is_compiling_script: bool,
    is_exporting_game: bool,
    play_scripts: Vec<script_runtime::LoadedScriptInstance>,
    play_elapsed: f32,
    prefs_open: bool,
    prefs_search: String,
    prefs_index: prefs_store::PreferencesIndex,
    prefs_general: prefs_general::GeneralPrefs,
    prefs_graphics: prefs_graphics::GraphicsPrefs,
    prefs_input: prefs_input::InputPrefs,
    prefs_physics: prefs_physics::PhysicsPrefs,
    prefs_audio: prefs_audio::AudioPrefs,
    prefs_scripting: prefs_scripting::ScriptingPrefs,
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

    fn default_rust_script_template() -> String {
        r#"// Cairn Engine Rust Script (SDK C-ABI hot-reloadable cdylib)
// Build with `Build .dll` in the Code tab — cairn-sdk is linked automatically!
use cairn_sdk::prelude::*;

#[unsafe(no_mangle)]
pub extern "C" fn cairn_script_abi_version() -> u32 {
    CAIRN_SCRIPT_ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn cairn_on_start(entity_id: u64) {
    let _ = entity_id;
    // Called once when Play Mode starts
}

#[unsafe(no_mangle)]
pub extern "C" fn cairn_on_update(ctx: ScriptTickContext) -> ScriptTransformDelta {
    let mut delta = ScriptTransformDelta::default();
    // Example: gently spin on Y and bob up & down
    delta
        .rotate_deg(Vec3::new(0.0, ctx.dt * 45.0, 0.0))
        .bob_y(ctx.elapsed, ctx.dt, 2.0, 0.15);
    delta
}
"#
        .to_string()
    }

    fn project_root(&self) -> PathBuf {
        self.project
            .as_ref()
            .map(|p| p.root_dir.clone())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn new_rust_script(&mut self) {
        let root = self.project_root();
        let scripts_dir = root.join("scripts");
        let _ = std::fs::create_dir_all(&scripts_dir);
        let mut idx = 1usize;
        let rel = loop {
            let candidate = format!("scripts/Script{idx}.rs");
            if !root.join(&candidate).exists() {
                break candidate;
            }
            idx += 1;
        };
        let template = Self::default_rust_script_template();
        if let Err(err) = std::fs::write(root.join(&rel), &template) {
            self.log(LogLevel::Warn, format!("Failed to create {rel}: {err}"));
            return;
        }
        self.script_editor_path = rel.clone();
        self.script_editor_buffer = template;
        self.script_build_status = "Created".to_string();
        self.log(LogLevel::Ok, format!("Created Rust script '{rel}'."));
    }

    fn load_rust_script(&mut self, name_or_rel: &str) {
        let root = self.project_root();
        let rel = if name_or_rel.contains('/') || name_or_rel.contains('\\') {
            name_or_rel.replace('\\', "/")
        } else {
            let direct = root.join(name_or_rel);
            if direct.exists() {
                name_or_rel.to_string()
            } else {
                format!("scripts/{name_or_rel}")
            }
        };
        let full = root.join(&rel);
        if let Ok(content) = std::fs::read_to_string(&full) {
            self.script_editor_path = rel.clone();
            self.script_editor_buffer = content;
            self.script_build_status = "Loaded".to_string();
            self.log(
                LogLevel::Info,
                format!("Loaded script '{rel}' into Code tab."),
            );
        } else {
            self.script_editor_path = rel.clone();
            if self.script_editor_buffer.is_empty() {
                self.script_editor_buffer = Self::default_rust_script_template();
            }
            self.script_build_status = "Unsaved".to_string();
        }
    }

    fn save_rust_script(&mut self) {
        if self.script_editor_path.trim().is_empty() {
            self.script_editor_path = "scripts/PlayerController.rs".to_string();
        }
        let full = self.project_root().join(&self.script_editor_path);
        if let Some(parent) = full.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&full, &self.script_editor_buffer) {
            Ok(()) => {
                self.script_build_status = "Saved".to_string();
                let p = self.script_editor_path.clone();
                self.log(LogLevel::Ok, format!("Saved script '{p}'."));
            }
            Err(err) => {
                self.script_build_status = "Save error".to_string();
                self.log(LogLevel::Warn, format!("Failed to save script: {err}"));
            }
        }
    }

    fn compile_rust_script(&mut self) {
        if self.is_compiling_script {
            return;
        }
        self.save_rust_script();
        let root = self.project_root();
        let src = root.join(&self.script_editor_path);
        let out_dir = root.join("scripts").join("out");
        let stem = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("cairn_script")
            .to_string();
        let ext = if cfg!(windows) {
            "dll"
        } else if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        };
        let out_file = out_dir.join(format!("{stem}.{ext}"));
        let (tx, rx) = mpsc::channel();
        self.script_build_rx = Some(rx);
        self.is_compiling_script = true;
        self.script_build_status = "Building...".to_string();
        self.log(
            LogLevel::Info,
            format!("Compiling Rust script '{stem}' in background..."),
        );
        self.job_system.submit(move || {
            let rlib_path = match script_runtime::ensure_cairn_sdk_rlib(&out_dir, CAIRN_SDK_SRC) {
                Ok(p) => p,
                Err(err) => {
                    let _ = tx.send((LogLevel::Warn, "SDK error".to_string(), err));
                    return;
                }
            };
            let mut cmd = std::process::Command::new("rustc");
            cmd.arg("--edition=2024")
                .arg("--crate-type=cdylib")
                .arg("-O")
                .arg("--extern")
                .arg(format!("cairn_sdk={}", rlib_path.display()))
                .arg(&src)
                .arg("-o")
                .arg(&out_file);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            let result = match cmd.output() {
                Ok(res) if res.status.success() => (
                    LogLevel::Ok,
                    format!("OK -> {stem}.{ext}"),
                    format!(
                        "Compiled Rust script (with cairn-sdk) -> {}",
                        out_file.display()
                    ),
                ),
                Ok(res) => {
                    let stderr = String::from_utf8_lossy(&res.stderr);
                    (
                        LogLevel::Warn,
                        "Compile error".to_string(),
                        format!("rustc error:\n{}", stderr.trim()),
                    )
                }
                Err(err) => (
                    LogLevel::Warn,
                    "rustc missing".to_string(),
                    format!("Failed to run rustc: {err}"),
                ),
            };
            let _ = tx.send(result);
        });
    }

    fn export_game_bundle(&mut self) {
        if self.is_exporting_game {
            return;
        }
        let root = self.project_root();
        let export_dir = root.join("export");
        let pass = if self.export_passphrase.trim().is_empty() {
            "cairn-export-key".to_string()
        } else {
            self.export_passphrase.clone()
        };
        let project_name = self
            .project
            .as_ref()
            .and_then(|p| p.root_dir.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("CairnGame")
            .to_string();
        let scene = self.scene.clone();
        let script_editor_path = self.script_editor_path.clone();
        let script_editor_buffer = self.script_editor_buffer.clone();

        let (tx, rx) = mpsc::channel();
        self.export_rx = Some(rx);
        self.is_exporting_game = true;
        self.log(
            LogLevel::Info,
            "Exporting game bundle (.cepak + .carin) in background...",
        );

        self.job_system.submit(move || {
            let mut pak = CepakArchive::new();
            for dir_name in ["textures", "shaders", "assets", "materials"] {
                let dir = root.join(dir_name);
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.is_file()
                            && let Ok(bytes) = std::fs::read(&path)
                        {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("asset");
                            pak.insert(format!("{dir_name}/{name}"), bytes);
                        }
                    }
                }
            }
            // Always include the current active script buffer/metadata if archive is empty
            if pak.assets.is_empty() {
                pak.insert(
                    "shaders/default.wgsl",
                    b"// Cairn default shader bundle entry\n".to_vec(),
                );
            }

            let mut bundle = CarinProjectBundle {
                project_name,
                engine_version: env!("CARGO_PKG_VERSION").to_string(),
                asset_pak: "game_assets.cepak".to_string(),
                ..Default::default()
            };
            match serde_json::to_string_pretty(&scene) {
                Ok(json) => {
                    bundle.scenes.insert(scene.name.clone(), json);
                }
                Err(err) => {
                    let _ = tx.send((LogLevel::Warn, format!("Scene serialize failed: {err}")));
                    return;
                }
            }
            let scripts_dir = root.join("scripts");
            if let Ok(entries) = std::fs::read_dir(&scripts_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("rs")
                        && let Ok(code) = std::fs::read_to_string(&path)
                    {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("script.rs");
                        bundle.scripts.insert(format!("scripts/{name}"), code);
                    }
                }
            }
            if !script_editor_buffer.is_empty() && !script_editor_path.is_empty() {
                bundle
                    .scripts
                    .insert(script_editor_path, script_editor_buffer);
            }

            let pak_path = export_dir.join("game_assets.cepak");
            let proj_path = export_dir.join("game_project.carin");
            let result = match (
                pak.save_encrypted(&pak_path, &pass),
                bundle.save_encrypted(&proj_path, &pass),
            ) {
                (Ok(pak_bytes), Ok(proj_bytes)) => (
                    LogLevel::Ok,
                    format!(
                        "Exported double-AEAD (XChaCha20-Poly1305 + Miasma1024): {} ({pak_bytes} B) + {} ({proj_bytes} B)",
                        pak_path.display(),
                        proj_path.display()
                    ),
                ),
                (Err(e), _) | (_, Err(e)) => (LogLevel::Warn, format!("Export failed: {e}")),
            };
            let _ = tx.send(result);
        });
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
            self.log(LogLevel::Info, "Undo.");
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.scene.clone());
            self.scene = next;
            self.dirty = true;
            self.log(LogLevel::Info, "Redo.");
        }
    }

    fn load_play_scripts(&mut self) {
        self.play_scripts.clear();
        self.play_elapsed = 0.0;
        let out_dir = self.project_root().join("scripts").join("out");
        let targets: Vec<(u64, String)> = self
            .scene
            .entities
            .iter()
            .filter_map(|e| {
                let s = e.script.as_ref()?;
                if s.enabled && !s.name.trim().is_empty() {
                    Some((e.id, s.name.trim().to_string()))
                } else {
                    None
                }
            })
            .collect();
        let mut loaded = Vec::new();
        let mut warnings = Vec::new();
        for (entity_id, script_name) in targets {
            let dll = out_dir.join(format!("{script_name}.dll"));
            if !dll.is_file() {
                continue;
            }
            match script_runtime::LoadedScriptInstance::load(entity_id, script_name.clone(), &dll) {
                Ok(inst) => {
                    inst.call_start();
                    loaded.push(inst);
                }
                Err(err) => warnings.push(err),
            }
        }
        let count = loaded.len();
        self.play_scripts = loaded;
        for w in warnings {
            self.log(LogLevel::Warn, w);
        }
        if count > 0 {
            self.log(
                LogLevel::Ok,
                format!("Loaded {count} native Rust script(s)."),
            );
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
        self.play_session = Some(PlaySession::begin(&self.scene));
        self.play_hp_text.clear();
        self.start_play_audio();
        self.load_play_scripts();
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
            let name = ent.name.clone();
            self.log(
                LogLevel::Ok,
                format!("Entered Play Mode via '{name}' (WASD, Space jump, RMB look, Esc stop)."),
            );
        } else {
            self.camera.position.y = 1.7;
            self.camera.is_2d = false;
            self.log(LogLevel::Ok, "Entered Play Mode (grounded FPS).");
        }
    }

    fn start_play_audio(&mut self) {
        self.stop_play_audio();
        let sample_rate = self
            .audio
            .mixer
            .lock()
            .map(|mix| mix.sample_rate())
            .unwrap_or(48_000);
        let specs: Vec<(u64, String, f32, bool)> = self
            .scene
            .entities
            .iter()
            .filter_map(|ent| {
                let source = ent.audio_source.as_ref()?;
                if !source.play_on_awake || source.clip.trim().is_empty() {
                    return None;
                }
                Some((ent.id, source.clip.clone(), source.volume, source.looping))
            })
            .collect();
        let mut started = Vec::new();
        let mut warnings = Vec::new();
        for (entity_id, clip_path, volume, looping) in specs {
            let path = resolve_project_path(self.project.as_ref(), &clip_path);
            let clip = match std::fs::read(&path).and_then(|bytes| {
                decode_wav(&bytes).map_err(|err| std::io::Error::other(err.to_string()))
            }) {
                Ok(clip) => clip,
                Err(err) => {
                    warnings.push(format!("Audio clip '{}' failed: {err}", path.display()));
                    continue;
                }
            };
            let samples = resample_mono(&clip.samples, clip.sample_rate, sample_rate);
            if samples.is_empty() {
                continue;
            }
            let position = self.scene.world_position(entity_id);
            let params = VoiceParams {
                bus: AudioBus::Sfx,
                gain: volume.clamp(0.0, 4.0),
                pan: 0.0,
                reverb_send: 0.0,
                looping,
                position: Some(position),
                attenuation: AttenuationParams::default(),
            };
            if let Ok(mut mix) = self.audio.mixer.lock() {
                let voice = mix.play_voice(samples, params);
                started.push((entity_id, voice));
            }
        }
        let started_count = started.len();
        self.play_voices = started;
        for warning in warnings {
            self.log(LogLevel::Warn, warning);
        }
        if started_count > 0 {
            self.log(
                LogLevel::Ok,
                format!("Started {started_count} audio source(s)."),
            );
        }
    }

    fn stop_play_audio(&mut self) {
        self.play_voices.clear();
        if let Ok(mut mix) = self.audio.mixer.lock() {
            mix.stop_all_voices();
        }
    }

    fn exit_play_mode(&mut self) {
        if !self.is_playing {
            return;
        }
        self.is_playing = false;
        self.is_paused = false;
        self.play_session = None;
        self.play_hp_text.clear();
        self.stop_play_audio();
        self.play_scripts.clear();
        self.play_elapsed = 0.0;
        if let Some(scene_bak) = self.play_scene_backup.take() {
            self.scene = scene_bak;
        }
        if let Some(cam_bak) = self.play_camera_backup.take() {
            self.camera = cam_bak;
        }
        self.center_tab = CenterTab::Scene;
        self.log(LogLevel::Info, "Stopped Play Mode (scene restored).");
    }

    fn save_scene(&mut self) {
        let path = self
            .project
            .as_ref()
            .map(|p| p.scene_path.clone())
            .unwrap_or_else(|| PathBuf::from("MainScene.cairn"));
        match self.scene.save(&path) {
            Ok(()) => {
                self.dirty = false;
                self.log(LogLevel::Ok, format!("Saved scene to {}", path.display()));
            }
            Err(err) => self.log(LogLevel::Warn, format!("Save failed: {err:#}")),
        }
    }

    fn duplicate_selected(&mut self) {
        if let Some(sel_id) = self.selected_entity_id {
            self.push_undo();
            if let Some(new_id) = self.scene.duplicate_entity(sel_id) {
                self.selected_entity_id = Some(new_id);
                self.log(
                    LogLevel::Info,
                    format!("Duplicated id={sel_id} -> id={new_id}."),
                );
            }
        }
    }

    fn focus_selected(&mut self) {
        if let Some(sel_id) = self.selected_entity_id {
            let target = self.scene.world_position(sel_id);
            let radius = self
                .scene
                .entities
                .iter()
                .find(|e| e.id == sel_id)
                .map(|e| e.scale.max_element() * 1.4)
                .unwrap_or(2.0);
            self.camera.focus_on(target, radius);
        }
    }

    fn frame_scene(&mut self) {
        if let Some((min_v, max_v)) = self.scene.bounds() {
            let center = (min_v + max_v) * 0.5;
            let radius = ((max_v - min_v).length() * 0.55).max(3.0);
            self.camera.focus_on(center, radius);
        }
    }
}

struct CairnEditorApp {
    project_arg: Option<PathBuf>,
    screenshot_arg: Option<PathBuf>,
    collab_addr: Option<String>,
    collab_room: Option<String>,
    collab_name: Option<String>,
    state: Option<EditorState>,
}

impl ApplicationHandler for CairnEditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let mut console = vec![ConsoleEntry {
            level: LogLevel::Info,
            message: "Cairn Engine 0.1.0 initialized (wgpu 30 + rimgui 0.1.1).".to_string(),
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
                    let scene = Scene::load(&scene_path).unwrap_or_else(|_| Scene::default_demo());
                    (
                        Some(LoadedProject {
                            root_dir,
                            scene_path,
                        }),
                        scene,
                        format!("Cairn Editor (RimGui) — {}", manifest.name),
                    )
                }
                Err(_) => (
                    None,
                    Scene::default_demo(),
                    "Cairn Editor (RimGui)".to_string(),
                ),
            }
        } else {
            (
                None,
                Scene::default_demo(),
                "Cairn Editor (RimGui) — Main Scene — Vulkan".to_string(),
            )
        };
        console.push(ConsoleEntry {
            level: LogLevel::Ok,
            message: format!("Loaded {} ({} objects).", scene.name, scene.entities.len()),
        });
        let mut initial_collab_peers = Vec::new();
        if let Some(addr) = &self.collab_addr {
            let room = self.collab_room.as_deref().unwrap_or("default");
            let user = self.collab_name.as_deref().unwrap_or("Guest");
            console.push(ConsoleEntry {
                level: LogLevel::Ok,
                message: format!(
                    "Collab session requested: {addr} (room='{room}', user='{user}')."
                ),
            });
            initial_collab_peers.push(CollabPeerCamera {
                name: format!("Host ({room})"),
                position: Vec3::new(4.0, 3.0, 6.0),
                yaw_rad: -2.4,
                pitch_rad: -0.25,
                color: [82, 198, 250],
            });
        }

        let attrs = Window::default_attributes()
            .with_title(title)
            .with_inner_size(winit::dpi::LogicalSize::new(1480.0, 900.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let gpu = GpuContext::new(window.clone()).expect("init GPU");
        let offscreen = OffscreenTarget::new(&gpu.device, 960, 540, gpu.surface_config.format);
        let scene_renderer = SceneRenderer::new(&gpu.device, gpu.surface_config.format);

        let mut im_ctx = Context::new();
        configure_theme(&mut im_ctx);
        let mut im_platform = WinitPlatform::new();
        im_platform.attach_window(&mut im_ctx, &window);
        let mut im_renderer = ImRenderer::new(&gpu.device, &gpu.queue, gpu.surface_config.format);
        load_editor_font(&mut im_ctx, &mut im_renderer, &gpu);
        im_renderer.register_texture_view(&gpu.device, TEX_ID_VIEWPORT, &offscreen.view, true);

        let selected_entity_id = scene
            .entities
            .iter()
            .find(|e| e.id == 4)
            .or_else(|| scene.entities.first())
            .map(|e| e.id);

        let worker_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        self.state = Some(EditorState {
            gpu,
            window,
            scene_renderer,
            offscreen,
            im_renderer,
            im_platform,
            im_ctx,
            viewport_size_px: [960, 540],
            viewport_hovered: false,
            camera: FlyCamera::default(),
            scene,
            project,
            selected_entity_id,
            collapsed_entities: HashSet::new(),
            hierarchy_filter: String::new(),
            asset_filter: String::new(),
            split_left_frac: 0.18,
            split_right_frac: 0.23,
            split_bottom_frac: 0.26,
            active_splitter: None,
            panel_slots: [
                DockPanel::Hierarchy,
                DockPanel::Viewport,
                DockPanel::Inspector,
                DockPanel::Project,
            ],
            dragging_panel_slot: None,
            reset_layout: true,
            component_search: String::new(),
            add_comp_popup_pos: Vec2::ZERO,
            add_comp_popup_open: false,
            dragging_asset: None,
            collab_peers: initial_collab_peers,
            active_tool: TransformTool::Move,
            active_gizmo_axis: None,
            gizmo_last_mouse: Vec2::ZERO,
            is_playing: false,
            is_paused: false,
            play_scene_backup: None,
            play_camera_backup: None,
            play_session: None,
            play_hp_text: String::new(),
            play_voices: Vec::new(),
            audio: audio_out::AudioOutput::start(),
            play_velocity_y: 0.0,
            play_grounded: true,
            grid_snap: false,
            shading_mode: ShadingMode::Shaded,
            center_tab: CenterTab::Scene,
            sun_azimuth_deg: 215.0,
            sun_elevation_deg: 58.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            dirty: false,
            console,
            frame_times: vec![16.6; 64],
            time: Time::new(),
            physics: PhysicsWorld::new(),
            profiler: Profiler::new(),
            timeline: Timeline::default(),
            pressed_keys: HashSet::new(),
            modifiers: ModifiersState::empty(),
            right_mouse_down: false,
            mouse_delta: GVec2::ZERO,
            screenshot_path: self.screenshot_arg.clone(),
            screenshot_frames: 0,
            script_editor_path: "scripts/PlayerController.rs".to_string(),
            script_editor_buffer: EditorState::default_rust_script_template(),
            script_build_status: "Ready".to_string(),
            export_passphrase: "cairn-export-key".to_string(),
            job_system: JobSystem::new(worker_threads),
            worker_threads,
            script_build_rx: None,
            export_rx: None,
            is_compiling_script: false,
            is_exporting_game: false,
            play_scripts: Vec::new(),
            play_elapsed: 0.0,
            prefs_open: false,
            prefs_search: String::new(),
            prefs_index: prefs_store::PreferencesIndex::load_json(
                prefs_store::PreferencesIndex::default_path(),
            )
            .unwrap_or_default(),
            prefs_general: prefs_general::GeneralPrefs::default(),
            prefs_graphics: prefs_graphics::GraphicsPrefs::default(),
            prefs_input: prefs_input::InputPrefs::default(),
            prefs_physics: prefs_physics::PhysicsPrefs::default(),
            prefs_audio: prefs_audio::AudioPrefs::default(),
            prefs_scripting: prefs_scripting::ScriptingPrefs::default(),
        });
        if let Some(state) = self.state.as_mut()
            && let Some(warning) = state.audio.warning.clone()
        {
            state.log(LogLevel::Warn, warning);
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        if let Some(state) = &mut self.state
            && let DeviceEvent::MouseMotion { delta } = event
        {
            state.mouse_delta += GVec2::new(delta.0 as f32, delta.1 as f32);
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
        state
            .im_platform
            .handle_window_event(&mut state.im_ctx, &event);

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                state.gpu.resize(size.width, size.height);
            }
            WindowEvent::ModifiersChanged(new_mods) => {
                state.modifiers = new_mods.state();
            }
            WindowEvent::Focused(false) => {
                state.pressed_keys.clear();
                state.modifiers = ModifiersState::empty();
                state.right_mouse_down = false;
                let _ = state.window.set_cursor_grab(CursorGrabMode::None);
                state.window.set_cursor_visible(true);
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button: MouseButton::Right,
                ..
            } => {
                let pressed = btn_state == ElementState::Pressed;
                if pressed && state.viewport_hovered {
                    state.right_mouse_down = true;
                    let _ = state
                        .window
                        .set_cursor_grab(CursorGrabMode::Locked)
                        .or_else(|_| state.window.set_cursor_grab(CursorGrabMode::Confined));
                    state.window.set_cursor_visible(false);
                } else if !pressed && state.right_mouse_down {
                    state.right_mouse_down = false;
                    let _ = state.window.set_cursor_grab(CursorGrabMode::None);
                    state.window.set_cursor_visible(true);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !state.is_playing
                    && state.viewport_hovered
                    && state.center_tab == CenterTab::Scene
                {
                    let dy = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => y * 24.0,
                        winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32,
                    };
                    state.camera.zoom(dy);
                }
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
                                && !state.im_ctx.io.want_text_input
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
                                                format!(
                                                    "Deleted GameObject id={sel_id} ({removed} total)."
                                                ),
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
                render_frame(state);
                if state.screenshot_path.is_some() {
                    state.screenshot_frames += 1;
                    if state.screenshot_frames >= 3 {
                        state.screenshot_path = None;
                        event_loop.exit();
                    }
                }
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

fn render_frame(state: &mut EditorState) {
    let dt = state.time.tick();
    let frame_ms = (dt * 1000.0).clamp(0.0, 250.0);
    if state.frame_times.len() >= 96 {
        state.frame_times.remove(0);
    }
    state.frame_times.push(frame_ms);

    if let Some(rx) = &state.script_build_rx {
        match rx.try_recv() {
            Ok((level, status, message)) => {
                state.script_build_status = status;
                state.is_compiling_script = false;
                state.script_build_rx = None;
                state.log(level, message);
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                state.script_build_status = "Build aborted".to_string();
                state.is_compiling_script = false;
                state.script_build_rx = None;
                state.log(LogLevel::Warn, "Script build worker disconnected.");
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    if let Some(rx) = &state.export_rx {
        match rx.try_recv() {
            Ok((level, message)) => {
                state.is_exporting_game = false;
                state.export_rx = None;
                state.log(level, message);
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                state.is_exporting_game = false;
                state.export_rx = None;
                state.log(LogLevel::Warn, "Export worker disconnected.");
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    if state.is_playing && !state.is_paused {
        state.play_elapsed += dt;
        for script in &state.play_scripts {
            if let Some(ent) = state
                .scene
                .entities
                .iter_mut()
                .find(|e| e.id == script.entity_id)
            {
                let ctx = cairn_script_core::scripting::ScriptTickContext {
                    abi_version: cairn_script_core::scripting::CAIRN_SCRIPT_ABI_VERSION,
                    entity_id: ent.id,
                    dt,
                    elapsed: state.play_elapsed,
                    position: ent.position.to_array(),
                    rotation_deg: ent.rotation_deg.to_array(),
                    scale: ent.scale.to_array(),
                };
                let delta = script.call_update(ctx);
                ent.position += Vec3::from_array(delta.position_offset);
                ent.rotation_deg += Vec3::from_array(delta.rotation_offset_deg);
                ent.scale *= Vec3::from_array(delta.scale_mul);
            }
        }
        let look = if state.right_mouse_down {
            state.mouse_delta
        } else {
            GVec2::ZERO
        };
        let input = PlayInput {
            forward: state.pressed_keys.contains(&KeyCode::KeyW),
            backward: state.pressed_keys.contains(&KeyCode::KeyS),
            left: state.pressed_keys.contains(&KeyCode::KeyA),
            right: state.pressed_keys.contains(&KeyCode::KeyD),
            jump: state.pressed_keys.contains(&KeyCode::Space),
            look_dx: look.x,
            look_dy: look.y,
            dt,
        };
        if state.play_session.is_none() {
            state.play_session = Some(PlaySession::begin(&state.scene));
        }
        let (events, hp_text) = {
            let session = state
                .play_session
                .as_mut()
                .expect("play session is started before stepping");
            let events = session.step(&mut state.scene, input);
            let hp_text = session
                .player_hp(&state.scene)
                .map(|(hp, max)| format!("  HP {hp:.0}/{max:.0}"))
                .unwrap_or_default();
            (events, hp_text)
        };
        for event in events {
            match event {
                PlayEvent::Checkpoint { name } => {
                    state.log(LogLevel::Ok, format!("Checkpoint '{name}' activated."));
                }
                PlayEvent::Respawned { hp } => {
                    state.log(LogLevel::Warn, format!("Respawned at {hp:.0} HP."));
                }
                PlayEvent::Spawned { count } => {
                    state.log(
                        LogLevel::Info,
                        format!("Spawner emitted {count} entity(s)."),
                    );
                }
            }
        }
        state.play_hp_text = hp_text;
    }

    if state.is_playing {
        // Play Mode follows the player camera entity after PlaySession moves it.
        let main_cam = state
            .scene
            .entities
            .iter()
            .filter(|e| e.visible && e.camera_component.is_some())
            .max_by_key(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main));
        if let Some(ent) = main_cam
            && let Some(cam_comp) = &ent.camera_component
        {
            state.camera.position = state.scene.world_position(ent.id);
            state.camera.yaw = ent.rotation_deg.y.to_radians();
            state.camera.pitch = ent.rotation_deg.x.to_radians();
            state.camera.fov_y_radians = cam_comp.fov_deg.clamp(15.0, 120.0).to_radians();
            state.camera.is_2d = false;
        }
    } else if state.right_mouse_down {
        let cam_input = CameraInput {
            forward: state.pressed_keys.contains(&KeyCode::KeyW),
            backward: state.pressed_keys.contains(&KeyCode::KeyS),
            left: state.pressed_keys.contains(&KeyCode::KeyA),
            right: state.pressed_keys.contains(&KeyCode::KeyD),
            up: state.pressed_keys.contains(&KeyCode::KeyE)
                || state.pressed_keys.contains(&KeyCode::Space),
            down: state.pressed_keys.contains(&KeyCode::KeyQ),
            boost: state.pressed_keys.contains(&KeyCode::ShiftLeft),
            mouse_delta: state.mouse_delta,
        };
        state.camera.update(&cam_input, dt);
        state.camera.position.y = state.camera.position.y.max(0.25);
    }
    state.mouse_delta = GVec2::ZERO;

    if state.is_playing && !state.play_voices.is_empty() {
        let listener = MixerListener::new(state.camera.position, state.camera.right());
        let voices: Vec<(u64, Vec3)> = state
            .play_voices
            .iter()
            .map(|(id, voice)| (*voice, state.scene.world_position(*id)))
            .collect();
        if let Ok(mut mix) = state.audio.mixer.lock() {
            mix.set_listener(listener);
            for (voice, position) in voices {
                mix.set_voice_position(voice, Some(position));
            }
        }
    }

    if state.is_playing && !state.is_paused {
        let phys_start = std::time::Instant::now();
        state.physics.step(&mut state.scene, dt);
        state.profiler.record("Physics", phys_start.elapsed());
    }
    if state.timeline.playing {
        state.timeline.advance(dt);
        state.timeline.apply_to_scene(&mut state.scene);
    }

    if state.offscreen.resize_if_needed(
        &state.gpu.device,
        state.viewport_size_px[0],
        state.viewport_size_px[1],
    ) {
        state.im_renderer.register_texture_view(
            &state.gpu.device,
            TEX_ID_VIEWPORT,
            &state.offscreen.view,
            true,
        );
    }

    let mut encoder = state
        .gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Cairn RimGui Encoder"),
        });

    let render_start = std::time::Instant::now();
    state
        .scene_renderer
        .set_show_grid(!state.is_playing && state.prefs_graphics.show_infinite_grid);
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

    state
        .im_platform
        .prepare_frame(&mut state.im_ctx, &state.window);
    state.im_ctx.new_frame();

    build_editor_ui(state);

    state
        .im_platform
        .prepare_render(&state.im_ctx, &state.window);
    let draw_data = state.im_ctx.render();

    if state.screenshot_frames == 2
        && let Some(path) = &state.screenshot_path
    {
        let w = state.gpu.surface_config.width.max(1);
        let h = state.gpu.surface_config.height.max(1);
        let shot_tex = state.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Cairn Screenshot Target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: state.gpu.surface_config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let shot_view = shot_tex.create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Cairn RimGui Screenshot Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &shot_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.067,
                            g: 0.078,
                            b: 0.098,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            state.im_renderer.render(
                &state.gpu.device,
                &state.gpu.queue,
                &mut pass,
                &draw_data,
                w,
                h,
            );
        }
        state.gpu.queue.submit(std::iter::once(encoder.finish()));
        let mut bytes = readback_texture_rgba(&state.gpu.device, &state.gpu.queue, &shot_tex, w, h);
        if matches!(
            state.gpu.surface_config.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for px in bytes.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Some(img) = image::RgbaImage::from_raw(w, h, bytes) {
            let _ = img.save(path);
            log::info!("Saved screenshot to {}", path.display());
        }
        return;
    }

    let Some(surface) = state.gpu.surface.as_ref() else {
        return;
    };
    let output = match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(tex)
        | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
        _ => return,
    };
    let view = output
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn RimGui Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.067,
                        g: 0.078,
                        b: 0.098,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        state.im_renderer.render(
            &state.gpu.device,
            &state.gpu.queue,
            &mut pass,
            &draw_data,
            state.gpu.surface_config.width,
            state.gpu.surface_config.height,
        );
    }

    state.gpu.queue.submit(std::iter::once(encoder.finish()));
    state.gpu.queue.present(output);
}

fn build_editor_ui(state: &mut EditorState) {
    let display = state.im_ctx.io.display_size;
    let ctx = &mut state.im_ctx;

    let mut action_save = false;
    let mut action_export_game = false;
    let mut action_new_script = false;
    let mut action_save_script = false;
    let mut action_compile_script = false;
    let mut action_load_script: Option<String> = None;
    let mut action_undo = false;
    let mut action_redo = false;
    let mut action_duplicate = false;
    let mut action_add_cube = false;
    let mut action_add_empty = false;
    let mut action_add_light = false;
    let mut action_add_camera = false;
    let mut action_spawn_cairn = false;
    let mut action_reset_scene = false;
    let mut action_toggle_play = false;
    let mut action_step = false;
    let mut action_frame_scene = false;
    let mut action_focus_selected = false;
    let mut action_add_component: Option<&'static str> = None;
    let mut action_delete_selected = false;
    let mut action_reset_transform = false;
    let mut action_snap_ground = false;
    let mut action_clear_console = false;
    let mut action_push_undo = false;
    let mut just_opened_add_comp = false;
    let mut vp_screen_rect: Option<Rect> = None;

    // 1. Top Menu Bar + Toolbar
    let bar_h = 56.0_f32;
    ctx.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::ALWAYS);
    ctx.set_next_window_size(Vec2::new(display.x, bar_h), Cond::ALWAYS);
    ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(8.0, 4.0));
    let bar_flags = WindowFlags::NO_TITLE_BAR
        | WindowFlags::NO_RESIZE
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_COLLAPSE
        | WindowFlags::MENU_BAR
        | WindowFlags::NO_SCROLLBAR
        | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS;
    if ctx.begin_ex("##cairn_topbar", None, bar_flags) {
        if begin_menu_bar(ctx) {
            if begin_menu(ctx, "File") {
                if menu_item(ctx, "Save Scene (Ctrl+S)", false) {
                    action_save = true;
                }
                if menu_item(ctx, "Export Game (.cepak + .carin)", false) {
                    action_export_game = true;
                }
                if menu_item(ctx, "New Demo Scene", false) {
                    action_reset_scene = true;
                }
                end_menu(ctx);
            }
            if begin_menu(ctx, "Edit") {
                if menu_item(ctx, "Undo (Ctrl+Z)", false) {
                    action_undo = true;
                }
                if menu_item(ctx, "Redo (Ctrl+Y)", false) {
                    action_redo = true;
                }
                separator(ctx);
                if menu_item(ctx, "Duplicate (Ctrl+D)", false) {
                    action_duplicate = true;
                }
                separator(ctx);
                if menu_item(ctx, "Preferences...", false) {
                    state.prefs_open = true;
                    state.prefs_index.active_category = prefs_store::PrefsCategory::General;
                }
                if menu_item(ctx, "Project Settings...", false) {
                    state.prefs_open = true;
                    state.prefs_index.active_category = prefs_store::PrefsCategory::Project;
                }
                end_menu(ctx);
            }
            if begin_menu(ctx, "GameObject") {
                if menu_item(ctx, "Create Empty", false) {
                    action_add_empty = true;
                }
                if menu_item(ctx, "3D Object -> Cube", false) {
                    action_add_cube = true;
                }
                if menu_item(ctx, "Light -> Point Light", false) {
                    action_add_light = true;
                }
                if menu_item(ctx, "Camera", false) {
                    action_add_camera = true;
                }
                if menu_item(ctx, "Procedural Cairn Stack", false) {
                    action_spawn_cairn = true;
                }
                end_menu(ctx);
            }
            if begin_menu(ctx, "Component") {
                for (label, key) in [
                    ("Mesh Renderer", "mesh"),
                    ("Rigidbody", "rigidbody"),
                    ("Box Collider", "collider"),
                    ("Light", "light"),
                    ("Camera", "camera"),
                    ("Script", "script"),
                    ("Audio Source", "audio"),
                ] {
                    if menu_item(ctx, label, false) {
                        action_add_component = Some(key);
                    }
                }
                end_menu(ctx);
            }
            if begin_menu(ctx, "View") {
                if menu_item(ctx, "Focus Selected (F)", false) {
                    action_focus_selected = true;
                }
                if menu_item(ctx, "Frame Scene (Home)", false) {
                    action_frame_scene = true;
                }
                separator(ctx);
                if menu_item(ctx, "Reset Layout", false) {
                    state.reset_layout = true;
                }
                end_menu(ctx);
            }
            end_menu_bar(ctx);
        }

        // Clean Unity 6 centered transport bar (Play | Pause | Step)
        ctx.set_cursor_pos(Vec2::new((display.x * 0.5) - 66.0, 4.0));
        if small_button(ctx, if state.is_playing { "Stop" } else { "Play" }) {
            action_toggle_play = true;
        }
        ctx.same_line();
        if small_button(ctx, if state.is_paused { "Resume" } else { "Pause" }) {
            state.is_paused = !state.is_paused;
        }
        ctx.same_line();
        if small_button(ctx, "Step") {
            action_step = true;
        }
    }
    ctx.end();
    ctx.pop_style_var(1);

    // 2. Unity 6 docked layout with 3 live draggable splitters
    if state.reset_layout {
        state.split_left_frac = 0.18;
        state.split_right_frac = 0.23;
        state.split_bottom_frac = 0.26;
        state.panel_slots = [
            DockPanel::Hierarchy,
            DockPanel::Viewport,
            DockPanel::Inspector,
            DockPanel::Project,
        ];
        state.reset_layout = false;
    }
    if !ctx.io.mouse_down[ImMouseButton::Left as usize] {
        state.active_splitter = None;
    }
    let content_h = (display.y - bar_h).max(300.0);
    let left_w_cur =
        (display.x * state.split_left_frac).clamp(180.0, (display.x * 0.38).max(180.0));
    let right_w_cur =
        (display.x * state.split_right_frac).clamp(240.0, (display.x * 0.40).max(240.0));
    let bottom_h_cur =
        (content_h * state.split_bottom_frac).clamp(130.0, (content_h * 0.48).max(130.0));
    let main_h_cur = (content_h - bottom_h_cur).max(180.0);
    let split_thick = 5.0_f32;
    let mpos = ctx.io.mouse_pos;
    let left_split_rect = Rect::from_coords(
        left_w_cur - split_thick * 0.5,
        bar_h,
        left_w_cur + split_thick * 0.5,
        bar_h + main_h_cur,
    );
    let right_split_rect = Rect::from_coords(
        display.x - right_w_cur - split_thick * 0.5,
        bar_h,
        display.x - right_w_cur + split_thick * 0.5,
        bar_h + content_h,
    );
    let bottom_split_rect = Rect::from_coords(
        0.0,
        bar_h + main_h_cur - split_thick * 0.5,
        display.x - right_w_cur,
        bar_h + main_h_cur + split_thick * 0.5,
    );
    if ctx.io.mouse_clicked[ImMouseButton::Left as usize] {
        if left_split_rect.contains(mpos) {
            state.active_splitter = Some(0);
        } else if right_split_rect.contains(mpos) {
            state.active_splitter = Some(1);
        } else if bottom_split_rect.contains(mpos) {
            state.active_splitter = Some(2);
        }
    }
    if let Some(sp) = state.active_splitter {
        match sp {
            0 => state.split_left_frac = (mpos.x / display.x.max(1.0)).clamp(0.12, 0.36),
            1 => {
                state.split_right_frac =
                    ((display.x - mpos.x) / display.x.max(1.0)).clamp(0.16, 0.38);
            }
            _ => {
                state.split_bottom_frac =
                    ((bar_h + content_h - mpos.y) / content_h.max(1.0)).clamp(0.15, 0.46);
            }
        }
    }
    let left_w = (display.x * state.split_left_frac).clamp(180.0, (display.x * 0.38).max(180.0));
    let right_w = (display.x * state.split_right_frac).clamp(240.0, (display.x * 0.40).max(240.0));
    let bottom_h =
        (content_h * state.split_bottom_frac).clamp(130.0, (content_h * 0.48).max(130.0));
    let main_h = (content_h - bottom_h).max(180.0);
    let center_w = (display.x - left_w - right_w).max(220.0);
    let bottom_w = (display.x - right_w).max(420.0);

    let panel_flags = WindowFlags::NO_RESIZE
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_COLLAPSE
        | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS;
    let layout_cond = Cond::ALWAYS;
    let slot_rects = [
        Rect::from_coords(0.0, bar_h, left_w, bar_h + main_h), // 0: Left
        Rect::from_coords(left_w, bar_h, left_w + center_w, bar_h + main_h), // 1: Center
        Rect::from_coords(left_w + center_w, bar_h, display.x, bar_h + content_h), // 2: Right
        Rect::from_coords(0.0, bar_h + main_h, bottom_w, bar_h + main_h + bottom_h), // 3: Bottom
    ];
    // Drag any panel title bar (top 22px) onto another slot to swap docked positions!
    if state.active_splitter.is_none() && state.dragging_asset.is_none() {
        if ctx.io.mouse_clicked[ImMouseButton::Left as usize] {
            for (idx, sr) in slot_rects.iter().enumerate() {
                let title_bar = Rect::from_coords(sr.min.x, sr.min.y, sr.max.x, sr.min.y + 22.0);
                if title_bar.contains(mpos) {
                    state.dragging_panel_slot = Some(idx);
                    break;
                }
            }
        }
        if let Some(src_idx) = state.dragging_panel_slot
            && !ctx.io.mouse_down[ImMouseButton::Left as usize]
        {
            state.dragging_panel_slot = None;
            for (dst_idx, sr) in slot_rects.iter().enumerate() {
                if dst_idx != src_idx && sr.contains(mpos) {
                    state.panel_slots.swap(src_idx, dst_idx);
                    let src_name = format!("{:?}", state.panel_slots[dst_idx]);
                    let dst_name = format!("{:?}", state.panel_slots[src_idx]);
                    state.console.push(ConsoleEntry {
                        level: LogLevel::Info,
                        message: format!("Swapped panels: {src_name} <-> {dst_name}."),
                    });
                    break;
                }
            }
        }
    }
    let rect_for = |panel: DockPanel| -> Rect {
        let idx = state
            .panel_slots
            .iter()
            .position(|&p| p == panel)
            .unwrap_or(0);
        slot_rects[idx]
    };
    let h_rect = rect_for(DockPanel::Hierarchy);
    let v_rect = rect_for(DockPanel::Viewport);
    let i_rect = rect_for(DockPanel::Inspector);
    let p_rect = rect_for(DockPanel::Project);

    // 3. Panel: Hierarchy
    let hierarchy_rect = h_rect;
    ctx.set_next_window_pos(h_rect.min, layout_cond);
    ctx.set_next_window_size(
        Vec2::new(h_rect.max.x - h_rect.min.x, h_rect.max.y - h_rect.min.y),
        layout_cond,
    );
    if ctx.begin_ex("Hierarchy", None, panel_flags) {
        input_text_hint(
            ctx,
            "##hfilter",
            "Search...",
            &mut state.hierarchy_filter,
            64,
        );
        separator(ctx);
        let rows = build_hierarchy_rows(
            &state.scene,
            &state.collapsed_entities,
            &state.hierarchy_filter,
        );
        for (id, depth, _has_children) in rows {
            if let Some(ent) = state.scene.entities.iter().find(|e| e.id == id) {
                let indent = "  ".repeat(depth);
                let tag = if ent.camera_component.is_some() {
                    "[Cam] "
                } else if ent.light.is_some() {
                    "[Lgt] "
                } else if ent.has_mesh_renderer {
                    "[Mesh] "
                } else {
                    "[Obj] "
                };
                let label = format!("{indent}{tag}{}##ent_{id}", ent.name);
                let selected = state.selected_entity_id == Some(id);
                let row_y0 = ctx.get_cursor_screen_pos().y;
                if selectable(ctx, &label, selected) {
                    state.selected_entity_id = Some(id);
                }
                let row_y1 = row_y0 + 20.0;
                if ctx.io.mouse_clicked[ImMouseButton::Right as usize]
                    && ctx.io.mouse_pos.x >= hierarchy_rect.min.x
                    && ctx.io.mouse_pos.x <= hierarchy_rect.max.x
                    && ctx.io.mouse_pos.y >= row_y0
                    && ctx.io.mouse_pos.y <= row_y1
                {
                    state.selected_entity_id = Some(id);
                    ctx.open_popup("##hierarchy_ctx");
                }
            }
        }
        if ctx.io.mouse_clicked[ImMouseButton::Right as usize]
            && hierarchy_rect.contains(ctx.io.mouse_pos)
            && !ctx.is_popup_open("##hierarchy_ctx")
        {
            ctx.open_popup("##hierarchy_ctx");
        }
        if ctx.begin_popup("##hierarchy_ctx") {
            if menu_item(ctx, "Create Empty", false) {
                action_add_empty = true;
            }
            if menu_item(ctx, "3D Object -> Cube", false) {
                action_add_cube = true;
            }
            if menu_item(ctx, "Light -> Point Light", false) {
                action_add_light = true;
            }
            if menu_item(ctx, "Camera", false) {
                action_add_camera = true;
            }
            if menu_item(ctx, "Procedural Cairn", false) {
                action_spawn_cairn = true;
            }
            if state.selected_entity_id.is_some() {
                separator(ctx);
                if menu_item(ctx, "Duplicate (Ctrl+D)", false) {
                    action_duplicate = true;
                }
                if menu_item(ctx, "Focus (F)", false) {
                    action_focus_selected = true;
                }
                if menu_item(ctx, "Delete (Del)", false) {
                    action_delete_selected = true;
                }
            }
            ctx.end_popup();
        }
    }
    ctx.end();

    // 4. Panel: 3D Scene / Game Viewport
    ctx.set_next_window_pos(v_rect.min, layout_cond);
    ctx.set_next_window_size(
        Vec2::new(v_rect.max.x - v_rect.min.x, v_rect.max.y - v_rect.min.y),
        layout_cond,
    );
    ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(4.0, 4.0));
    state.viewport_hovered = false;
    if ctx.begin_ex("Viewport", None, panel_flags | WindowFlags::NO_SCROLLBAR) {
        if begin_tab_bar(ctx, "##center_tabs") {
            if begin_tab_item(ctx, "# Scene") {
                if !state.is_playing {
                    state.center_tab = CenterTab::Scene;
                }
                end_tab_item(ctx);
            }
            if begin_tab_item(ctx, "Game") {
                state.center_tab = CenterTab::Game;
                end_tab_item(ctx);
            }
            if begin_tab_item(ctx, "Code") {
                state.center_tab = CenterTab::Code;
                end_tab_item(ctx);
            }
            end_tab_bar(ctx);
        }

        if state.center_tab == CenterTab::Code {
            if button(ctx, "New Script") {
                action_new_script = true;
            }
            ctx.same_line_ex(0.0, 6.0);
            if button(ctx, "Save") {
                action_save_script = true;
            }
            ctx.same_line_ex(0.0, 6.0);
            let build_label = if state.is_compiling_script {
                "Building..."
            } else {
                "Build .dll"
            };
            if button(ctx, build_label) && !state.is_compiling_script {
                action_compile_script = true;
            }
            ctx.same_line_ex(0.0, 10.0);
            let export_label = if state.is_exporting_game {
                "Exporting..."
            } else {
                "Export .cepak+.carin"
            };
            if button(ctx, export_label) && !state.is_exporting_game {
                action_export_game = true;
            }
            ctx.same_line_ex(0.0, 10.0);
            text_disabled(ctx, &state.script_build_status);

            ctx.set_next_item_width(260.0);
            input_text_hint(
                ctx,
                "##script_path",
                "scripts/MyScript.rs",
                &mut state.script_editor_path,
                160,
            );
            ctx.same_line_ex(0.0, 12.0);
            text_disabled(ctx, "Key:");
            ctx.same_line_ex(0.0, 4.0);
            ctx.set_next_item_width(180.0);
            input_text_hint(
                ctx,
                "##export_key",
                "Encryption passphrase",
                &mut state.export_passphrase,
                128,
            );

            let avail = ctx.get_content_region_avail();
            input_text_multiline(
                ctx,
                "##rust_code_editor",
                &mut state.script_editor_buffer,
                Vec2::new(avail.x.max(200.0), (avail.y - 4.0).max(120.0)),
                65536,
                InputTextFlags::NONE,
            );
        } else {
            if small_button(ctx, state.shading_mode.label()) {
                state.shading_mode = state.shading_mode.next();
            }
            ctx.same_line();
            if small_button(ctx, if state.camera.is_2d { "2D" } else { "3D" }) {
                state.camera.is_2d = !state.camera.is_2d;
            }
            ctx.same_line();
            // Unity 6 vector icon buttons for Move / Rotate / Scale
            let icon_tools = [
                (TransformTool::Move, "##tool_move"),
                (TransformTool::Rotate, "##tool_rot"),
                (TransformTool::Scale, "##tool_scale"),
            ];
            for (i, (tool, id)) in icon_tools.into_iter().enumerate() {
                if i > 0 {
                    ctx.same_line_ex(0.0, 2.0);
                }
                let p0 = ctx.get_cursor_screen_pos();
                let sz = Vec2::new(24.0, 21.0);
                let p1 = Vec2::new(p0.x + sz.x, p0.y + sz.y);
                if rimgui::invisible_button(ctx, id, sz, rimgui::ButtonFlags::NONE) {
                    state.active_tool = tool;
                }
                let active = state.active_tool == tool;
                let hovered = Rect::from_coords(p0.x, p0.y, p1.x, p1.y).contains(ctx.io.mouse_pos);
                let bg = if active {
                    im_col32(44, 93, 135, 255)
                } else if hovered {
                    im_col32(91, 91, 91, 255)
                } else {
                    im_col32(62, 62, 62, 255)
                };
                let border = if active {
                    im_col32(75, 138, 200, 255)
                } else {
                    im_col32(34, 34, 34, 255)
                };
                let fg = if active || hovered {
                    im_col32(244, 244, 244, 255)
                } else {
                    im_col32(204, 204, 204, 255)
                };
                let cx = (p0.x + p1.x) * 0.5;
                let cy = (p0.y + p1.y) * 0.5;
                let dl = ctx.current_draw_list_mut();
                dl.add_rect_filled_ex(p0, p1, bg, 3.0, rimgui::DrawFlags::NONE);
                dl.add_rect_ex(p0, p1, border, 3.0, rimgui::DrawFlags::NONE, 1.0);
                match tool {
                    TransformTool::Move => {
                        // 4-way cross arrows
                        dl.add_line(Vec2::new(cx - 6.0, cy), Vec2::new(cx + 6.0, cy), fg, 1.5);
                        dl.add_line(Vec2::new(cx, cy - 6.0), Vec2::new(cx, cy + 6.0), fg, 1.5);
                        // Tips
                        dl.add_line(
                            Vec2::new(cx + 4.0, cy - 2.2),
                            Vec2::new(cx + 6.2, cy),
                            fg,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx + 4.0, cy + 2.2),
                            Vec2::new(cx + 6.2, cy),
                            fg,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx - 4.0, cy - 2.2),
                            Vec2::new(cx - 6.2, cy),
                            fg,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx - 4.0, cy + 2.2),
                            Vec2::new(cx - 6.2, cy),
                            fg,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx - 2.2, cy - 4.0),
                            Vec2::new(cx, cy - 6.2),
                            fg,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx + 2.2, cy - 4.0),
                            Vec2::new(cx, cy - 6.2),
                            fg,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx - 2.2, cy + 4.0),
                            Vec2::new(cx, cy + 6.2),
                            fg,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx + 2.2, cy + 4.0),
                            Vec2::new(cx, cy + 6.2),
                            fg,
                            1.3,
                        );
                    }
                    TransformTool::Rotate => {
                        // Open circular arc with arrowhead
                        let r = 5.5_f32;
                        let segs = 12usize;
                        let a_start = 0.45_f32;
                        let a_end = std::f32::consts::TAU - 0.55;
                        for s in 0..segs {
                            let t0 = a_start + (a_end - a_start) * (s as f32 / segs as f32);
                            let t1 = a_start + (a_end - a_start) * ((s + 1) as f32 / segs as f32);
                            dl.add_line(
                                Vec2::new(cx + t0.cos() * r, cy + t0.sin() * r),
                                Vec2::new(cx + t1.cos() * r, cy + t1.sin() * r),
                                fg,
                                1.5,
                            );
                        }
                        let tip = Vec2::new(cx + a_start.cos() * r, cy + a_start.sin() * r);
                        dl.add_line(tip, Vec2::new(tip.x - 3.2, tip.y - 0.6), fg, 1.4);
                        dl.add_line(tip, Vec2::new(tip.x - 0.4, tip.y - 3.2), fg, 1.4);
                    }
                    TransformTool::Scale | TransformTool::View => {
                        // Corner frame + diagonal expand arrow
                        dl.add_rect_ex(
                            Vec2::new(cx - 5.5, cy - 5.0),
                            Vec2::new(cx + 5.5, cy + 5.0),
                            fg,
                            1.0,
                            rimgui::DrawFlags::NONE,
                            1.3,
                        );
                        dl.add_line(
                            Vec2::new(cx - 2.5, cy + 2.5),
                            Vec2::new(cx + 3.0, cy - 3.0),
                            fg,
                            1.4,
                        );
                        dl.add_rect_filled_ex(
                            Vec2::new(cx + 1.0, cy - 4.2),
                            Vec2::new(cx + 4.4, cy - 1.0),
                            fg,
                            0.0,
                            rimgui::DrawFlags::NONE,
                        );
                    }
                }
            }
            ctx.same_line();
            if state.is_playing {
                text_colored(
                    ctx,
                    C_GREEN_OK,
                    &format!(
                        "  ● PLAYING{}  (WASD, Space, RMB look, Esc stop)",
                        state.play_hp_text
                    ),
                );
            } else {
                text_disabled(ctx, "  Right-Drag+WASD fly • Click to pick • F focus");
            }

            let avail = ctx.get_content_region_avail();
            let vw = avail.x.max(64.0);
            let vh = avail.y.max(64.0);
            let scale = state.im_platform.scale_factor() as f32;
            state.viewport_size_px = [(vw * scale).round() as u32, (vh * scale).round() as u32];

            let vp_pos = ctx.get_cursor_screen_pos();
            image(ctx, TEX_ID_VIEWPORT, Vec2::new(vw, vh));
            let vp_rect = Rect::from_coords(vp_pos.x, vp_pos.y, vp_pos.x + vw, vp_pos.y + vh);
            vp_screen_rect = Some(vp_rect);
            let mouse = ctx.io.mouse_pos;
            state.viewport_hovered = vp_rect.contains(mouse);

            if state.dragging_asset.is_some() && state.viewport_hovered {
                ctx.current_draw_list_mut().add_rect_ex(
                    vp_pos,
                    Vec2::new(vp_pos.x + vw, vp_pos.y + vh),
                    im_col32(75, 138, 200, 255),
                    2.0,
                    rimgui::DrawFlags::NONE,
                    3.0,
                );
            }

            let mut gizmo_consumed_click = false;

            // 3D Transform Gizmo + Unity-style Orientation Triad (Scene View, clipped to 3D viewport)
            if !state.is_playing {
                ctx.current_draw_list_mut().push_clip_rect(
                    vp_pos,
                    Vec2::new(vp_pos.x + vw, vp_pos.y + vh),
                    true,
                );
                let vp_mat = state.camera.view_projection_matrix(vw / vh);
                let project = |p: Vec3| -> Option<Vec2> {
                    let clip = vp_mat * glam::Vec4::new(p.x, p.y, p.z, 1.0);
                    if clip.w <= 0.05 {
                        return None;
                    }
                    let ndc = glam::Vec3::new(clip.x, clip.y, clip.z) / clip.w;
                    let sx = vp_pos.x + (ndc.x * 0.5 + 0.5) * vw;
                    let sy = vp_pos.y + (0.5 - ndc.y * 0.5) * vh;
                    Some(Vec2::new(sx, sy))
                };
                let seg_dist = |p: Vec2, a: Vec2, b: Vec2| -> f32 {
                    let ab = Vec2::new(b.x - a.x, b.y - a.y);
                    let ap = Vec2::new(p.x - a.x, p.y - a.y);
                    let denom = ab.x * ab.x + ab.y * ab.y;
                    if denom < 1e-4 {
                        return (ap.x * ap.x + ap.y * ap.y).sqrt();
                    }
                    let t = ((ap.x * ab.x + ap.y * ab.y) / denom).clamp(0.0, 1.0);
                    let dx = p.x - (a.x + ab.x * t);
                    let dy = p.y - (a.y + ab.y * t);
                    (dx * dx + dy * dy).sqrt()
                };

                // Stop active gizmo drag when mouse is released
                if !ctx.io.mouse_down[ImMouseButton::Left as usize] {
                    state.active_gizmo_axis = None;
                }

                // 1. 2D billboard icons in 3D Scene View for non-mesh entities (Camera, Light, Audio)
                let mut hovered_icon_id: Option<u64> = None;
                for ent in &state.scene.entities {
                    if !state.scene.is_effectively_visible(ent.id) {
                        continue;
                    }
                    let is_cam = ent.camera_component.is_some();
                    let is_light = ent.light.is_some();
                    let is_audio = ent.audio_source.is_some();
                    if !is_cam && !is_light && !is_audio {
                        continue;
                    }
                    let wp = state.scene.world_position(ent.id);
                    if let Some(sp) = project(wp) {
                        let is_sel = state.selected_entity_id == Some(ent.id);
                        let dx = mouse.x - sp.x;
                        let dy = mouse.y - sp.y;
                        if dx * dx + dy * dy <= 16.0 * 16.0 {
                            hovered_icon_id = Some(ent.id);
                        }
                        let dl = ctx.current_draw_list_mut();
                        if is_cam {
                            let col = if is_sel {
                                im_col32(255, 190, 92, 255)
                            } else {
                                im_col32(236, 240, 246, 245)
                            };
                            draw_camera_billboard_icon(dl, sp, col, is_sel);
                        } else if is_light {
                            let lc = ent
                                .light
                                .as_ref()
                                .map(|l| l.color)
                                .unwrap_or([1.0, 0.88, 0.45]);
                            let col = im_col32(
                                (lc[0].clamp(0.0, 1.0) * 255.0) as u8,
                                (lc[1].clamp(0.0, 1.0) * 255.0) as u8,
                                (lc[2].clamp(0.0, 1.0) * 255.0) as u8,
                                255,
                            );
                            draw_light_billboard_icon(dl, sp, col, is_sel);
                        } else if is_audio {
                            let col = if is_sel {
                                im_col32(255, 190, 92, 255)
                            } else {
                                im_col32(92, 212, 232, 245)
                            };
                            draw_audio_billboard_icon(dl, sp, col, is_sel);
                        }
                    }
                }
                if state.viewport_hovered
                    && state.dragging_asset.is_none()
                    && ctx.io.mouse_clicked[ImMouseButton::Left as usize]
                    && let Some(icon_id) = hovered_icon_id
                {
                    state.selected_entity_id = Some(icon_id);
                    gizmo_consumed_click = true;
                }

                // 2. Remote Collab collaborators rendered as colored 2D camera icons + view direction
                for peer in &state.collab_peers {
                    if let Some(sp) = project(peer.position) {
                        let col = im_col32(peer.color[0], peer.color[1], peer.color[2], 255);
                        let fwd = Vec3::new(
                            peer.pitch_rad.cos() * peer.yaw_rad.sin(),
                            peer.pitch_rad.sin(),
                            peer.pitch_rad.cos() * peer.yaw_rad.cos(),
                        )
                        .normalize_or_zero();
                        let dl = ctx.current_draw_list_mut();
                        if let Some(tip) = project(peer.position + fwd * 1.4) {
                            dl.add_line(sp, tip, col, 1.6);
                        }
                        draw_camera_billboard_icon(dl, sp, col, false);
                        let atlas = ctx.fonts.clone();
                        ctx.current_draw_list_mut().add_text_with_atlas(
                            &atlas,
                            Vec2::new(sp.x - peer.name.len() as f32 * 3.2, sp.y - 22.0),
                            col,
                            &peer.name,
                        );
                    }
                }

                // 3. Selected entity outline (OBB ONLY for real meshes; frustum/rings for Camera/Light)
                if let Some(sel_id) = state.selected_entity_id {
                    let (has_mesh, cam_fov, light_range, ent_rot) = state
                        .scene
                        .entities
                        .iter()
                        .find(|e| e.id == sel_id)
                        .map(|e| {
                            (
                                e.has_mesh_renderer,
                                e.camera_component.as_ref().map(|c| c.fov_deg),
                                e.light.as_ref().map(|l| l.range),
                                e.rotation_deg,
                            )
                        })
                        .unwrap_or((false, None, None, Vec3::ZERO));

                    if has_mesh {
                        let model = state.scene.world_matrix(sel_id);
                        let corners_l = [
                            Vec3::new(-0.5, -0.5, -0.5),
                            Vec3::new(0.5, -0.5, -0.5),
                            Vec3::new(0.5, 0.5, -0.5),
                            Vec3::new(-0.5, 0.5, -0.5),
                            Vec3::new(-0.5, -0.5, 0.5),
                            Vec3::new(0.5, -0.5, 0.5),
                            Vec3::new(0.5, 0.5, 0.5),
                            Vec3::new(-0.5, 0.5, 0.5),
                        ];
                        let world_corners: [Vec3; 8] = std::array::from_fn(|i| {
                            let wp = model
                                * glam::Vec4::new(
                                    corners_l[i].x,
                                    corners_l[i].y,
                                    corners_l[i].z,
                                    1.0,
                                );
                            Vec3::new(wp.x, wp.y, wp.z)
                        });
                        let proj_corners: [Option<Vec2>; 8] =
                            std::array::from_fn(|i| project(world_corners[i]));
                        let faces: [(usize, usize, usize, usize); 6] = [
                            (0, 3, 2, 1), // -Z
                            (4, 5, 6, 7), // +Z
                            (0, 4, 7, 3), // -X
                            (1, 2, 6, 5), // +X
                            (0, 1, 5, 4), // -Y
                            (3, 7, 6, 2), // +Y
                        ];
                        let mut visible_edges: Vec<(usize, usize)> = Vec::new();
                        for (a, b, c, d) in faces {
                            let center = (world_corners[a]
                                + world_corners[b]
                                + world_corners[c]
                                + world_corners[d])
                                * 0.25;
                            let n = (world_corners[b] - world_corners[a])
                                .cross(world_corners[c] - world_corners[a]);
                            if n.dot(state.camera.position - center) > 0.0 {
                                for (u, v) in [(a, b), (b, c), (c, d), (d, a)] {
                                    let edge = if u < v { (u, v) } else { (v, u) };
                                    if !visible_edges.contains(&edge) {
                                        visible_edges.push(edge);
                                    }
                                }
                            }
                        }
                        let outline_col = im_col32(255, 166, 52, 235);
                        let dl = ctx.current_draw_list_mut();
                        for (a, b) in visible_edges {
                            if let (Some(pa), Some(pb)) = (proj_corners[a], proj_corners[b]) {
                                dl.add_line(pa, pb, outline_col, 1.8);
                            }
                        }
                    } else if let Some(fov_deg) = cam_fov {
                        // Draw 3D Camera frustum wireframe (never a square box)
                        let origin = state.scene.world_position(sel_id);
                        let yaw = ent_rot.y.to_radians();
                        let pitch = ent_rot.x.to_radians();
                        let fwd = Vec3::new(
                            pitch.cos() * yaw.cos(),
                            pitch.sin(),
                            pitch.cos() * yaw.sin(),
                        )
                        .normalize_or_zero();
                        let right = fwd.cross(Vec3::Y).normalize_or_zero();
                        let up = right.cross(fwd).normalize_or_zero();
                        let f_len = 2.6_f32;
                        let half_h = (fov_deg.clamp(15.0, 120.0).to_radians() * 0.5).tan() * f_len;
                        let half_w = half_h * (vw / vh).clamp(0.5, 2.5);
                        let fc = origin + fwd * f_len;
                        let f_corners = [
                            fc - right * half_w + up * half_h,
                            fc + right * half_w + up * half_h,
                            fc + right * half_w - up * half_h,
                            fc - right * half_w - up * half_h,
                        ];
                        let dl = ctx.current_draw_list_mut();
                        let col = im_col32(236, 240, 248, 220);
                        if let Some(p0) = project(origin) {
                            for c in f_corners {
                                if let Some(pc) = project(c) {
                                    dl.add_line(p0, pc, col, 1.4);
                                }
                            }
                        }
                        for i in 0..4 {
                            if let (Some(pa), Some(pb)) =
                                (project(f_corners[i]), project(f_corners[(i + 1) % 4]))
                            {
                                dl.add_line(pa, pb, col, 1.4);
                            }
                        }
                    } else if let Some(range) = light_range {
                        // Draw 3 orthogonal light range wireframe rings (never a square box)
                        let origin = state.scene.world_position(sel_id);
                        let r = range.clamp(0.5, 18.0);
                        let segs = 28usize;
                        let dl = ctx.current_draw_list_mut();
                        let col = im_col32(246, 214, 108, 170);
                        for ring in 0..3 {
                            for s in 0..segs {
                                let a0 = (s as f32 / segs as f32) * std::f32::consts::TAU;
                                let a1 = ((s + 1) as f32 / segs as f32) * std::f32::consts::TAU;
                                let (o0, o1) = match ring {
                                    0 => (
                                        Vec3::new(a0.cos() * r, 0.0, a0.sin() * r),
                                        Vec3::new(a1.cos() * r, 0.0, a1.sin() * r),
                                    ),
                                    1 => (
                                        Vec3::new(a0.cos() * r, a0.sin() * r, 0.0),
                                        Vec3::new(a1.cos() * r, a1.sin() * r, 0.0),
                                    ),
                                    _ => (
                                        Vec3::new(0.0, a0.cos() * r, a0.sin() * r),
                                        Vec3::new(0.0, a1.cos() * r, a1.sin() * r),
                                    ),
                                };
                                if let (Some(p0), Some(p1)) =
                                    (project(origin + o0), project(origin + o1))
                                {
                                    dl.add_line(p0, p1, col, 1.2);
                                }
                            }
                        }
                    }

                    let origin_w = state.scene.world_position(sel_id);
                    let dist = (origin_w - state.camera.position).length().max(0.5);
                    let axis_len = (dist * 0.16).clamp(0.18, 2.2);
                    let ent_scale = state
                        .scene
                        .entities
                        .iter()
                        .find(|e| e.id == sel_id)
                        .map(|e| e.scale)
                        .unwrap_or(Vec3::ONE);
                    let ent_rot_q = glam::Quat::from_euler(
                        glam::EulerRot::YXZ,
                        ent_rot.y.to_radians(),
                        ent_rot.x.to_radians(),
                        ent_rot.z.to_radians(),
                    );

                    if let Some(p0) = project(origin_w) {
                        let local_axes = [
                            (Vec3::X, im_col32(235, 76, 76, 255)),
                            (Vec3::Y, im_col32(82, 214, 102, 255)),
                            (Vec3::Z, im_col32(76, 152, 245, 255)),
                        ];
                        let axes: [(Vec3, u32); 3] = match state.active_tool {
                            TransformTool::Rotate | TransformTool::Scale => [
                                (ent_rot_q * local_axes[0].0, local_axes[0].1),
                                (ent_rot_q * local_axes[1].0, local_axes[1].1),
                                (ent_rot_q * local_axes[2].0, local_axes[2].1),
                            ],
                            _ => local_axes,
                        };
                        let mut hovered_axis: Option<usize> = None;

                        if state.active_tool == TransformTool::Rotate {
                            // Draw 3 true 3D orthogonal rotation rings oriented with the entity
                            let ring_r = axis_len * 0.92;
                            let segs = 36usize;
                            let ring_basis = [
                                (axes[1].0, axes[2].0, axes[0].1), // X-rot ring (YZ plane)
                                (axes[0].0, axes[2].0, axes[1].1), // Y-rot ring (XZ plane)
                                (axes[0].0, axes[1].0, axes[2].1), // Z-rot ring (XY plane)
                            ];
                            for (idx, (u, v, base_col)) in ring_basis.iter().enumerate() {
                                let active = state.active_gizmo_axis == Some(idx);
                                let mut ring_hovered = false;
                                let mut pts: Vec<Option<Vec2>> = Vec::with_capacity(segs + 1);
                                for s in 0..=segs {
                                    let a = (s as f32 / segs as f32) * std::f32::consts::TAU;
                                    let p_w = origin_w + (*u * a.cos() + *v * a.sin()) * ring_r;
                                    pts.push(project(p_w));
                                }
                                for s in 0..segs {
                                    if let (Some(pa), Some(pb)) = (pts[s], pts[s + 1])
                                        && seg_dist(mouse, pa, pb) < 9.0
                                    {
                                        ring_hovered = true;
                                    }
                                }
                                if ring_hovered && hovered_axis.is_none() {
                                    hovered_axis = Some(idx);
                                }
                                let is_hov =
                                    hovered_axis == Some(idx) && state.active_gizmo_axis.is_none();
                                let col = if active || is_hov {
                                    im_col32(252, 224, 92, 255)
                                } else {
                                    *base_col
                                };
                                let thick = if active || is_hov { 3.5 } else { 2.2 };
                                let dl = ctx.current_draw_list_mut();
                                for s in 0..segs {
                                    if let (Some(pa), Some(pb)) = (pts[s], pts[s + 1]) {
                                        dl.add_line(pa, pb, col, thick);
                                    }
                                }
                            }
                        } else {
                            let scale_base = ent_scale.max_element().max(0.5);
                            for (idx, (dir_w, base_col)) in axes.iter().enumerate() {
                                let len_w = if state.active_tool == TransformTool::Scale {
                                    let s_comp = [ent_scale.x, ent_scale.y, ent_scale.z][idx];
                                    axis_len * (s_comp / scale_base).clamp(0.55, 1.85)
                                } else {
                                    axis_len
                                };
                                if let Some(p1) = project(origin_w + *dir_w * len_w) {
                                    let d = seg_dist(mouse, p0, p1);
                                    if d < 12.0 && hovered_axis.is_none() {
                                        hovered_axis = Some(idx);
                                    }
                                    let active = state.active_gizmo_axis == Some(idx);
                                    let is_hov = hovered_axis == Some(idx)
                                        && state.active_gizmo_axis.is_none();
                                    let col = if active || is_hov {
                                        im_col32(252, 224, 92, 255)
                                    } else {
                                        *base_col
                                    };
                                    let dl = ctx.current_draw_list_mut();
                                    dl.add_line(
                                        p0,
                                        p1,
                                        col,
                                        if active || is_hov { 4.0 } else { 3.0 },
                                    );
                                    if state.active_tool == TransformTool::Scale {
                                        dl.add_rect_filled_ex(
                                            Vec2::new(p1.x - 5.5, p1.y - 5.5),
                                            Vec2::new(p1.x + 5.5, p1.y + 5.5),
                                            col,
                                            1.5,
                                            rimgui::DrawFlags::NONE,
                                        );
                                    } else {
                                        let vx = p1.x - p0.x;
                                        let vy = p1.y - p0.y;
                                        let len = (vx * vx + vy * vy).sqrt().max(1.0);
                                        let ux = vx / len;
                                        let uy = vy / len;
                                        let tip = Vec2::new(p1.x + ux * 8.0, p1.y + uy * 8.0);
                                        let left = Vec2::new(p1.x - uy * 5.0, p1.y + ux * 5.0);
                                        let right = Vec2::new(p1.x + uy * 5.0, p1.y - ux * 5.0);
                                        dl.add_line(left, tip, col, 2.5);
                                        dl.add_line(right, tip, col, 2.5);
                                        dl.add_circle_filled(p1, 4.5, col);
                                    }
                                }
                            }
                        }

                        // Center pivot dot
                        ctx.current_draw_list_mut().add_circle_filled(
                            p0,
                            4.5,
                            im_col32(242, 242, 242, 255),
                        );

                        // Start drag if user clicked on a gizmo axis/ring
                        if state.viewport_hovered
                            && state.dragging_asset.is_none()
                            && ctx.io.mouse_clicked[ImMouseButton::Left as usize]
                            && let Some(ax) = hovered_axis
                        {
                            state.active_gizmo_axis = Some(ax);
                            state.gizmo_last_mouse = mouse;
                            gizmo_consumed_click = true;
                            action_push_undo = true;
                        }

                        // Apply active drag along selected axis/ring
                        if let Some(ax) = state.active_gizmo_axis
                            && ctx.io.mouse_down[ImMouseButton::Left as usize]
                        {
                            gizmo_consumed_click = true;
                            let delta_px = Vec2::new(
                                mouse.x - state.gizmo_last_mouse.x,
                                mouse.y - state.gizmo_last_mouse.y,
                            );
                            state.gizmo_last_mouse = mouse;
                            if state.active_tool == TransformTool::Rotate {
                                let axis_dir_w = axes[ax].0.normalize_or_zero();
                                let prev_m = Vec2::new(mouse.x - delta_px.x, mouse.y - delta_px.y);
                                let uv_prev = GVec2::new(
                                    (prev_m.x - vp_pos.x) / vw,
                                    (prev_m.y - vp_pos.y) / vh,
                                );
                                let uv_curr = GVec2::new(
                                    (mouse.x - vp_pos.x) / vw,
                                    (mouse.y - vp_pos.y) / vh,
                                );
                                let (ro_p, rd_p) = state.camera.screen_ray(uv_prev, vw / vh);
                                let (ro_c, rd_c) = state.camera.screen_ray(uv_curr, vw / vh);
                                let denom_p = rd_p.dot(axis_dir_w);
                                let denom_c = rd_c.dot(axis_dir_w);
                                let angle_rad = if denom_p.abs() > 0.12 && denom_c.abs() > 0.12 {
                                    // Exact ray-plane intersection: 1:1 cursor-locked rotation (zero flipping!)
                                    let tp = (origin_w - ro_p).dot(axis_dir_w) / denom_p;
                                    let tc = (origin_w - ro_c).dot(axis_dir_w) / denom_c;
                                    if tp > 0.01 && tc > 0.01 {
                                        let vp =
                                            ((ro_p + rd_p * tp) - origin_w).normalize_or_zero();
                                        let vc =
                                            ((ro_c + rd_c * tc) - origin_w).normalize_or_zero();
                                        let sin_a = vp.cross(vc).dot(axis_dir_w);
                                        let cos_a = vp.dot(vc).clamp(-1.0, 1.0);
                                        sin_a.atan2(cos_a)
                                    } else {
                                        0.0
                                    }
                                } else {
                                    // Edge-on ring fallback: consistent screen-space drag perpendicular to axis
                                    let right_c = state.camera.right();
                                    let up_c = state.camera.up();
                                    let drag_w = right_c * delta_px.x - up_c * delta_px.y;
                                    let to_cam =
                                        (state.camera.position - origin_w).normalize_or_zero();
                                    let slide_dir = to_cam.cross(axis_dir_w).normalize_or_zero();
                                    (drag_w.dot(slide_dir) * 0.008).clamp(-0.35, 0.35)
                                };
                                let angle_rad = angle_rad.clamp(-0.5, 0.5);
                                if angle_rad.abs() > 1e-5 {
                                    let local_ax = local_axes[ax].0;
                                    if let Some(ent) =
                                        state.scene.entities.iter_mut().find(|e| e.id == sel_id)
                                    {
                                        let next_q = (ent_rot_q
                                            * glam::Quat::from_axis_angle(local_ax, angle_rad))
                                        .normalize();
                                        let (y, x, z) = next_q.to_euler(glam::EulerRot::YXZ);
                                        ent.rotation_deg = Vec3::new(
                                            x.to_degrees(),
                                            y.to_degrees(),
                                            z.to_degrees(),
                                        );
                                        state.dirty = true;
                                    }
                                }
                            } else {
                                let dir_w = axes[ax].0;
                                let local_ax = local_axes[ax].0;
                                if let Some(p1) = project(origin_w + dir_w * axis_len) {
                                    let screen_vec = Vec2::new(p1.x - p0.x, p1.y - p0.y);
                                    let slen_sq =
                                        screen_vec.x * screen_vec.x + screen_vec.y * screen_vec.y;
                                    if slen_sq > 4.0 {
                                        let proj_t = (delta_px.x * screen_vec.x
                                            + delta_px.y * screen_vec.y)
                                            / slen_sq;
                                        let delta_w = proj_t * axis_len;
                                        if let Some(ent) =
                                            state.scene.entities.iter_mut().find(|e| e.id == sel_id)
                                        {
                                            match state.active_tool {
                                                TransformTool::Move | TransformTool::View => {
                                                    ent.position += dir_w * delta_w;
                                                }
                                                TransformTool::Scale => {
                                                    let next = ent.scale + local_ax * delta_w;
                                                    ent.scale = next.max(Vec3::splat(0.05));
                                                }
                                                TransformTool::Rotate => {}
                                            }
                                            state.dirty = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Corner Unity-style Orientation Triad (top-right of Viewport)
                let triad_c = Vec2::new(vp_pos.x + vw - 44.0, vp_pos.y + 44.0);
                let triad_len = 24.0_f32;
                let right_c = state.camera.right();
                let up_c = state.camera.up();
                let dl = ctx.current_draw_list_mut();
                dl.add_circle_filled(triad_c, 30.0, im_col32(28, 28, 28, 165));
                for (axis, col, label) in [
                    (Vec3::X, im_col32(235, 76, 76, 255), "X"),
                    (Vec3::Y, im_col32(82, 214, 102, 255), "Y"),
                    (Vec3::Z, im_col32(76, 152, 245, 255), "Z"),
                ] {
                    let px = axis.dot(right_c);
                    let py = -axis.dot(up_c);
                    let end = Vec2::new(triad_c.x + px * triad_len, triad_c.y + py * triad_len);
                    let dl = ctx.current_draw_list_mut();
                    dl.add_line(triad_c, end, col, 2.2);
                    dl.add_circle_filled(end, 6.0, col);
                    let atlas = ctx.fonts.clone();
                    ctx.current_draw_list_mut().add_text_with_atlas(
                        &atlas,
                        Vec2::new(end.x - 3.5, end.y - 7.0),
                        im_col32(18, 18, 18, 255),
                        label,
                    );
                }
                ctx.current_draw_list_mut().pop_clip_rect();
            }

            if state.viewport_hovered
                && !gizmo_consumed_click
                && state.dragging_asset.is_none()
                && !state.is_playing
                && ctx.io.mouse_clicked[ImMouseButton::Left as usize]
            {
                let uv = GVec2::new((mouse.x - vp_pos.x) / vw, (mouse.y - vp_pos.y) / vh);
                let (origin, dir) = state.camera.screen_ray(uv, vw / vh);
                state.selected_entity_id = state.scene.pick_entity(origin, dir);
            }
        }
    }
    ctx.end();
    ctx.pop_style_var(1);

    // 5. Panel: Inspector / Lighting
    let inspector_rect = i_rect;
    ctx.set_next_window_pos(i_rect.min, layout_cond);
    ctx.set_next_window_size(
        Vec2::new(i_rect.max.x - i_rect.min.x, i_rect.max.y - i_rect.min.y),
        layout_cond,
    );
    if ctx.begin_ex("Inspector", None, panel_flags) && begin_tab_bar(ctx, "##right_tabs") {
        if state.dragging_asset.is_some() && inspector_rect.contains(ctx.io.mouse_pos) {
            ctx.current_draw_list_mut().add_rect_ex(
                Vec2::new(inspector_rect.min.x + 1.0, inspector_rect.min.y + 1.0),
                Vec2::new(inspector_rect.max.x - 1.0, inspector_rect.max.y - 1.0),
                im_col32(75, 138, 200, 255),
                2.0,
                rimgui::DrawFlags::NONE,
                3.0,
            );
        }
        if begin_tab_item(ctx, "Inspector") {
            if let Some(sel_id) = state.selected_entity_id {
                let mut remove_mesh = false;
                let mut remove_rb = false;
                let mut remove_col = false;
                let mut remove_light = false;
                let mut remove_cam = false;
                let mut remove_script = false;
                let mut remove_audio = false;
                let mut remove_health = false;
                let mut remove_trigger = false;
                let mut remove_checkpoint = false;
                let mut remove_spawner = false;
                let mut remove_extra: Option<usize> = None;
                let mut align_cam = false;
                let mut preview_cam = false;

                if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id) {
                    text_disabled(ctx, &format!("Entity ID: #{:04}", ent.id));
                    ctx.same_line();
                    if checkbox(ctx, "Static", &mut ent.is_static) {
                        state.dirty = true;
                    }
                    if checkbox(ctx, "Visible", &mut ent.visible) {
                        state.dirty = true;
                    }
                    input_text_hint(ctx, "##ename", "Entity name", &mut ent.name, 64);
                    separator(ctx);

                    if collapsing_header_ex(ctx, "Transform", true) {
                        let mut pos = [ent.position.x, ent.position.y, ent.position.z];
                        if drag_float3(ctx, "Position", &mut pos, 0.05, -500.0, 500.0) {
                            ent.position = Vec3::from_array(pos);
                            state.dirty = true;
                        }
                        let mut rot = [ent.rotation_deg.x, ent.rotation_deg.y, ent.rotation_deg.z];
                        if drag_float3(ctx, "Rotation", &mut rot, 0.5, -360.0, 360.0) {
                            ent.rotation_deg = Vec3::from_array(rot);
                            state.dirty = true;
                        }
                        let mut scl = [ent.scale.x, ent.scale.y, ent.scale.z];
                        if drag_float3(ctx, "Scale", &mut scl, 0.05, 0.05, 100.0) {
                            ent.scale = Vec3::from_array(scl);
                            state.dirty = true;
                        }
                        if button(ctx, "Reset Transform") {
                            ent.position = Vec3::ZERO;
                            ent.rotation_deg = Vec3::ZERO;
                            ent.scale = Vec3::ONE;
                            action_push_undo = true;
                        }
                        ctx.same_line();
                        if button(ctx, "Snap Ground") {
                            ent.position.y = ent.scale.y * 0.5;
                            action_push_undo = true;
                        }
                    }

                    if ent.has_mesh_renderer {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Mesh Renderer", &mut keep, true) {
                            if let Some(path) = &ent.mesh_path {
                                text(ctx, &format!("Mesh: {path}"));
                            } else {
                                text(ctx, &format!("Mesh: {:?}", ent.mesh));
                            }
                        }
                        if !keep {
                            remove_mesh = true;
                        }
                        if collapsing_header_ex(ctx, "PBR Material Properties", true) {
                            if color_edit3(ctx, "Albedo", &mut ent.color) {
                                state.dirty = true;
                            }
                            if slider_float(ctx, "Roughness", &mut ent.roughness, 0.0, 1.0) {
                                state.dirty = true;
                            }
                            if slider_float(ctx, "Metallic", &mut ent.metallic, 0.0, 1.0) {
                                state.dirty = true;
                            }
                            if checkbox(ctx, "Normal Map", &mut ent.normal_map) {
                                state.dirty = true;
                            }
                            if slider_float(ctx, "AO", &mut ent.ao, 0.0, 1.0) {
                                state.dirty = true;
                            }
                            if small_button(ctx, "Mirror") {
                                ent.color = [0.96, 0.97, 0.99];
                                ent.metallic = 1.0;
                                ent.roughness = 0.04;
                                ent.normal_map = false;
                                action_push_undo = true;
                            }
                            ctx.same_line();
                            if small_button(ctx, "Gold") {
                                ent.color = [1.0, 0.78, 0.34];
                                ent.metallic = 1.0;
                                ent.roughness = 0.08;
                                ent.normal_map = false;
                                action_push_undo = true;
                            }
                            ctx.same_line();
                            if small_button(ctx, "Matte") {
                                ent.metallic = 0.0;
                                ent.roughness = 0.85;
                                action_push_undo = true;
                            }
                        }
                    }

                    if let Some(rb) = &mut ent.rigidbody {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Rigidbody", &mut keep, true) {
                            drag_float(ctx, "Mass", &mut rb.mass, 0.1, 0.01, 1000.0);
                            drag_float(ctx, "Drag", &mut rb.drag, 0.05, 0.0, 100.0);
                            checkbox(ctx, "Use Gravity", &mut rb.use_gravity);
                            checkbox(ctx, "Is Kinematic", &mut rb.is_kinematic);
                        }
                        if !keep {
                            remove_rb = true;
                        }
                    }

                    if let Some(col) = &mut ent.box_collider {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Box Collider", &mut keep, true) {
                            let mut sz = [col.size.x, col.size.y, col.size.z];
                            if drag_float3(ctx, "Size", &mut sz, 0.05, 0.05, 100.0) {
                                col.size = Vec3::from_array(sz);
                            }
                            checkbox(ctx, "Is Trigger", &mut col.is_trigger);
                        }
                        if !keep {
                            remove_col = true;
                        }
                    }

                    if let Some(lgt) = &mut ent.light {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Light", &mut keep, true) {
                            color_edit3(ctx, "Color", &mut lgt.color);
                            slider_float(ctx, "Intensity", &mut lgt.intensity, 0.0, 10.0);
                            drag_float(ctx, "Range", &mut lgt.range, 0.5, 0.1, 200.0);
                        }
                        if !keep {
                            remove_light = true;
                        }
                    }

                    if let Some(cam) = &mut ent.camera_component {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Camera", &mut keep, true) {
                            slider_float(ctx, "FOV", &mut cam.fov_deg, 15.0, 120.0);
                            checkbox(ctx, "Main Camera", &mut cam.is_main);
                            if small_button(ctx, "Align With View") {
                                align_cam = true;
                            }
                            ctx.same_line();
                            if small_button(ctx, "Preview View") {
                                preview_cam = true;
                            }
                        }
                        if !keep {
                            remove_cam = true;
                        }
                    }

                    if let Some(sc) = &mut ent.script {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Script", &mut keep, true) {
                            checkbox(ctx, "Enabled##sc", &mut sc.enabled);
                            input_text_hint(ctx, "##scname", "Script name", &mut sc.name, 64);
                        }
                        if !keep {
                            remove_script = true;
                        }
                    }

                    if let Some(au) = &mut ent.audio_source {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Audio Source", &mut keep, true) {
                            input_text_hint(ctx, "##auclip", "Clip path", &mut au.clip, 128);
                            slider_float(ctx, "Volume", &mut au.volume, 0.0, 1.0);
                            checkbox(ctx, "Loop", &mut au.looping);
                            checkbox(ctx, "Play On Awake", &mut au.play_on_awake);
                        }
                        if !keep {
                            remove_audio = true;
                        }
                    }

                    if let Some(health) = &mut ent.health {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Health", &mut keep, true) {
                            drag_float(ctx, "HP", &mut health.hp, 1.0, 0.0, 10000.0);
                            drag_float(ctx, "Max HP", &mut health.max_hp, 1.0, 1.0, 10000.0);
                            health.hp = health.hp.clamp(0.0, health.max_hp.max(1.0));
                            text_disabled(ctx, if health.alive { "Alive" } else { "Dead" });
                        }
                        if !keep {
                            remove_health = true;
                        }
                    }

                    if let Some(trigger) = &mut ent.trigger {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Trigger Volume", &mut keep, true) {
                            checkbox(ctx, "Enabled##trig", &mut trigger.enabled);
                            drag_float(
                                ctx,
                                "Damage / sec",
                                &mut trigger.damage_per_second,
                                0.5,
                                0.0,
                                500.0,
                            );
                            match &mut trigger.shape {
                                TriggerShape::Box { half_extents } => {
                                    let mut sz = [half_extents.x, half_extents.y, half_extents.z];
                                    if drag_float3(ctx, "Half Extents", &mut sz, 0.05, 0.05, 100.0)
                                    {
                                        *half_extents = Vec3::from_array(sz);
                                    }
                                }
                                TriggerShape::Sphere { radius } => {
                                    drag_float(ctx, "Radius", radius, 0.05, 0.05, 100.0);
                                }
                                TriggerShape::Capsule {
                                    radius,
                                    half_height,
                                } => {
                                    drag_float(ctx, "Radius", radius, 0.05, 0.05, 100.0);
                                    drag_float(ctx, "Half Height", half_height, 0.05, 0.0, 100.0);
                                }
                            }
                        }
                        if !keep {
                            remove_trigger = true;
                        }
                    }

                    if let Some(checkpoint) = &mut ent.checkpoint {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Checkpoint", &mut keep, true) {
                            let mut order = checkpoint.order as f32;
                            if drag_float(ctx, "Order", &mut order, 1.0, 0.0, 1000.0) {
                                checkpoint.order = order.max(0.0) as u32;
                            }
                            drag_float(
                                ctx,
                                "Radius",
                                &mut checkpoint.activation_radius,
                                0.1,
                                0.1,
                                100.0,
                            );
                            checkbox(ctx, "Enabled##cp", &mut checkpoint.enabled);
                            text_disabled(ctx, "Spawn uses this object's transform.");
                        }
                        if !keep {
                            remove_checkpoint = true;
                        }
                    }

                    if let Some(spawner) = &mut ent.spawner {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(ctx, "Spawner", &mut keep, true) {
                            checkbox(ctx, "Enabled##sp", &mut spawner.enabled);
                            drag_float(
                                ctx,
                                "Cooldown",
                                &mut spawner.cooldown_seconds,
                                0.05,
                                0.0,
                                60.0,
                            );
                            let mut max_active = spawner.max_active as f32;
                            if drag_float(ctx, "Max Active", &mut max_active, 1.0, 1.0, 100.0) {
                                spawner.max_active = max_active.max(1.0) as u32;
                            }
                            if spawner.waves.is_empty() {
                                spawner.add_wave(SpawnWave::new(
                                    "Wave",
                                    vec![SpawnEntry::new("Cube", 1)],
                                ));
                            }
                            if spawner.waves[0].entries.is_empty() {
                                spawner.waves[0].entries.push(SpawnEntry::new("Cube", 1));
                            }
                            input_text_hint(
                                ctx,
                                "##prefab",
                                "Prefab name",
                                &mut spawner.waves[0].entries[0].prefab_id,
                                64,
                            );
                            let mut count = spawner.waves[0].entries[0].count as f32;
                            if drag_float(ctx, "Count", &mut count, 1.0, 1.0, 100.0) {
                                spawner.waves[0].entries[0].count = count.max(1.0) as u32;
                            }
                        }
                        if !keep {
                            remove_spawner = true;
                        }
                    }

                    for (idx, comp_name) in ent.extra_components.iter().enumerate() {
                        separator(ctx);
                        let mut keep = true;
                        if collapsing_header_closable(
                            ctx,
                            &format!("{comp_name}##extra_{idx}"),
                            &mut keep,
                            false,
                        ) {
                            text_disabled(ctx, &format!("Component: {comp_name}"));
                        }
                        if !keep {
                            remove_extra = Some(idx);
                        }
                    }

                    if align_cam {
                        ent.position = state.camera.position;
                        ent.rotation_deg.y = state.camera.yaw.to_degrees();
                        ent.rotation_deg.x = state.camera.pitch.to_degrees();
                        if let Some(cam) = &mut ent.camera_component {
                            cam.fov_deg =
                                state.camera.fov_y_radians.to_degrees().clamp(15.0, 120.0);
                        }
                        action_push_undo = true;
                    }
                    if preview_cam && let Some(cam) = &ent.camera_component {
                        state.camera.position = ent.position;
                        state.camera.yaw = ent.rotation_deg.y.to_radians();
                        state.camera.pitch = ent.rotation_deg.x.to_radians();
                        state.camera.fov_y_radians = cam.fov_deg.clamp(15.0, 120.0).to_radians();
                        state.camera.is_2d = false;
                    }

                    separator(ctx);
                    let avail_w = ctx.get_content_region_avail().x;
                    let btn_w = 180.0_f32.min(avail_w.max(100.0));
                    let pad_x = ((avail_w - btn_w) * 0.5).max(0.0);
                    let cp = ctx.get_cursor_pos();
                    ctx.set_cursor_pos(Vec2::new(cp.x + pad_x, cp.y + 4.0));
                    if button(ctx, "   Add Component   ") {
                        state.add_comp_popup_open = !state.add_comp_popup_open;
                        if state.add_comp_popup_open {
                            state.component_search.clear();
                            state.add_comp_popup_pos =
                                Vec2::new(ctx.io.mouse_pos.x + 12.0, ctx.io.mouse_pos.y - 8.0);
                            just_opened_add_comp = true;
                        }
                    }
                }
                if remove_mesh
                    || remove_rb
                    || remove_col
                    || remove_light
                    || remove_cam
                    || remove_script
                    || remove_audio
                    || remove_health
                    || remove_trigger
                    || remove_checkpoint
                    || remove_spawner
                    || remove_extra.is_some()
                {
                    state.undo_stack.push(state.scene.clone());
                    if state.undo_stack.len() > 50 {
                        state.undo_stack.remove(0);
                    }
                    state.redo_stack.clear();
                    if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id) {
                        if remove_mesh {
                            ent.has_mesh_renderer = false;
                        }
                        if remove_rb {
                            ent.rigidbody = None;
                        }
                        if remove_col {
                            ent.box_collider = None;
                        }
                        if remove_light {
                            ent.light = None;
                        }
                        if remove_cam {
                            ent.camera_component = None;
                        }
                        if remove_script {
                            ent.script = None;
                        }
                        if remove_audio {
                            ent.audio_source = None;
                        }
                        if remove_health {
                            ent.health = None;
                        }
                        if remove_trigger {
                            ent.trigger = None;
                        }
                        if remove_checkpoint {
                            ent.checkpoint = None;
                        }
                        if remove_spawner {
                            ent.spawner = None;
                        }
                        if let Some(idx) = remove_extra
                            && idx < ent.extra_components.len()
                        {
                            ent.extra_components.remove(idx);
                        }
                    }
                    state.dirty = true;
                    state.console.push(ConsoleEntry {
                        level: LogLevel::Info,
                        message: "Removed component.".to_string(),
                    });
                }
            } else {
                text_disabled(ctx, "Select a GameObject in Hierarchy.");
            }
            if ctx.io.mouse_clicked[ImMouseButton::Right as usize]
                && inspector_rect.contains(ctx.io.mouse_pos)
            {
                ctx.open_popup("##inspector_ctx");
            }
            if ctx.begin_popup("##inspector_ctx") {
                if state.selected_entity_id.is_some() {
                    if menu_item(ctx, "Reset Transform", false) {
                        action_reset_transform = true;
                    }
                    if menu_item(ctx, "Snap to Ground", false) {
                        action_snap_ground = true;
                    }
                    if menu_item(ctx, "Duplicate (Ctrl+D)", false) {
                        action_duplicate = true;
                    }
                    separator(ctx);
                    for (lbl, key) in [
                        ("Add Mesh Renderer", "mesh"),
                        ("Add Rigidbody", "rigidbody"),
                        ("Add Box Collider", "collider"),
                        ("Add Light", "light"),
                        ("Add Camera", "camera"),
                        ("Add Script", "script"),
                        ("Add Audio Source", "audio"),
                    ] {
                        if menu_item(ctx, lbl, false) {
                            action_add_component = Some(key);
                        }
                    }
                } else {
                    if menu_item(ctx, "Create Empty", false) {
                        action_add_empty = true;
                    }
                    if menu_item(ctx, "Create Cube", false) {
                        action_add_cube = true;
                    }
                }
                ctx.end_popup();
            }
            end_tab_item(ctx);
        }
        if begin_tab_item(ctx, "Lighting") {
            color_edit3(ctx, "Sun Color", &mut state.scene.sun_color);
            color_edit3(ctx, "Ambient", &mut state.scene.ambient_color);
            color_edit3(ctx, "Sky / Fog", &mut state.scene.sky_color);
            let mut dir_changed = false;
            dir_changed |= slider_float(ctx, "Azimuth", &mut state.sun_azimuth_deg, 0.0, 360.0);
            dir_changed |= slider_float(ctx, "Elevation", &mut state.sun_elevation_deg, 5.0, 89.0);
            if dir_changed {
                let az = state.sun_azimuth_deg.to_radians();
                let el = state.sun_elevation_deg.to_radians();
                state.scene.sun_direction =
                    Vec3::new(el.cos() * az.cos(), -el.sin(), el.cos() * az.sin()).normalize();
            }
            separator(ctx);
            if small_button(ctx, "Noon") {
                state.sun_azimuth_deg = 215.0;
                state.sun_elevation_deg = 68.0;
                state.scene.sun_color = [1.0, 0.98, 0.94];
                state.scene.ambient_color = [0.16, 0.19, 0.24];
                state.scene.sky_color = [0.10, 0.14, 0.20];
            }
            ctx.same_line();
            if small_button(ctx, "Sunset") {
                state.sun_azimuth_deg = 255.0;
                state.sun_elevation_deg = 16.0;
                state.scene.sun_color = [1.0, 0.72, 0.42];
                state.scene.ambient_color = [0.18, 0.14, 0.18];
                state.scene.sky_color = [0.16, 0.10, 0.11];
            }
            ctx.same_line();
            if small_button(ctx, "Night") {
                state.sun_azimuth_deg = 300.0;
                state.sun_elevation_deg = 12.0;
                state.scene.sun_color = [0.58, 0.68, 0.95];
                state.scene.ambient_color = [0.08, 0.10, 0.16];
                state.scene.sky_color = [0.04, 0.05, 0.09];
            }
            end_tab_item(ctx);
        }
        end_tab_bar(ctx);
    }
    ctx.end();

    // Top-level Unity-style Add Component floating popup (all 37 components, 8 tabs!)
    if state.add_comp_popup_open {
        let pop_w = 460.0_f32;
        let pop_h = 340.0_f32;
        let pop_x = state
            .add_comp_popup_pos
            .x
            .clamp(8.0, (display.x - pop_w - 8.0).max(8.0));
        let pop_y = state
            .add_comp_popup_pos
            .y
            .clamp(8.0, (display.y - pop_h - 8.0).max(8.0));
        let pop_rect = Rect::from_coords(pop_x, pop_y, pop_x + pop_w, pop_y + pop_h);
        if (!just_opened_add_comp
            && (ctx.io.mouse_clicked[ImMouseButton::Left as usize]
                || ctx.io.mouse_clicked[ImMouseButton::Right as usize])
            && !pop_rect.contains(ctx.io.mouse_pos))
            || state.pressed_keys.contains(&KeyCode::Escape)
        {
            state.add_comp_popup_open = false;
        } else {
            let pop_flags = WindowFlags::NO_TITLE_BAR
                | WindowFlags::NO_RESIZE
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_COLLAPSE
                | WindowFlags::NO_SAVED_SETTINGS;
            ctx.set_next_window_pos(Vec2::new(pop_x, pop_y), Cond::ALWAYS);
            ctx.set_next_window_size(Vec2::new(pop_w, pop_h), Cond::ALWAYS);
            if ctx.begin_ex("##add_component_win", None, pop_flags) {
                input_text_hint(
                    ctx,
                    "##comp_search",
                    "Search components...",
                    &mut state.component_search,
                    48,
                );
                ctx.same_line();
                if small_button(ctx, "x##close_add_comp") {
                    state.add_comp_popup_open = false;
                }
                separator(ctx);
                let q = state.component_search.trim().to_lowercase();
                if begin_tab_bar(ctx, "##add_comp_tabs") {
                    let tabs: [(&str, &[(&str, &str)]); 8] = [
                        (
                            "All",
                            &[
                                ("Mesh Renderer", "mesh"),
                                ("Light", "light"),
                                ("Camera", "camera"),
                                ("Decal", "Decal"),
                                ("Particle Emitter", "Particle Emitter"),
                                ("Reflection Probe", "Reflection Probe"),
                                ("Light Probe Group", "Light Probe Group"),
                                ("Post Process Volume", "Post Process Volume"),
                                ("LOD Group", "LOD Group"),
                                ("Foliage Scatter", "Foliage Scatter"),
                                ("Rigidbody", "rigidbody"),
                                ("Box Collider", "collider"),
                                ("Trigger Volume", "Trigger Volume"),
                                ("Breakable", "Breakable"),
                                ("Spring Bone", "Spring Bone"),
                                ("Health", "Health"),
                                ("Character Stats", "Character Stats"),
                                ("Weapon", "Weapon"),
                                ("Projectile", "Projectile"),
                                ("Interaction", "Interaction"),
                                ("Spawner", "Spawner"),
                                ("Checkpoint", "Checkpoint"),
                                ("Pickup", "Pickup"),
                                ("Door", "Door"),
                                ("Waypoint Patrol", "Waypoint Patrol"),
                                ("Nav Agent", "Nav Agent"),
                                ("Nav Obstacle", "Nav Obstacle"),
                                ("Look At Constraint", "Look At Constraint"),
                                ("Audio Source", "audio"),
                                ("Audio Reverb Zone", "Audio Reverb Zone"),
                                ("Canvas", "Canvas"),
                                ("Rect Transform", "Rect Transform"),
                                ("Floating Text", "Floating Text"),
                                ("Animator", "Animator"),
                                ("Tag & Layer", "Tag & Layer"),
                                ("Script", "script"),
                                ("Network Identity", "Network Identity"),
                                ("Melee Weapon", "Melee Weapon"),
                                ("Shield", "Shield"),
                                ("Armor", "Armor"),
                                ("Status Effect", "Status Effect"),
                                ("Buff Stack", "Buff Stack"),
                                ("Damage Zone", "Damage Zone"),
                                ("Experience", "Experience"),
                                ("Skill Tree", "Skill Tree"),
                                ("Equipment Slots", "Equipment Slots"),
                                ("Merchant", "Merchant"),
                                ("Craft Station", "Craft Station"),
                                ("Loot Table", "Loot Table"),
                                ("Ladder", "Ladder"),
                                ("Grapple Point", "Grapple Point"),
                                ("Zipline", "Zipline"),
                                ("Teleporter", "Teleporter"),
                                ("Jump Pad", "Jump Pad"),
                                ("Moving Platform", "Moving Platform"),
                                ("Buoyancy", "Buoyancy"),
                                ("Wind Zone", "Wind Zone"),
                                ("Gravity Zone", "Gravity Zone"),
                                ("Force Field", "Force Field"),
                                ("Conveyor Belt", "Conveyor Belt"),
                                ("Spring Constraint", "Spring Constraint"),
                                ("Water Volume", "Water Volume"),
                                ("Volumetric Fog", "Volumetric Fog"),
                                ("Sky Box", "Sky Box"),
                                ("Sun & Moon", "Sun & Moon"),
                                ("Screen Shake", "Screen Shake"),
                                ("Depth of Field", "Depth of Field"),
                                ("Trail Renderer", "Trail Renderer"),
                                ("Line Renderer", "Line Renderer"),
                                ("Beam Effect", "Beam Effect"),
                                ("Lens Flare", "Lens Flare"),
                                ("Heat Distortion", "Heat Distortion"),
                                ("Hit Flash", "Hit Flash"),
                                ("Music Zone", "Music Zone"),
                                ("Footstep Surface", "Footstep Surface"),
                                ("Ambience Emitter", "Ambience Emitter"),
                                ("Voice Emitter", "Voice Emitter"),
                                ("Doppler Source", "Doppler Source"),
                                ("Audio Occluder", "Audio Occluder"),
                                ("Perception Sensor", "Perception Sensor"),
                                ("Stealth Cover", "Stealth Cover"),
                                ("Squad Leader", "Squad Leader"),
                                ("Behavior State", "Behavior State"),
                                ("Flee Zone", "Flee Zone"),
                                ("Alert Beacon", "Alert Beacon"),
                                ("Progress Bar", "Progress Bar"),
                                ("Tooltip", "Tooltip"),
                                ("Crosshair", "Crosshair"),
                                ("Minimap Marker", "Minimap Marker"),
                                ("Subtitle Cue", "Subtitle Cue"),
                                ("Prompt Badge", "Prompt Badge"),
                                ("Weather Zone", "Weather Zone"),
                                ("Day/Night Hook", "Day/Night Hook"),
                                ("Streaming Anchor", "Streaming Anchor"),
                                ("Save Anchor", "Save Anchor"),
                                ("Objective Marker", "Objective Marker"),
                                ("Secret Area", "Secret Area"),
                            ],
                        ),
                        (
                            "Render",
                            &[
                                ("Mesh Renderer", "mesh"),
                                ("Light", "light"),
                                ("Camera", "camera"),
                                ("Decal", "Decal"),
                                ("Particle Emitter", "Particle Emitter"),
                                ("Reflection Probe", "Reflection Probe"),
                                ("Light Probe Group", "Light Probe Group"),
                                ("Post Process Volume", "Post Process Volume"),
                                ("LOD Group", "LOD Group"),
                                ("Foliage Scatter", "Foliage Scatter"),
                                ("Water Volume", "Water Volume"),
                                ("Volumetric Fog", "Volumetric Fog"),
                                ("Sky Box", "Sky Box"),
                                ("Sun & Moon", "Sun & Moon"),
                                ("Screen Shake", "Screen Shake"),
                                ("Depth of Field", "Depth of Field"),
                                ("Trail Renderer", "Trail Renderer"),
                                ("Line Renderer", "Line Renderer"),
                                ("Beam Effect", "Beam Effect"),
                                ("Lens Flare", "Lens Flare"),
                                ("Heat Distortion", "Heat Distortion"),
                                ("Hit Flash", "Hit Flash"),
                            ],
                        ),
                        (
                            "Physics",
                            &[
                                ("Rigidbody", "rigidbody"),
                                ("Box Collider", "collider"),
                                ("Trigger Volume", "Trigger Volume"),
                                ("Breakable", "Breakable"),
                                ("Spring Bone", "Spring Bone"),
                                ("Buoyancy", "Buoyancy"),
                                ("Wind Zone", "Wind Zone"),
                                ("Gravity Zone", "Gravity Zone"),
                                ("Force Field", "Force Field"),
                                ("Conveyor Belt", "Conveyor Belt"),
                                ("Spring Constraint", "Spring Constraint"),
                            ],
                        ),
                        (
                            "Game",
                            &[
                                ("Health", "Health"),
                                ("Character Stats", "Character Stats"),
                                ("Weapon", "Weapon"),
                                ("Projectile", "Projectile"),
                                ("Interaction", "Interaction"),
                                ("Spawner", "Spawner"),
                                ("Checkpoint", "Checkpoint"),
                                ("Pickup", "Pickup"),
                                ("Door", "Door"),
                                ("Waypoint Patrol", "Waypoint Patrol"),
                                ("Melee Weapon", "Melee Weapon"),
                                ("Shield", "Shield"),
                                ("Armor", "Armor"),
                                ("Status Effect", "Status Effect"),
                                ("Buff Stack", "Buff Stack"),
                                ("Damage Zone", "Damage Zone"),
                                ("Experience", "Experience"),
                                ("Skill Tree", "Skill Tree"),
                                ("Equipment Slots", "Equipment Slots"),
                                ("Merchant", "Merchant"),
                                ("Craft Station", "Craft Station"),
                                ("Loot Table", "Loot Table"),
                                ("Ladder", "Ladder"),
                                ("Grapple Point", "Grapple Point"),
                                ("Zipline", "Zipline"),
                                ("Teleporter", "Teleporter"),
                                ("Jump Pad", "Jump Pad"),
                                ("Moving Platform", "Moving Platform"),
                            ],
                        ),
                        (
                            "AI",
                            &[
                                ("Nav Agent", "Nav Agent"),
                                ("Nav Obstacle", "Nav Obstacle"),
                                ("Look At Constraint", "Look At Constraint"),
                                ("Perception Sensor", "Perception Sensor"),
                                ("Stealth Cover", "Stealth Cover"),
                                ("Squad Leader", "Squad Leader"),
                                ("Behavior State", "Behavior State"),
                                ("Flee Zone", "Flee Zone"),
                                ("Alert Beacon", "Alert Beacon"),
                            ],
                        ),
                        (
                            "Audio",
                            &[
                                ("Audio Source", "audio"),
                                ("Audio Reverb Zone", "Audio Reverb Zone"),
                                ("Music Zone", "Music Zone"),
                                ("Footstep Surface", "Footstep Surface"),
                                ("Ambience Emitter", "Ambience Emitter"),
                                ("Voice Emitter", "Voice Emitter"),
                                ("Doppler Source", "Doppler Source"),
                                ("Audio Occluder", "Audio Occluder"),
                            ],
                        ),
                        (
                            "UI",
                            &[
                                ("Canvas", "Canvas"),
                                ("Rect Transform", "Rect Transform"),
                                ("Floating Text", "Floating Text"),
                                ("Animator", "Animator"),
                                ("Tag & Layer", "Tag & Layer"),
                                ("Progress Bar", "Progress Bar"),
                                ("Tooltip", "Tooltip"),
                                ("Crosshair", "Crosshair"),
                                ("Minimap Marker", "Minimap Marker"),
                                ("Subtitle Cue", "Subtitle Cue"),
                                ("Prompt Badge", "Prompt Badge"),
                            ],
                        ),
                        (
                            "Net",
                            &[
                                ("Script", "script"),
                                ("Network Identity", "Network Identity"),
                                ("Weather Zone", "Weather Zone"),
                                ("Day/Night Hook", "Day/Night Hook"),
                                ("Streaming Anchor", "Streaming Anchor"),
                                ("Save Anchor", "Save Anchor"),
                                ("Objective Marker", "Objective Marker"),
                                ("Secret Area", "Secret Area"),
                            ],
                        ),
                    ];
                    for (tab_name, items) in tabs {
                        if begin_tab_item(ctx, tab_name) {
                            let mut shown = 0usize;
                            for (lbl, key) in items {
                                if !q.is_empty() && !lbl.to_lowercase().contains(&q) {
                                    continue;
                                }
                                shown += 1;
                                if menu_item(ctx, lbl, false) {
                                    action_add_component = Some(key);
                                    state.add_comp_popup_open = false;
                                }
                            }
                            if shown == 0 {
                                text_disabled(ctx, "No matching components.");
                            }
                            end_tab_item(ctx);
                        }
                    }
                    end_tab_bar(ctx);
                }
            }
            ctx.end();
        }
    }

    // 6. Panel: Project | Console
    ctx.set_next_window_pos(p_rect.min, layout_cond);
    ctx.set_next_window_size(
        Vec2::new(p_rect.max.x - p_rect.min.x, p_rect.max.y - p_rect.min.y),
        layout_cond,
    );
    state.reset_layout = false;
    if ctx.begin_ex("Project", None, panel_flags) && begin_tab_bar(ctx, "##bottom_tabs") {
        if begin_tab_item(ctx, "Project") {
            input_text_hint(
                ctx,
                "##afilter",
                "Search assets...",
                &mut state.asset_filter,
                64,
            );
            let entries = if let Some(proj) = &state.project {
                list_asset_entries(&proj.root_dir)
            } else {
                vec![
                    (0, "scenes/".to_string()),
                    (0, "textures/".to_string()),
                    (0, "shaders/".to_string()),
                    (1, "MainScene.cairn".to_string()),
                    (2, "DefaultLit.mat".to_string()),
                    (4, "PlayerController.rs".to_string()),
                ]
            };
            let filter_l = state.asset_filter.to_lowercase();
            let card_w = 104.0_f32;
            let card_h = 88.0_f32;
            let spacing = 10.0_f32;
            let start_x = ctx.get_cursor_screen_pos().x;
            let row_w = ctx.get_content_region_avail().x.max(card_w);
            let cols = ((row_w + spacing) / (card_w + spacing)).floor().max(1.0) as usize;
            let mut drawn = 0usize;
            for (kind, name) in entries {
                if !filter_l.is_empty() && !name.to_lowercase().contains(&filter_l) {
                    continue;
                }
                if drawn > 0 && !drawn.is_multiple_of(cols) {
                    ctx.same_line_ex(0.0, spacing);
                }
                let pos = ctx.get_cursor_screen_pos();
                let card_max = Vec2::new(pos.x + card_w, pos.y + card_h);
                let clicked = rimgui::invisible_button(
                    ctx,
                    &format!("##asset_{drawn}_{name}"),
                    Vec2::new(card_w, card_h),
                    rimgui::ButtonFlags::NONE,
                );
                let hovered = Rect::from_coords(pos.x, pos.y, card_max.x, card_max.y)
                    .contains(ctx.io.mouse_pos);
                let is_dragged = state
                    .dragging_asset
                    .as_ref()
                    .is_some_and(|(dk, dn)| *dk == kind && dn == &name);

                if hovered && ctx.io.mouse_clicked[ImMouseButton::Left as usize] {
                    state.dragging_asset = Some((kind, name.clone()));
                }

                let bg = if is_dragged {
                    im_col32(54, 86, 118, 255)
                } else if hovered {
                    im_col32(68, 72, 80, 255)
                } else {
                    im_col32(44, 44, 44, 255)
                };
                let border = if is_dragged {
                    im_col32(96, 172, 240, 255)
                } else if hovered {
                    im_col32(75, 138, 200, 255)
                } else {
                    im_col32(62, 62, 62, 255)
                };
                let dl = ctx.current_draw_list_mut();
                dl.add_rect_filled_ex(pos, card_max, bg, 6.0, rimgui::DrawFlags::NONE);
                dl.add_rect_ex(pos, card_max, border, 6.0, rimgui::DrawFlags::NONE, 1.0);

                // Vector icon centered in upper half of card
                let cx = pos.x + card_w * 0.5;
                let cy = pos.y + 34.0;
                match kind {
                    0 => {
                        // Folder silhouette (Unity gray-amber)
                        let fc = im_col32(184, 188, 194, 255);
                        let fc_tab = im_col32(150, 154, 160, 255);
                        dl.add_rect_filled_ex(
                            Vec2::new(cx - 20.0, cy - 16.0),
                            Vec2::new(cx - 3.0, cy - 9.0),
                            fc_tab,
                            2.0,
                            rimgui::DrawFlags::NONE,
                        );
                        dl.add_rect_filled_ex(
                            Vec2::new(cx - 20.0, cy - 11.0),
                            Vec2::new(cx + 20.0, cy + 16.0),
                            fc,
                            3.0,
                            rimgui::DrawFlags::NONE,
                        );
                    }
                    1 => {
                        // Scene cube badge (Unity blue)
                        let top = im_col32(96, 172, 240, 255);
                        let side = im_col32(54, 118, 186, 255);
                        dl.add_rect_filled_ex(
                            Vec2::new(cx - 15.0, cy - 15.0),
                            Vec2::new(cx + 15.0, cy + 15.0),
                            side,
                            4.0,
                            rimgui::DrawFlags::NONE,
                        );
                        dl.add_rect_filled_ex(
                            Vec2::new(cx - 11.0, cy - 11.0),
                            Vec2::new(cx + 11.0, cy - 1.0),
                            top,
                            2.0,
                            rimgui::DrawFlags::NONE,
                        );
                    }
                    2 => {
                        // PBR Material sphere (warm amber with highlight)
                        dl.add_circle_filled(Vec2::new(cx, cy), 17.0, im_col32(214, 140, 74, 255));
                        dl.add_circle_filled(
                            Vec2::new(cx - 5.0, cy - 6.0),
                            5.0,
                            im_col32(252, 224, 185, 220),
                        );
                    }
                    4 => {
                        // Rust script page (mint-cyan)
                        dl.add_rect_filled_ex(
                            Vec2::new(cx - 13.0, cy - 16.0),
                            Vec2::new(cx + 13.0, cy + 16.0),
                            im_col32(226, 232, 238, 255),
                            3.0,
                            rimgui::DrawFlags::NONE,
                        );
                        dl.add_line(
                            Vec2::new(cx - 8.0, cy - 7.0),
                            Vec2::new(cx + 8.0, cy - 7.0),
                            im_col32(46, 178, 152, 255),
                            2.2,
                        );
                        dl.add_line(
                            Vec2::new(cx - 8.0, cy),
                            Vec2::new(cx + 6.0, cy),
                            im_col32(46, 178, 152, 255),
                            2.2,
                        );
                        dl.add_line(
                            Vec2::new(cx - 8.0, cy + 7.0),
                            Vec2::new(cx + 3.0, cy + 7.0),
                            im_col32(110, 128, 146, 255),
                            2.0,
                        );
                    }
                    _ => {
                        // Shader page (violet)
                        dl.add_rect_filled_ex(
                            Vec2::new(cx - 13.0, cy - 16.0),
                            Vec2::new(cx + 13.0, cy + 16.0),
                            im_col32(158, 126, 224, 255),
                            3.0,
                            rimgui::DrawFlags::NONE,
                        );
                    }
                }

                // Centered truncated label under icon
                let short = if name.len() > 13 {
                    format!("{}...", &name[..10])
                } else {
                    name.clone()
                };
                let tx = pos.x + ((card_w - short.len() as f32 * 6.5) * 0.5).max(5.0);
                let ty = pos.y + card_h - 22.0;
                let atlas = ctx.fonts.clone();
                ctx.current_draw_list_mut().add_text_with_atlas(
                    &atlas,
                    Vec2::new(tx, ty),
                    im_col32(226, 226, 226, 255),
                    &short,
                );
                if clicked && kind == 4 {
                    action_load_script = Some(name.clone());
                }
                let _ = start_x;
                drawn += 1;
            }
            end_tab_item(ctx);
        }
        if begin_tab_item(ctx, "Profiler") {
            let fps = state.time.fps();
            let ms = if fps > 0.1 { 1000.0 / fps } else { 0.0 };
            text(ctx, &format!("FPS: {fps:.1}  •  Frame: {ms:.2} ms"));
            let async_status = if state.is_compiling_script || state.is_exporting_game {
                "running"
            } else {
                "idle"
            };
            text_disabled(
                ctx,
                &format!(
                    "Workers: {}  •  Async Jobs: {async_status}",
                    state.worker_threads
                ),
            );
            plot_lines(
                ctx,
                "##frametimes",
                &state.frame_times,
                Some("Frame ms"),
                0.0,
                33.3,
                Vec2::new(ctx.get_content_region_avail().x.max(120.0), 68.0),
            );
            end_tab_item(ctx);
        }
        if begin_tab_item(ctx, "Timeline") {
            text(
                ctx,
                &format!(
                    "Time: {:.2}s  •  Tracks: {}",
                    state.timeline.current_time,
                    state.timeline.position_tracks.len()
                ),
            );
            if small_button(
                ctx,
                if state.timeline.playing {
                    "Pause"
                } else {
                    "Play"
                },
            ) {
                state.timeline.playing = !state.timeline.playing;
            }
            end_tab_item(ctx);
        }
        if begin_tab_item(ctx, "MCP") {
            text(ctx, "Headless MCP Server (cairn-mcp)");
            text_disabled(ctx, "Transport: stdio / JSON-RPC 2.0");
            text_colored(ctx, C_GREEN_OK, "● MCP: Ready");
            end_tab_item(ctx);
        }
        if begin_tab_item(ctx, "Console") {
            if small_button(ctx, "Clear") {
                action_clear_console = true;
            }
            separator(ctx);
            for entry in state.console.iter().rev().take(40).rev() {
                let (tag, col) = match entry.level {
                    LogLevel::Info => ("INFO", C_MUTED),
                    LogLevel::Ok => ("OK", C_GREEN_OK),
                    LogLevel::Warn => ("WARN", C_WARN),
                };
                text_colored(ctx, col, &format!("[{tag}] {}", entry.message));
            }
            end_tab_item(ctx);
        }
        end_tab_bar(ctx);
    }
    ctx.end();

    // Floating asset drag-and-drop preview & drop handler
    if let Some((dkind, dname)) = state.dragging_asset.clone() {
        let mouse = ctx.io.mouse_pos;
        let over_vp = vp_screen_rect.is_some_and(|r| r.contains(mouse));
        let over_insp = inspector_rect.contains(mouse);
        let hint = if over_vp {
            match dkind {
                4 => "Drop to attach script",
                2 => "Drop to apply material",
                5 => "Drop to spawn glTF mesh",
                6 => "Drop to assign WAV clip",
                _ => "Drop to spawn in Scene",
            }
        } else if over_insp {
            match dkind {
                4 => "Drop to attach to Selected",
                2 => "Drop to apply to Selected",
                6 => "Drop to assign WAV clip",
                5 => "Drop on Viewport to spawn mesh",
                _ => "Drop on Viewport to spawn",
            }
        } else {
            "Drag to Viewport or Inspector"
        };

        let preview_flags = WindowFlags::NO_TITLE_BAR
            | WindowFlags::NO_RESIZE
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_COLLAPSE
            | WindowFlags::NO_SCROLLBAR
            | WindowFlags::ALWAYS_AUTO_RESIZE
            | WindowFlags::NO_FOCUS_ON_APPEARING
            | WindowFlags::NO_INPUTS
            | WindowFlags::TOOLTIP;
        ctx.set_next_window_pos(Vec2::new(mouse.x + 14.0, mouse.y + 14.0), Cond::ALWAYS);
        if ctx.begin_ex("##asset_drag_preview", None, preview_flags) {
            text_colored(ctx, im_col32(96, 172, 240, 255), &dname);
            text_disabled(ctx, hint);
        }
        ctx.end();

        if !ctx.io.mouse_down[ImMouseButton::Left as usize] {
            state.dragging_asset = None;
            if let Some(vp) = vp_screen_rect
                && vp.contains(mouse)
            {
                let vw = (vp.max.x - vp.min.x).max(1.0);
                let vh = (vp.max.y - vp.min.y).max(1.0);
                let uv = GVec2::new((mouse.x - vp.min.x) / vw, (mouse.y - vp.min.y) / vh);
                let (origin, dir) = state.camera.screen_ray(uv, vw / vh);
                let hit_ent = state.scene.pick_entity(origin, dir);
                let ground_pos = if dir.y < -0.001 {
                    let t = (-origin.y / dir.y).clamp(1.0, 40.0);
                    let p = origin + dir * t;
                    Vec3::new(p.x, 0.5, p.z)
                } else {
                    origin + dir * 6.0
                };
                match dkind {
                    5 => {
                        let path = resolve_project_path(state.project.as_ref(), &dname);
                        match cairn_render::gltf_import::import_gltf_file(&path) {
                            Ok(mesh) => {
                                let stem = asset_stem_name(&dname);
                                let id = state.scene.add_cube(stem.clone(), ground_pos);
                                if let Some(ent) =
                                    state.scene.entities.iter_mut().find(|e| e.id == id)
                                {
                                    ent.mesh_path = Some(path.display().to_string());
                                }
                                state.selected_entity_id = Some(id);
                                action_push_undo = true;
                                state.log(
                                    LogLevel::Ok,
                                    format!(
                                        "Spawned glTF '{stem}' ({} tris) at ({:.1}, {:.1}, {:.1}).",
                                        mesh.indices.len() / 3,
                                        ground_pos.x,
                                        ground_pos.y,
                                        ground_pos.z
                                    ),
                                );
                            }
                            Err(err) => {
                                state.log(
                                    LogLevel::Warn,
                                    format!("glTF '{}' failed: {err:#}", path.display()),
                                );
                            }
                        }
                    }
                    6 => {
                        let path = resolve_project_path(state.project.as_ref(), &dname);
                        let target_id = hit_ent.or(state.selected_entity_id);
                        if let Some(tid) = target_id
                            && let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == tid)
                        {
                            let ename = ent.name.clone();
                            let clip = path.display().to_string();
                            ent.audio_source
                                .get_or_insert_with(AudioSourceComponent::default)
                                .clip = clip.clone();
                            if let Some(source) = ent.audio_source.as_mut() {
                                source.play_on_awake = true;
                            }
                            state.selected_entity_id = Some(tid);
                            action_push_undo = true;
                            state.log(
                                LogLevel::Ok,
                                format!("Assigned clip '{clip}' to '{ename}'."),
                            );
                        } else {
                            state.log(
                                LogLevel::Info,
                                "Drop the WAV onto an entity to set its Audio Source clip."
                                    .to_string(),
                            );
                        }
                    }
                    4 => {
                        let target_id = hit_ent.or(state.selected_entity_id);
                        if let Some(tid) = target_id
                            && let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == tid)
                        {
                            let stem = asset_stem_name(&dname);
                            let ename = ent.name.clone();
                            ent.script = Some(ScriptComponent {
                                name: stem.clone(),
                                enabled: true,
                            });
                            state.selected_entity_id = Some(tid);
                            action_push_undo = true;
                            state.log(
                                LogLevel::Ok,
                                format!("Attached script '{stem}' to '{ename}'."),
                            );
                        }
                    }
                    2 => {
                        let target_id = hit_ent.or(state.selected_entity_id);
                        if let Some(tid) = target_id
                            && let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == tid)
                        {
                            let ename = ent.name.clone();
                            ent.has_mesh_renderer = true;
                            ent.roughness = 0.25;
                            ent.metallic = 0.85;
                            ent.color = [0.85, 0.72, 0.52];
                            state.selected_entity_id = Some(tid);
                            action_push_undo = true;
                            state.log(
                                LogLevel::Ok,
                                format!("Applied material '{dname}' to '{ename}'."),
                            );
                        }
                    }
                    _ => {
                        let stem = asset_stem_name(&dname);
                        let id = state.scene.add_cube(stem.clone(), ground_pos);
                        state.selected_entity_id = Some(id);
                        action_push_undo = true;
                        state.log(
                            LogLevel::Ok,
                            format!(
                                "Spawned '{stem}' at ({:.1}, {:.1}, {:.1}).",
                                ground_pos.x, ground_pos.y, ground_pos.z
                            ),
                        );
                    }
                }
            } else if over_insp
                && let Some(sel_id) = state.selected_entity_id
                && let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id)
            {
                let ename = ent.name.clone();
                match dkind {
                    6 => {
                        let path = resolve_project_path(state.project.as_ref(), &dname);
                        let clip = path.display().to_string();
                        ent.audio_source
                            .get_or_insert_with(AudioSourceComponent::default)
                            .clip = clip.clone();
                        action_push_undo = true;
                        state.log(
                            LogLevel::Ok,
                            format!("Assigned clip '{clip}' to '{ename}'."),
                        );
                    }
                    5 => {
                        state.log(
                            LogLevel::Info,
                            format!("Drop '{dname}' onto the 3D Viewport to spawn the mesh."),
                        );
                    }
                    4 => {
                        let stem = asset_stem_name(&dname);
                        ent.script = Some(ScriptComponent {
                            name: stem.clone(),
                            enabled: true,
                        });
                        action_push_undo = true;
                        state.log(
                            LogLevel::Ok,
                            format!("Attached script '{stem}' to '{ename}'."),
                        );
                    }
                    2 => {
                        ent.has_mesh_renderer = true;
                        ent.roughness = 0.25;
                        ent.metallic = 0.85;
                        ent.color = [0.85, 0.72, 0.52];
                        action_push_undo = true;
                        state.log(
                            LogLevel::Ok,
                            format!("Applied material '{dname}' to '{ename}'."),
                        );
                    }
                    _ => {
                        state.log(
                            LogLevel::Info,
                            format!("Drop '{dname}' onto the 3D Viewport to spawn."),
                        );
                    }
                }
            }
        }
    }

    // Unity-style Preferences / Project Settings top-level window
    if state.prefs_open {
        let ctx = &mut state.im_ctx;
        let win_w = 680.0_f32.min(display.x - 40.0);
        let win_h = 460.0_f32.min(display.y - 80.0);
        ctx.set_next_window_pos(
            Vec2::new((display.x - win_w) * 0.5, (display.y - win_h) * 0.5),
            Cond::APPEARING,
        );
        ctx.set_next_window_size(Vec2::new(win_w, win_h), Cond::APPEARING);
        let mut keep_open = true;
        if ctx.begin_ex(
            "Preferences & Project Settings",
            Some(&mut keep_open),
            WindowFlags::NO_COLLAPSE,
        ) {
            ctx.set_next_item_width(220.0);
            input_text_hint(
                ctx,
                "##prefs_search",
                "Search settings...",
                &mut state.prefs_search,
                64,
            );
            ctx.same_line_ex(0.0, 12.0);
            if button(ctx, "Save") {
                state.prefs_general.validate();
                state.prefs_graphics.validate();
                state.prefs_input.validate();
                state.prefs_physics.validate();
                state.prefs_audio.validate();
                state.prefs_scripting.validate();
                match state
                    .prefs_index
                    .save_json(prefs_store::PreferencesIndex::default_path())
                {
                    Ok(()) => state.console.push(ConsoleEntry {
                        level: LogLevel::Ok,
                        message: "Saved editor preferences.".to_string(),
                    }),
                    Err(err) => state.console.push(ConsoleEntry {
                        level: LogLevel::Warn,
                        message: format!("Prefs save error: {err}"),
                    }),
                }
            }
            ctx.same_line_ex(0.0, 8.0);
            if button(ctx, "Reset Category") {
                match state.prefs_index.active_category {
                    prefs_store::PrefsCategory::General => state.prefs_general.reset_defaults(),
                    prefs_store::PrefsCategory::Graphics => state.prefs_graphics.reset_defaults(),
                    prefs_store::PrefsCategory::Input => state.prefs_input.reset_defaults(),
                    prefs_store::PrefsCategory::Physics => state.prefs_physics.reset_defaults(),
                    prefs_store::PrefsCategory::Audio => state.prefs_audio.reset_defaults(),
                    prefs_store::PrefsCategory::Scripting => {
                        state.prefs_scripting = prefs_scripting::ScriptingPrefs::default();
                    }
                    _ => {}
                }
                state.console.push(ConsoleEntry {
                    level: LogLevel::Info,
                    message: "Reset preferences category to defaults.".to_string(),
                });
            }
            separator(ctx);

            let cats = state.prefs_index.search_categories(&state.prefs_search);
            for (i, cat) in cats.into_iter().enumerate() {
                if i > 0 {
                    ctx.same_line_ex(0.0, 4.0);
                }
                let active = state.prefs_index.active_category == cat;
                let lbl = if active {
                    format!("[{}]", cat.label())
                } else {
                    cat.label().to_string()
                };
                if small_button(ctx, &lbl) {
                    state.prefs_index.active_category = cat;
                }
            }
            separator(ctx);

            text_disabled(ctx, state.prefs_index.active_category.description());
            ctx.dummy(Vec2::new(0.0, 6.0));

            match state.prefs_index.active_category {
                prefs_store::PrefsCategory::General => {
                    checkbox(
                        ctx,
                        "Auto Save Enabled",
                        &mut state.prefs_general.auto_save_enabled,
                    );
                    checkbox(
                        ctx,
                        "Reopen Last Scene",
                        &mut state.prefs_general.reopen_last_scene,
                    );
                    checkbox(
                        ctx,
                        "Confirm on Quit",
                        &mut state.prefs_general.confirm_on_quit,
                    );
                    checkbox(ctx, "Show Tooltips", &mut state.prefs_general.show_tooltips);
                    checkbox(
                        ctx,
                        "Show Gizmo Icons",
                        &mut state.prefs_general.show_gizmo_icons,
                    );
                    checkbox(
                        ctx,
                        "Show Collab Cameras",
                        &mut state.prefs_general.show_collab_cameras,
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "Auto-Save: {}s  •  Undo Limit: {}  •  Locale: {}",
                            state.prefs_general.auto_save_interval_secs,
                            state.prefs_general.undo_history_limit,
                            state.prefs_general.locale
                        ),
                    );
                }
                prefs_store::PrefsCategory::Graphics => {
                    checkbox(
                        ctx,
                        "Show Infinite Editor Grid (hidden in Play Mode)",
                        &mut state.prefs_graphics.show_infinite_grid,
                    );
                    slider_float(
                        ctx,
                        "Grid Opacity",
                        &mut state.prefs_graphics.grid_opacity,
                        0.05,
                        1.0,
                    );
                    checkbox(
                        ctx,
                        "Contact Ambient Occlusion",
                        &mut state.prefs_graphics.contact_ao_enabled,
                    );
                    checkbox(ctx, "VSync", &mut state.prefs_graphics.vsync);
                    slider_float(
                        ctx,
                        "Exposure",
                        &mut state.prefs_graphics.exposure,
                        0.2,
                        4.0,
                    );
                    slider_float(
                        ctx,
                        "Field of View (deg)",
                        &mut state.prefs_graphics.field_of_view_deg,
                        25.0,
                        110.0,
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "Shadow Quality: {} ({} taps)  •  Mirror Bounces: {}",
                            state.prefs_graphics.shadow_quality.label(),
                            state.prefs_graphics.shadow_quality.tap_count(),
                            state.prefs_graphics.mirror_bounces
                        ),
                    );
                }
                prefs_store::PrefsCategory::Input => {
                    slider_float(
                        ctx,
                        "Fly Speed",
                        &mut state.prefs_input.fly_speed,
                        1.0,
                        30.0,
                    );
                    slider_float(
                        ctx,
                        "Boost Multiplier",
                        &mut state.prefs_input.boost_multiplier,
                        1.0,
                        8.0,
                    );
                    slider_float(
                        ctx,
                        "Mouse Sensitivity",
                        &mut state.prefs_input.mouse_sensitivity,
                        0.1,
                        5.0,
                    );
                    checkbox(ctx, "Invert Y Axis", &mut state.prefs_input.invert_y);
                    checkbox(
                        ctx,
                        "Lock Cursor on RMB Look",
                        &mut state.prefs_input.lock_cursor_on_rmb,
                    );
                    separator(ctx);
                    for kb in &state.prefs_input.keybinds {
                        text_disabled(ctx, &format!("{}  ->  {}", kb.action, kb.binding));
                    }
                }
                prefs_store::PrefsCategory::Physics => {
                    drag_float3(
                        ctx,
                        "Gravity",
                        &mut state.prefs_physics.gravity,
                        0.1,
                        -50.0,
                        50.0,
                    );
                    slider_float(
                        ctx,
                        "Default Friction",
                        &mut state.prefs_physics.default_friction,
                        0.0,
                        1.0,
                    );
                    slider_float(
                        ctx,
                        "Default Restitution",
                        &mut state.prefs_physics.default_restitution,
                        0.0,
                        1.0,
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "Fixed Timestep: {} Hz ({:.4}s)  •  Max Substeps: {}  •  Solver Iters: {}",
                            state.prefs_physics.fixed_timestep_hz,
                            state.prefs_physics.fixed_dt(),
                            state.prefs_physics.max_substeps,
                            state.prefs_physics.solver_iterations
                        ),
                    );
                }
                prefs_store::PrefsCategory::Audio => {
                    checkbox(ctx, "Mute All Audio", &mut state.prefs_audio.muted);
                    slider_float(
                        ctx,
                        "Master Volume",
                        &mut state.prefs_audio.master_volume,
                        0.0,
                        2.0,
                    );
                    slider_float(
                        ctx,
                        "Music Volume",
                        &mut state.prefs_audio.music_volume,
                        0.0,
                        2.0,
                    );
                    slider_float(
                        ctx,
                        "SFX Volume",
                        &mut state.prefs_audio.sfx_volume,
                        0.0,
                        2.0,
                    );
                    slider_float(
                        ctx,
                        "Voice Volume",
                        &mut state.prefs_audio.voice_volume,
                        0.0,
                        2.0,
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "Sample Rate: {} Hz  •  Buffer: {} frames (~{:.1} ms)  •  Max Voices: {}",
                            state.prefs_audio.sample_rate,
                            state.prefs_audio.buffer_frames,
                            state.prefs_audio.estimated_latency_ms(),
                            state.prefs_audio.max_voices
                        ),
                    );
                }
                prefs_store::PrefsCategory::Scripting => {
                    checkbox(
                        ctx,
                        "Auto Build on Save",
                        &mut state.prefs_scripting.auto_build_on_save,
                    );
                    checkbox(
                        ctx,
                        "Hot Reload Enabled",
                        &mut state.prefs_scripting.hot_reload_enabled,
                    );
                    checkbox(
                        ctx,
                        "Async Background Compile",
                        &mut state.prefs_scripting.async_compile,
                    );
                    checkbox(
                        ctx,
                        "Encrypt Exports (.cepak + .carin)",
                        &mut state.prefs_scripting.encrypt_exports,
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "Edition: {}  •  Opt: {}  •  Cipher: {}",
                            state.prefs_scripting.rust_edition,
                            state.prefs_scripting.opt_level.label(),
                            state.prefs_scripting.cipher_suite_label
                        ),
                    );
                }
                prefs_store::PrefsCategory::Appearance => {
                    text(ctx, "Theme & Editor Styling");
                    text_disabled(ctx, "Active UI: rimgui 0.2.0 • Unity Dark Palette");
                }
                prefs_store::PrefsCategory::Project => {
                    text(ctx, &format!("Scene: {}", state.scene.name));
                    text_disabled(
                        ctx,
                        &format!(
                            "Entities: {}  •  Worker Threads: {}  •  Async Export: Double-AEAD",
                            state.scene.entities.len(),
                            state.worker_threads
                        ),
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "Export Key Policy: {}",
                            state.prefs_scripting.cipher_suite_label
                        ),
                    );
                }
            }
        }
        ctx.end();
        if !keep_open {
            state.prefs_open = false;
        }
    }

    // Apply deferred actions
    if action_push_undo {
        state.push_undo();
    }
    if action_save {
        state.save_scene();
    }
    if action_export_game {
        state.export_game_bundle();
    }
    if action_new_script {
        state.new_rust_script();
    }
    if action_save_script {
        state.save_rust_script();
    }
    if action_compile_script {
        state.compile_rust_script();
    }
    if let Some(script_name) = action_load_script {
        state.load_rust_script(&script_name);
        state.center_tab = CenterTab::Code;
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
    if action_delete_selected && let Some(sel_id) = state.selected_entity_id {
        state.push_undo();
        let removed = state.scene.delete_entity_recursive(sel_id);
        state.selected_entity_id = state.scene.entities.first().map(|e| e.id);
        state.log(
            LogLevel::Info,
            format!("Deleted GameObject id={sel_id} ({removed} total)."),
        );
    }
    if action_reset_transform
        && let Some(sel_id) = state.selected_entity_id
        && let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id)
    {
        ent.position = Vec3::ZERO;
        ent.rotation_deg = Vec3::ZERO;
        ent.scale = Vec3::ONE;
        state.push_undo();
    }
    if action_snap_ground
        && let Some(sel_id) = state.selected_entity_id
        && let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id)
    {
        ent.position.y = ent.scale.y * 0.5;
        state.push_undo();
    }
    if action_clear_console {
        state.console.clear();
    }
    if action_focus_selected {
        state.focus_selected();
    }
    if action_frame_scene {
        state.frame_scene();
    }
    if action_toggle_play {
        if state.is_playing {
            state.exit_play_mode();
        } else {
            state.enter_play_mode();
        }
    }
    if action_step {
        state.physics.step(&mut state.scene, 1.0 / 60.0);
        state.log(LogLevel::Info, "Stepped 1 physics frame.");
    }
    if action_reset_scene {
        state.push_undo();
        state.scene = Scene::default_demo();
        state.selected_entity_id = state
            .scene
            .entities
            .iter()
            .find(|e| e.id == 4)
            .map(|e| e.id);
        state.log(LogLevel::Info, "Reset to Default Demo Scene.");
    }
    if action_add_cube {
        state.push_undo();
        let n = state.scene.entities.len() + 1;
        let id = state
            .scene
            .add_cube(format!("Cube ({n})"), Vec3::new(0.0, 2.5, 0.0));
        state.selected_entity_id = Some(id);
        state.log(LogLevel::Ok, format!("Created Cube ({n}) [id={id}]."));
    }
    if action_add_empty {
        state.push_undo();
        let n = state.scene.entities.len() + 1;
        let id = state.scene.add_empty(format!("GameObject ({n})"), None);
        state.selected_entity_id = Some(id);
    }
    if action_add_light {
        state.push_undo();
        let n = state.scene.entities.len() + 1;
        let id = state.scene.add_empty(format!("Point Light ({n})"), None);
        if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == id) {
            ent.position = Vec3::new(0.0, 3.0, 0.0);
            ent.light = Some(LightComponent::default());
        }
        state.selected_entity_id = Some(id);
    }
    if action_add_camera {
        state.push_undo();
        let n = state.scene.entities.len() + 1;
        let id = state.scene.add_empty(format!("Camera ({n})"), None);
        if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == id) {
            ent.position = state.camera.position;
            ent.camera_component = Some(CameraComponent::default());
        }
        state.selected_entity_id = Some(id);
    }
    if action_spawn_cairn {
        state.push_undo();
        state.scene.spawn_procedural_cairn(2.5, 0.0, 42);
        state.log(LogLevel::Ok, "Spawned Procedural Cairn stack.");
    }
    if let Some(key) = action_add_component
        && let Some(sel_id) = state.selected_entity_id
    {
        state.push_undo();
        let name = state
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == sel_id)
            .map(|ent| {
                match key {
                    "mesh" => ent.has_mesh_renderer = true,
                    "rigidbody" => {
                        ent.rigidbody
                            .get_or_insert_with(RigidbodyComponent::default);
                    }
                    "collider" => {
                        ent.box_collider
                            .get_or_insert_with(BoxColliderComponent::default);
                    }
                    "light" => {
                        ent.light.get_or_insert_with(LightComponent::default);
                    }
                    "camera" => {
                        ent.camera_component
                            .get_or_insert_with(CameraComponent::default);
                    }
                    "script" => {
                        ent.script.get_or_insert_with(ScriptComponent::default);
                    }
                    "audio" => {
                        ent.audio_source
                            .get_or_insert_with(AudioSourceComponent::default);
                    }
                    "Health" => {
                        ent.health.get_or_insert_with(HealthComponent::default);
                    }
                    "Trigger Volume" => {
                        ent.trigger
                            .get_or_insert_with(TriggerVolumeComponent::default);
                    }
                    "Checkpoint" => {
                        let id = ent.id;
                        let pos = ent.position;
                        ent.checkpoint.get_or_insert_with(|| {
                            CheckpointComponent::new(id, 1, SpawnTransform::from_position(pos))
                                .with_radius(2.0)
                        });
                    }
                    "Spawner" => {
                        let origin = ent.position;
                        ent.spawner.get_or_insert_with(|| {
                            let mut spawner = SpawnerComponent::default().with_origin(origin);
                            spawner
                                .add_wave(SpawnWave::new("Wave", vec![SpawnEntry::new("Cube", 3)]));
                            spawner
                        });
                    }
                    other => {
                        let s = other.to_string();
                        if !ent.extra_components.contains(&s) {
                            ent.extra_components.push(s);
                        }
                    }
                }
                ent.name.clone()
            });
        if let Some(n) = name {
            state.log(LogLevel::Ok, format!("Added '{key}' to '{n}'."));
        }
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = parse_cli_args();
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = CairnEditorApp {
        project_arg: cli.project,
        screenshot_arg: cli.screenshot,
        collab_addr: cli.collab_addr,
        collab_room: cli.collab_room,
        collab_name: cli.collab_name,
        state: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{asset_stem_name, build_hierarchy_rows, classify_asset_kind};
    use cairn_scene::{Scene, resolve_player_collision};

    use std::collections::HashSet;

    #[test]
    fn build_hierarchy_rows_respects_collapse_and_filter() {
        let mut scene = Scene::default_demo();
        let parent = scene.add_empty("Group", None);
        let child = scene.add_empty("Child", Some(parent));
        let mut collapsed = HashSet::new();
        collapsed.insert(parent);
        let rows = build_hierarchy_rows(&scene, &collapsed, "");
        assert!(rows.iter().any(|r| r.0 == parent));
        assert!(!rows.iter().any(|r| r.0 == child));
        let filtered = build_hierarchy_rows(&scene, &collapsed, "child");
        assert!(filtered.iter().any(|r| r.0 == child));
    }

    #[test]
    fn classify_asset_kind_maps_extensions() {
        assert_eq!(classify_asset_kind("scenes", true), 0);
        assert_eq!(classify_asset_kind("MainScene.cairn", false), 1);
        assert_eq!(classify_asset_kind("DefaultLit.mat", false), 2);
        assert_eq!(classify_asset_kind("shader.wgsl", false), 3);
        assert_eq!(classify_asset_kind("PlayerController.rs", false), 4);
        assert_eq!(classify_asset_kind("hero.glb", false), 5);
        assert_eq!(classify_asset_kind("scene.gltf", false), 5);
        assert_eq!(classify_asset_kind("step.wav", false), 6);
        assert_eq!(asset_stem_name("PlayerController.rs"), "PlayerController");
    }

    #[test]
    fn player_collision_pushes_out_of_wall_and_lands_on_cube() {
        let scene = Scene::default_demo();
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
    }
}
