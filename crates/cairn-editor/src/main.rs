#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent_presence;
mod assistant;
mod audio_out;
mod authoring;
mod block_editor;
mod clipboard;
mod desktop_build;
mod documents;
mod editor_history;
mod lookdev;
mod model_previews;
mod next_40_prefab_workspace;
mod next_41_precision_gizmos;
mod next_42_asset_browser_plus;
mod next_43_material_graph;
mod next_44_animation_editor;
mod next_45_visual_graph;
mod next_46_debug_overlay;
mod personal_preferences;
mod pipeline;
mod play_controls;
mod play_lifecycle;
mod play_view;
mod post_volume_panel;
mod precision_view;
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
mod project_settings_panel;
mod render_debugger;
mod scene_presets;
mod script_runtime;
mod script_workbench;

const CAIRN_SDK_SRC: &str = include_str!("../../cairn-sdk/src/lib.rs");

use anyhow::Result;
use cairn_base::{JobSystem, Time};
use cairn_components::comp_checkpoint::{CheckpointComponent, SpawnTransform};
use cairn_components::comp_health::HealthComponent;
use cairn_components::comp_spawner::{SpawnEntry, SpawnWave, SpawnerComponent};
use cairn_components::comp_trigger::{TriggerShape, TriggerVolumeComponent};
use cairn_scene::{
    AudioSourceComponent, BoxColliderComponent, CameraComponent, CameraInput, FlyCamera,
    LightComponent, PlayEvent, RigidbodyComponent, Scene, ScriptComponent,
};
use cairn_sound::audio_mixer::{AttenuationParams, AudioBus, MixerListener, VoiceParams};
use cairn_sound::{decode_wav, resample_mono};
use cairn_tools::{
    CarinProjectBundle, CepakArchive, Profiler, ProjectManifest, ScriptLanguage, managed_authoring,
};

use cairn_render::loading::Loader;
use cairn_render::{
    GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba,
};
use cairn_rimgui::{TransportAction, component_header, transform_row, workspace_bar};
use cairn_rimgui::{
    chip, color as color_edit3, drag as drag_float, drag3 as drag_float3, property_toggle,
    selectable, slider as slider_float, toggle as checkbox,
};
use glam::{Vec2 as GVec2, Vec3};
use rimgui::engine::image_widgets::image;
use rimgui::{
    Cond, Context, InputTextFlags, MouseButton as ImMouseButton, Rect, StyleVar, Vec2, WindowFlags,
    begin_menu, begin_menu_bar, begin_tab_bar, begin_tab_item, button, collapsing_header_closable,
    collapsing_header_ex, end_menu, end_menu_bar, end_tab_bar, end_tab_item, im_col32,
    input_text_hint, input_text_multiline, menu_item, plot_lines, separator, small_button, text,
    text_colored, text_disabled,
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
        im_col32(53, 53, 53, 220),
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

/// What the panel on the right shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideTab {
    Object,
    Lighting,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CenterTab {
    Scene,
    Game,
    Code,
    Prefabs,
    Materials,
    VisualScript,
}
impl CenterTab {
    const ALL: [Self; 6] = [
        Self::Scene,
        Self::Game,
        Self::Code,
        Self::Prefabs,
        Self::Materials,
        Self::VisualScript,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Scene => "Scene",
            Self::Game => "Game",
            Self::Code => "Code",
            Self::Prefabs => "Prefabs",
            Self::Materials => "Materials",
            Self::VisualScript => "Visual",
        }
    }
    fn authoring(self) -> Option<authoring::Tab> {
        match self {
            Self::Prefabs => Some(authoring::Tab::Prefab),
            Self::Materials => Some(authoring::Tab::Material),
            Self::VisualScript => Some(authoring::Tab::Visual),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum DockPanel {
    Hierarchy,
    Viewport,
    Inspector,
    Project,
}

struct LoadedProject {
    root_dir: PathBuf,
    entry_scene: PathBuf,
    script_language: ScriptLanguage,
}

#[derive(Default)]
struct EditorCliArgs {
    workspace: Option<String>,
    lighting: bool,
    /// Sent to the assistant one after the other once the scene is open.
    ask: Vec<String>,
    ask_with: Option<String>,
    project: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    scene: Option<PathBuf>,
    collab_addr: Option<String>,
    collab_room: Option<String>,
    collab_name: Option<String>,
}

fn parse_cli_args() -> EditorCliArgs {
    let mut out = EditorCliArgs::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--workspace" {
            out.workspace = args.next();
        } else if arg == "--lighting" {
            out.lighting = true;
        } else if arg == "--ask" {
            out.ask.extend(args.next());
        } else if arg == "--ask-with" {
            out.ask_with = args.next();
        } else if arg == "--project" {
            out.project = args.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--project=") {
            out.project = Some(PathBuf::from(rest));
        } else if arg == "--scene" {
            out.scene = args.next().map(PathBuf::from);
        } else if let Some(rest) = arg.strip_prefix("--scene=") {
            out.scene = Some(PathBuf::from(rest));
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

/// Sizes of the editor font besides the normal one.
#[derive(Default, Clone)]
struct Fonts {
    small: rimgui::FontAtlas,
}

fn load_editor_font(ctx: &mut Context, renderer: &mut ImRenderer, gpu: &GpuContext) -> Fonts {
    let bytes = include_bytes!("../../../assets/Inter-Medium.ttf");
    // Signs that assistants like to write.
    let extra_chars = &format!("{POLISH_CHARS}äöüÄÖÜßéèàçñ„”“’‘–—…•·°×→");
    let reqs = [("inter_14", 14.0), ("inter_13", 13.0)].map(|(name, px_size)| FontRequest {
        name,
        bytes,
        px_size,
        extra_chars,
    });
    let mut fonts = Fonts::default();
    if let Some(multi) = build_multi_font_atlas(TEX_ID_FONTS, &reqs)
        && let Ok([font, small]) = <[_; 2]>::try_from(multi.fonts)
    {
        ctx.fonts = font;
        fonts.small = small;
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
    fonts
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

fn hierarchy_drop_hovered(ctx: &Context, panel: Rect) -> bool {
    let min = ctx.get_item_rect_min();
    let max = ctx.get_item_rect_max();
    panel.contains(ctx.io.mouse_pos)
        && Rect::from_coords(min.x, min.y, max.x, max.y).contains(ctx.io.mouse_pos)
}

fn draw_hierarchy_drop_target(ctx: &mut Context) {
    let min = ctx.get_item_rect_min();
    let max = ctx.get_item_rect_max();
    ctx.current_draw_list_mut().add_rect_ex(
        min,
        max,
        im_col32(122, 178, 226, 255),
        3.0,
        rimgui::DrawFlags::NONE,
        1.5,
    );
}

fn box_corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(max.x, max.y, max.z),
        Vec3::new(min.x, max.y, max.z),
    ]
}

#[allow(clippy::too_many_arguments)]
fn draw_asset_card(
    ctx: &mut Context,
    position: Vec2,
    size: Vec2,
    kind: u8,
    path: &str,
    preview: Option<u64>,
    selected: bool,
    hovered: bool,
) {
    let (category, accent) = match kind {
        0 => ("Folder", im_col32(203, 174, 118, 255)),
        1 if path == "project.cairn" => ("Project manifest", im_col32(126, 179, 212, 255)),
        1 if documents::scene_asset(path) => ("Scene", im_col32(126, 179, 212, 255)),
        1 => ("Data file", im_col32(174, 174, 174, 255)),
        2 => ("Material", im_col32(224, 159, 108, 255)),
        4 => ("Rust script", im_col32(139, 195, 188, 255)),
        5 => (
            if path.to_ascii_lowercase().ends_with(".glb") {
                "GLB model"
            } else {
                "glTF model"
            },
            im_col32(122, 178, 226, 255),
        ),
        6 => ("Audio", im_col32(210, 156, 212, 255)),
        _ if ["png", "jpg", "jpeg", "bmp", "webp", "tga", "tif", "tiff"]
            .iter()
            .any(|ext| {
                Path::new(path)
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case(ext))
            }) =>
        {
            ("Texture", im_col32(153, 183, 228, 255))
        }
        _ if path.to_ascii_lowercase().ends_with(".wgsl") => {
            ("Shader", im_col32(153, 180, 228, 255))
        }
        _ => ("File", im_col32(174, 174, 174, 255)),
    };
    let (bg, border) = if selected {
        (im_col32(44, 93, 135, 255), accent)
    } else if hovered {
        (im_col32(68, 68, 68, 255), im_col32(111, 130, 154, 255))
    } else {
        (im_col32(56, 56, 56, 255), im_col32(65, 65, 65, 255))
    };

    let filename = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path);
    let name_width = (size.x - 12.0).max(0.0);
    let mut label = filename.to_owned();
    if ctx.calc_text_size(&label, false).x > name_width {
        while label.pop().is_some() && ctx.calc_text_size(&label, false).x + 12.0 > name_width {}
        label.push_str("...");
    }
    let label_x = position.x + 8.0;
    let category_x = position.x + 8.0;
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    let max = Vec2::new(position.x + size.x, position.y + size.y);
    dl.add_rect_filled_ex(position, max, bg, 6.0, rimgui::DrawFlags::NONE);
    dl.add_rect_ex(position, max, border, 6.0, rimgui::DrawFlags::NONE, 1.0);
    // Keep thumbnails and labels in separate, consistently aligned lanes.
    dl.add_line(
        Vec2::new(position.x + 1.0, max.y - 42.0),
        Vec2::new(max.x - 1.0, max.y - 42.0),
        border,
        1.0,
    );

    let icon = |x, y| {
        Vec2::new(
            position.x + size.x * 0.5 + x,
            position.y + (size.y - 40.0) * 0.45 + y,
        )
    };
    let stroke = |dl: &mut rimgui::DrawList, points: &[Vec2]| {
        for edge in points.windows(2) {
            dl.add_line(edge[0], edge[1], accent, 1.6);
        }
    };
    if let Some(texture) = preview {
        let width = (size.x - 12.0).min((size.y - 46.0) * 160.0 / 90.0).max(1.0);
        let left = position.x + (size.x - width) * 0.5;
        rimgui::engine::image_widgets::draw_image_quad(
            dl,
            texture,
            Rect::from_coords(
                left,
                position.y + 6.0,
                left + width,
                position.y + 6.0 + width * (90.0 / 160.0),
            ),
            Vec2::ZERO,
            Vec2::new(1.0, 1.0),
            im_col32(255, 255, 255, 255),
            0,
            4.0,
        );
    } else {
        match kind {
            5 => {
                let top = icon(0.0, -11.0);
                let left = icon(-11.0, -5.0);
                let right = icon(11.0, -5.0);
                let center = icon(0.0, 1.0);
                let bottom = icon(0.0, 13.0);
                stroke(
                    dl,
                    &[
                        top,
                        right,
                        icon(11.0, 7.0),
                        bottom,
                        icon(-11.0, 7.0),
                        left,
                        top,
                    ],
                );
                stroke(dl, &[left, center, right]);
                stroke(dl, &[center, bottom]);
            }
            0 => stroke(
                dl,
                &[
                    icon(-12.0, 8.0),
                    icon(-12.0, -8.0),
                    icon(-3.0, -8.0),
                    icon(1.0, -5.0),
                    icon(12.0, -5.0),
                    icon(12.0, 8.0),
                    icon(-12.0, 8.0),
                ],
            ),
            2 => dl.add_circle_filled(icon(0.0, 0.0), 9.0, accent),
            _ => {
                stroke(
                    dl,
                    &[
                        icon(-8.0, 11.0),
                        icon(-8.0, -10.0),
                        icon(3.0, -10.0),
                        icon(8.0, -5.0),
                        icon(8.0, 11.0),
                        icon(-8.0, 11.0),
                    ],
                );
                stroke(dl, &[icon(-4.0, 0.0), icon(4.0, 0.0)]);
                stroke(dl, &[icon(-4.0, 5.0), icon(2.0, 5.0)]);
            }
        }
    }
    dl.push_clip_rect(
        Vec2::new(position.x + 2.0, position.y),
        Vec2::new(max.x - 6.0, max.y),
        true,
    );
    dl.add_text_with_atlas(
        &atlas,
        Vec2::new(label_x, max.y - 40.0),
        im_col32(241, 241, 241, 255),
        &label,
    );
    {
        dl.add_text_with_atlas(
            &atlas,
            Vec2::new(category_x, max.y - 21.0),
            accent,
            category,
        );
    }
    dl.pop_clip_rect();
}

fn insert_model(scene: &mut Scene, relative: &str, position: Vec3, skinned: bool) -> u64 {
    let id = scene.add_cube(asset_stem_name(relative), position);
    if let Some(entity) = scene.entities.iter_mut().find(|e| e.id == id) {
        entity.mesh_path = Some(relative.to_owned());
        if skinned {
            // Existing Cairn 0.1.3 serialized entity contract selected by the native renderer.
            entity.tag = "Skinned".to_owned();
        }
    }
    id
}

#[cfg(test)]
fn import_glb_asset(root: &Path, source: &Path) -> anyhow::Result<Vec<String>> {
    let bytes = std::fs::read(source)?;
    anyhow::ensure!(bytes.starts_with(b"glTF"), "expected a binary GLB file");
    let model = cairn_render::gltf_import::import_gltf_bytes(&bytes, None)?;
    let dir = root.join("assets");
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(
        source
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("missing filename"))?,
    );
    let mut file = std::fs::File::create_new(&target)
        .map_err(|e| anyhow::anyhow!("cannot create {}: {e}", target.display()))?;
    if let Err(e) = std::io::Write::write_all(&mut file, &bytes) {
        drop(file);
        let _ = std::fs::remove_file(target);
        return Err(e.into());
    }
    Ok(model.warnings)
}

fn list_asset_entries(root: &Path, folder: &str) -> Vec<(u8, String)> {
    let mut entries = Vec::new();
    if let Ok(files) = std::fs::read_dir(root.join(folder)) {
        for entry in files.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || file_type.is_symlink() {
                continue;
            }
            let relative = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            if file_type.is_dir() {
                entries.push((0, format!("{relative}/")));
            } else if file_type.is_file() {
                entries.push((classify_asset_kind(&relative, false), relative));
            }
        }
    }
    entries.sort_by(|(left_kind, left), (right_kind, right)| {
        (left_kind != &0)
            .cmp(&(right_kind != &0))
            .then_with(|| left.cmp(right))
    });
    entries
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
        || lower.ends_with(".cs")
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

fn script_binding_name(path: &str) -> String {
    let name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path);
    if let Some(stem) = name
        .strip_suffix(".cs.dll")
        .or_else(|| name.strip_suffix(".cs"))
    {
        format!("cs:{stem}")
    } else {
        asset_stem_name(path)
    }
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
    document: documents::Document,
    close_requested: bool,
    exit_confirmed: bool,
    selected_entity_id: Option<u64>,
    collapsed_entities: HashSet<u64>,
    hierarchy_drag: Option<(u64, bool)>,
    hierarchy_filter: String,
    asset_filter: String,
    asset_folder: String,
    model_previews: model_previews::ModelPreviews,
    selected_model_asset: Option<String>,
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
    agent_presence: agent_presence::Presence,
    assistant: assistant::Assistant,
    fonts: Fonts,
    bottom_tab: usize,
    active_tool: TransformTool,
    precision_gizmo: precision_view::PrecisionView,
    is_playing: bool,
    is_paused: bool,
    play_scene_backup: Option<Scene>,
    play_camera_backup: Option<FlyCamera>,
    play: Option<cairn_play::play_runtime::PlayRuntime>,
    capture: cairn_play::cursor_capture::CursorCapture,
    /// Tab to bring to the front in the next frame; the tab bar owns the selection.
    select_tab: Option<CenterTab>,
    tab_before_play: CenterTab,
    play_hp_text: String,
    play_voices: Vec<(u64, u64)>,
    audio: audio_out::AudioOutput,
    environment_probe: cairn_sound::environment::EnvironmentProbe,
    environment_cooldown: f32,
    #[allow(dead_code)]
    grid_snap: bool,
    shading_mode: ShadingMode,
    render_debugger: render_debugger::RenderDebugger,
    center_tab: CenterTab,
    side: SideTab,
    lighting_drag: bool,
    navigation_drag: Option<(Vec3, bool)>,
    inspector_history: editor_history::Group,
    undo_stack: Vec<Scene>,
    redo_stack: Vec<Scene>,
    dirty: bool,
    console: Vec<ConsoleEntry>,
    frame_times: Vec<f32>,
    time: Time,
    profiler: Profiler,
    animation: next_44_animation_editor::AnimationEditor,
    authoring: authoring::Authoring,
    build_profiles_menu: desktop_build::ProfileMenu,
    pipeline: pipeline::Pipeline,
    browser: Option<next_42_asset_browser_plus::AssetBrowserPlus>,
    overlay: next_46_debug_overlay::DebugOverlay,
    overlay_layers: next_46_debug_overlay::Layers,
    overlay_error: Option<String>,
    initial_workspace: Option<String>,
    timeline_open: bool,
    controls: play_controls::Controls,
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
    script_workbench: script_workbench::ScriptWorkbench,
    project_settings: project_settings_panel::Panel,
    play_elapsed: f32,
    prefs_open: bool,
    personal_appearance: personal_preferences::Appearance,
    personal_capture: Option<&'static str>,
    personal_message: String,
    personal_problem: Option<String>,
    prefs_category: prefs_store::PrefsCategory,
    prefs_general: personal_preferences::Behavior,
    prefs_graphics: prefs_graphics::GraphicsPrefs,
    prefs_input: prefs_input::InputPrefs,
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

    fn add_project_model(&mut self, relative: &str, mut position: Vec3, ground: bool) {
        let path = resolve_project_path(self.project.as_ref(), relative);
        match cairn_render::gltf_import::import_gltf_file(&path) {
            Ok(mesh) => {
                // Opt into the existing skeletal rendering path only after CPU preflight.
                let animation = if mesh
                    .warnings
                    .iter()
                    .any(|w| w == "Static import ignores animations")
                {
                    match std::fs::read(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|bytes| {
                            cairn_render::inspect_embedded_skin_clip(&bytes, mesh.parts.len())
                        }) {
                        Ok(info) => Some(info),
                        Err(err) => {
                            self.log(LogLevel::Warn, format!(
                                "{relative}: unsupported animation for scene playback; using static geometry ({err:#})."
                            ));
                            None
                        }
                    }
                } else {
                    None
                };
                for warning in &mesh.warnings {
                    if animation.is_some()
                        && (warning == "Static import ignores skins"
                            || warning == "Static import ignores animations")
                    {
                        continue;
                    }
                    self.log(LogLevel::Warn, format!("{relative}: {warning}"));
                }
                if ground && let Some((min, _)) = mesh.bounds() {
                    position.y = 0.0 - min.y;
                }
                self.push_undo();
                self.selected_entity_id = Some(insert_model(
                    &mut self.scene,
                    relative,
                    position,
                    animation.is_some(),
                ));
                if let Some(info) = animation {
                    self.log(LogLevel::Info, format!(
                        "{relative}: enabled skeletal clip 1/{} ({:.2}s, STEP/LINEAR TRS; GPU upload checked at render time).",
                        info.clip_count, info.duration_seconds
                    ));
                }
                self.log(
                    LogLevel::Ok,
                    format!("Added {relative} ({} triangles).", mesh.indices.len() / 3),
                );
            }
            Err(err) => self.log(LogLevel::Warn, format!("Failed to add {relative}: {err:#}")),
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

    fn script_workspace_available(&mut self) -> bool {
        if self.project.is_none() {
            self.log(
                LogLevel::Warn,
                "Project unavailable: reopen a valid project before changing scripts.",
            );
            false
        } else {
            true
        }
    }

    fn new_rust_script(&mut self) {
        if !self.script_workspace_available() {
            return;
        }
        let root = self.project_root();
        let language = self
            .project
            .as_ref()
            .map(|p| p.script_language)
            .unwrap_or_default();
        let mut idx = 1usize;
        let (rel, template) = loop {
            let name = format!("Script{idx}");
            let candidate = root.join(format!("scripts/{name}.{}", language.extension()));
            if candidate.exists() {
                idx += 1;
                continue;
            }
            match managed_authoring::create_source(&root, language, &name) {
                Ok(created) => break created,
                Err(err) => {
                    self.log(LogLevel::Warn, format!("Failed to create {name}: {err:#}"));
                    return;
                }
            }
        };
        self.script_editor_path = rel.clone();
        self.script_editor_buffer = template;
        self.script_build_status = "Created".to_string();
        self.log(
            LogLevel::Ok,
            format!("Created {} script '{rel}'.", language.label()),
        );
    }

    fn set_script_language(&mut self, language: ScriptLanguage) {
        let Some(project) = self.project.as_mut() else {
            return;
        };
        match ProjectManifest::set_script_language(&project.root_dir, language) {
            Ok(()) => {
                project.script_language = language;
                self.log(
                    LogLevel::Ok,
                    format!(
                        "New scripts: {}; existing sources and bindings unchanged.",
                        language.label()
                    ),
                );
            }
            Err(err) => self.log(
                LogLevel::Warn,
                format!("Script language not changed: {err:#}"),
            ),
        }
    }

    fn load_rust_script(&mut self, name_or_rel: &str) {
        if !self.script_workspace_available() {
            return;
        }
        let root = self.project_root();
        let rel = name_or_rel.replace('\\', "/");
        let rel = if let Some(stem) = Path::new(&rel)
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".cs.dll"))
        {
            format!("scripts/{stem}.cs")
        } else if !rel.contains('/') && !root.join(&rel).is_file() {
            format!("scripts/{rel}")
        } else {
            rel
        };
        match managed_authoring::script_path(&root, &rel, false)
            .and_then(|full| Ok(std::fs::read_to_string(full)?))
        {
            Ok(content) => {
                self.script_editor_path = rel.clone();
                self.script_editor_buffer = content;
                self.script_build_status = "Loaded".to_string();
                self.log(
                    LogLevel::Info,
                    format!("Loaded script '{rel}' into Code tab."),
                );
            }
            Err(err) => self.log(LogLevel::Warn, format!("Source not opened: {err:#}")),
        }
    }

    fn save_rust_script(&mut self) -> bool {
        if !self.script_workspace_available() {
            return false;
        }
        if self.script_editor_path.trim().is_empty() {
            let lang = self
                .project
                .as_ref()
                .map(|p| p.script_language)
                .unwrap_or_default();
            self.script_editor_path = format!("scripts/PlayerController.{}", lang.extension());
        }
        match managed_authoring::script_path(&self.project_root(), &self.script_editor_path, true)
            .and_then(|full| cairn_base::atomic_write(&full, self.script_editor_buffer.as_bytes()))
        {
            Ok(()) => {
                self.script_build_status = "Saved".to_string();
                let p = self.script_editor_path.clone();
                self.log(LogLevel::Ok, format!("Saved script '{p}'."));
                true
            }
            Err(err) => {
                self.script_build_status = "Save error".to_string();
                self.log(LogLevel::Warn, format!("Failed to save script: {err:#}"));
                false
            }
        }
    }

    fn compile_rust_script(&mut self) {
        if !self.script_workspace_available() {
            return;
        }
        if self.is_compiling_script {
            return;
        }
        if !self.save_rust_script() {
            return;
        }
        let root = self.project_root();
        let src = root.join(&self.script_editor_path);
        if src.extension().is_some_and(|e| e == "cs") {
            let relative = self.script_editor_path.clone();
            let (tx, rx) = mpsc::channel();
            self.script_build_rx = Some(rx);
            self.is_compiling_script = true;
            self.script_build_status = "Building C#...".into();
            self.log(
                LogLevel::Info,
                format!("Compiling '{relative}' with dotnet build..."),
            );
            self.job_system.submit(move || {
                let report = match managed_authoring::compile(&root, &relative) {
                    Ok(result) => (
                        LogLevel::Ok,
                        format!(
                            "OK -> {}",
                            result
                                .artifact
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                        ),
                        format!(
                            "Compiled C# -> {}\n{}\n{}",
                            result.artifact.display(),
                            result.stdout.trim(),
                            result.stderr.trim()
                        ),
                    ),
                    Err(err) => (
                        LogLevel::Warn,
                        "C# compile error".into(),
                        format!("{err:#}"),
                    ),
                };
                let _ = tx.send(report);
            });
            return;
        }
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
        if self.document.active.is_none() {
            self.log(
                LogLevel::Warn,
                "Export unavailable: open a valid scene first.",
            );
            return;
        }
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
        self.record_scene_undo(self.scene.clone());
    }

    fn record_scene_undo(&mut self, before: Scene) {
        self.inspector_history.clear();
        editor_history::record(
            &mut self.authoring,
            &mut self.undo_stack,
            &mut self.redo_stack,
            before,
            self.prefs_general.undo_history_limit,
        );
        self.dirty = true;
    }

    fn undo(&mut self) {
        self.inspector_history.clear();
        precision_view::cancel(self);
        if let Some(prev) = self.undo_stack.pop() {
            self.animation.cancel_edit();
            self.authoring.undo();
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
        self.inspector_history.clear();
        precision_view::cancel(self);
        if let Some(next) = self.redo_stack.pop() {
            self.animation.cancel_edit();
            self.authoring.redo();
            self.undo_stack.push(self.scene.clone());
            self.scene = next;
            self.dirty = true;
            self.log(LogLevel::Info, "Redo.");
        }
    }

    fn load_play_scripts(&mut self) {
        self.play_elapsed = 0.0;
        self.script_workbench
            .begin(self.project.as_ref().map(|p| p.root_dir.as_path()));
    }

    fn enter_play_mode(&mut self) {
        self.inspector_history.clear();
        precision_view::cancel(self);
        if self.is_playing {
            return;
        }
        self.animation.close();
        self.authoring.clear_drafts();
        match play_lifecycle::begin(self) {
            Ok(play) => self.play = Some(play),
            Err(e) => {
                self.log(LogLevel::Warn, format!("Cannot start Play: {e:#}"));
                return;
            }
        }
        self.play_scene_backup = Some(self.scene.clone());
        self.play_camera_backup = Some(self.camera.clone());
        self.is_playing = true;
        self.is_paused = false;
        self.play_hp_text.clear();
        self.start_play_audio();
        self.load_play_scripts();
        self.tab_before_play = self.center_tab;
        self.center_tab = CenterTab::Game;
        self.select_tab = Some(CenterTab::Game);
        if play_lifecycle::sync_camera(self) {
            self.log(LogLevel::Ok, "Entered Play Mode. Esc stops.");
        } else {
            self.camera = play_lifecycle::default_view();
            self.log(
                LogLevel::Warn,
                "Play has no main camera, so this is a free view, as in the Player. Add a Camera and turn on Main.",
            );
        }
        play_view::begin(self);
    }

    /// Play with the main camera moved to the editor view. Stopping puts it back.
    fn play_from_view(&mut self) {
        if self.is_playing {
            return;
        }
        let saved = self.scene.clone();
        let view = self.camera.clone();
        let main = self
            .scene
            .entities
            .iter()
            .position(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main));
        if let Some(i) = main {
            let parent = self.scene.entities[i].parent_id;
            let local = parent.map_or(view.position, |p| {
                let world = self.scene.world_matrix(p);
                world.inverse().transform_point3(view.position)
            });
            let ent = &mut self.scene.entities[i];
            ent.position = local;
            ent.rotation_deg = Vec3::new(view.pitch.to_degrees(), view.yaw.to_degrees(), 0.0);
        }
        self.enter_play_mode();
        if self.is_playing {
            self.play_scene_backup = Some(saved);
        } else {
            self.scene = saved;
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
        self.environment_cooldown = 0.0;
        self.play_voices.clear();
        if let Ok(mut mix) = self.audio.mixer.lock() {
            mix.stop_all_voices();
        }
    }

    fn exit_play_mode(&mut self) {
        self.inspector_history.clear();
        if !self.is_playing {
            return;
        }
        play_view::end(self);
        self.is_playing = false;
        self.is_paused = false;
        self.play = None;
        self.play_hp_text.clear();
        self.stop_play_audio();
        self.script_workbench.stop();
        self.play_elapsed = 0.0;
        if let Some(scene_bak) = self.play_scene_backup.take() {
            self.scene = scene_bak;
        }
        if let Some(cam_bak) = self.play_camera_backup.take() {
            self.camera = cam_bak;
        }
        self.center_tab = self.tab_before_play;
        self.select_tab = Some(self.tab_before_play);
        self.log(LogLevel::Info, "Stopped Play Mode (scene restored).");
    }

    fn save_scene(&mut self) -> bool {
        self.inspector_history.clear();
        precision_view::cancel(self);
        // An unfinished model of the assistant is left out, and the scene stays unsaved with it.
        let settled = self.assistant.settled(&self.scene);
        let scene = settled.as_ref().unwrap_or(&self.scene);
        match self.document.save(scene, self.is_playing) {
            Ok(()) => {
                self.dirty = settled.is_some();
                self.document.issue = None;
                let path = self
                    .document
                    .active
                    .as_deref()
                    .expect("successful scene save has a path");
                self.log(LogLevel::Ok, format!("Saved scene to {}", path.display()));
                true
            }
            Err(err) => {
                let message = format!("Save failed: {err:#}");
                if self.document.active.is_some() {
                    self.document.issue = Some(message.clone());
                }
                self.log(LogLevel::Warn, message);
                false
            }
        }
    }

    fn open_project_scene(&mut self, relative: String, allow_discard: bool) {
        self.inspector_history.clear();
        precision_view::cancel(self);
        if self.is_playing {
            self.log(LogLevel::Warn, "Stop Play before switching scenes.");
            return;
        }
        let Some(project) = &self.project else { return };
        if self.dirty && !allow_discard {
            self.document.pending_open = Some(relative);
            return;
        }
        match documents::project_scene(&project.root_dir, Path::new(&relative)) {
            Ok((scene, path)) => {
                assistant::leave_scene(self);
                self.document = documents::Document {
                    active: Some(path),
                    issue: None,
                    pending_open: None,
                };
                self.scene = scene;
                self.dirty = false;
                self.authoring.reset();
                self.animation = Default::default();
                self.undo_stack.clear();
                self.redo_stack.clear();
                self.collapsed_entities.clear();
                self.hierarchy_drag = None;
                self.dragging_asset = None;
                self.precision_gizmo = Default::default();
                self.selected_model_asset = None;
                self.hierarchy_filter.clear();
                self.center_tab = CenterTab::Scene;
                self.selected_entity_id = self.scene.entities.first().map(|e| e.id);
                self.frame_scene();
                self.log(
                    LogLevel::Ok,
                    format!("Opened {relative} ({} objects).", self.scene.entities.len()),
                );
            }
            Err(err) => {
                self.document.pending_open = None;
                let message = format!("Could not open {relative}: {err:#}");
                self.document.issue = Some(message.clone());
                self.log(LogLevel::Warn, message);
            }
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
            let entity = self.scene.entities.iter().find(|e| e.id == sel_id);
            let custom_bounds = entity
                .and_then(|e| e.mesh_path.as_deref())
                .and_then(|path| self.scene_renderer.model_bounds(path));
            let (target, radius) = if let Some((min, max)) = custom_bounds {
                let model = self.scene.world_matrix(sel_id);
                let center = (min + max) * 0.5;
                let extent = box_corners(min, max)
                    .into_iter()
                    .map(|p| model.transform_vector3(p - center).length())
                    .fold(0.0, f32::max);
                (model.transform_point3(center), (extent * 1.4).max(0.25))
            } else {
                (
                    self.scene.world_position(sel_id),
                    entity.map_or(2.0, |e| e.scale.max_element() * 1.4),
                )
            };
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
    workspace: Option<String>,
    lighting: bool,
    ask: Vec<String>,
    ask_with: Option<String>,
    project_arg: Option<PathBuf>,
    screenshot_arg: Option<PathBuf>,
    scene_arg: Option<PathBuf>,
    collab_addr: Option<String>,
    collab_room: Option<String>,
    collab_name: Option<String>,
    /// The window before its contents are ready.
    opening: Option<Opening>,
    state: Option<EditorState>,
}

/// Everything of the editor that does not wait for the scene.
struct Opening {
    console: Vec<ConsoleEntry>,
    project: Option<LoadedProject>,
    document: documents::Document,
    scene: Scene,
    initial_collab_peers: Vec<CollabPeerCamera>,
    window: Arc<Window>,
    gpu: GpuContext,
    im_ctx: Context,
    im_platform: WinitPlatform,
    im_renderer: ImRenderer,
    fonts: Fonts,
    personal: personal_preferences::Profile,
    personal_problem: Option<String>,
    /// Absent in hidden screenshot runs, which load at once.
    loader: Option<Loader>,
}

impl Opening {
    /// Draws the loading screen with the current step and its share.
    fn draw(&mut self) {
        let Some(loader) = &mut self.loader else {
            return;
        };
        let step = loader.step();
        self.im_platform
            .prepare_frame(&mut self.im_ctx, &self.window);
        self.im_ctx.new_frame();
        let size = self.im_ctx.io.display_size;
        // The same design units as the shader: 720 high, origin in the center.
        let unit = size.y.min(size.x * 0.8) / 720.0;
        let center = size * 0.5;
        let title = format!("Cairn Engine {}", env!("CARGO_PKG_VERSION"));
        let percent = format!("{:.0} %", step.done * 100.0);
        let lines = [
            (
                152.0,
                rimgui::im_col32(208, 208, 208, 255),
                step.label.as_str(),
            ),
            (
                178.0,
                rimgui::im_col32(125, 125, 125, 255),
                percent.as_str(),
            ),
            (290.0, rimgui::im_col32(88, 98, 114, 255), title.as_str()),
        ];
        let fonts = &self.im_ctx.fonts;
        for (y, color, text) in lines {
            let half = fonts.calc_text_size(text).x * 0.5;
            let at = Vec2::new((center.x - half).round(), (center.y + y * unit).round());
            let list = &mut self.im_ctx.foreground_draw_list;
            list.add_text_with_atlas(fonts, at, color, text);
        }
        self.im_platform.prepare_render(&self.im_ctx, &self.window);
        let data = self.im_ctx.render();
        let (gpu, renderer) = (&self.gpu, &mut self.im_renderer);
        loader.draw(gpu, |pass, [w, h]| {
            renderer.render(&gpu.device, &gpu.queue, pass, &data, w, h);
        });
    }
}

impl CairnEditorApp {
    /// Shows the editor once its renderer is ready.
    fn open(&mut self, opening: Opening, scene_renderer: SceneRenderer) {
        let Opening {
            console,
            project,
            document,
            scene,
            initial_collab_peers,
            window,
            gpu,
            im_ctx,
            im_platform,
            mut im_renderer,
            personal,
            personal_problem,
            fonts,
            loader: _,
        } = opening;
        let offscreen = OffscreenTarget::new(&gpu.device, 960, 540, gpu.surface_config.format);
        im_renderer.register_texture_view(&gpu.device, TEX_ID_VIEWPORT, &offscreen.view, true);

        let selected_entity_id = scene
            .entities
            .iter()
            .find(|e| e.id == 4)
            .or_else(|| scene.entities.iter().find(|e| e.mesh_path.is_some()))
            .or_else(|| scene.entities.first())
            .map(|e| e.id);

        let worker_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        let asset_folder = project
            .as_ref()
            .filter(|p| p.root_dir.join("assets").is_dir())
            .map_or_else(String::new, |_| "assets".to_owned());
        let browser = project.as_ref().and_then(|p| {
            next_42_asset_browser_plus::AssetBrowserPlus::open(
                &p.root_dir,
                list_asset_entries,
                documents::scene_asset,
            )
            .map_err(|e| log::warn!("Asset catalog: {e:#}"))
            .ok()
        });
        let pipeline = pipeline::Pipeline::new(project.as_ref().map(|p| p.root_dir.as_path()));
        let mut project_settings =
            project_settings_panel::Panel::load(project.as_ref().map(|p| p.root_dir.as_path()));
        project_settings.open = self.workspace.as_deref() == Some("project-settings");
        let initial_script_language = project
            .as_ref()
            .map(|p| p.script_language)
            .unwrap_or_default();
        let initial_script_path = format!(
            "scripts/PlayerController.{}",
            initial_script_language.extension()
        );
        let initial_script_buffer = project
            .as_ref()
            .and_then(|p| {
                managed_authoring::script_path(&p.root_dir, &initial_script_path, false).ok()
            })
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_else(|| {
                if initial_script_language == ScriptLanguage::CSharp {
                    managed_authoring::template("PlayerController").expect("valid built-in type")
                } else {
                    EditorState::default_rust_script_template()
                }
            });
        let asked = !self.ask.is_empty();
        self.state = Some(EditorState {
            project_settings,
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
            document,
            close_requested: false,
            exit_confirmed: false,
            selected_entity_id,
            collapsed_entities: HashSet::new(),
            hierarchy_drag: None,
            hierarchy_filter: String::new(),
            asset_filter: String::new(),
            asset_folder,
            model_previews: Default::default(),
            selected_model_asset: None,
            split_left_frac: personal.layout.sizes[0],
            split_right_frac: personal.layout.sizes[1],
            split_bottom_frac: personal.layout.sizes[2],
            active_splitter: None,
            panel_slots: personal.layout.panels,
            dragging_panel_slot: None,
            reset_layout: false,
            component_search: String::new(),
            add_comp_popup_pos: Vec2::ZERO,
            add_comp_popup_open: false,
            dragging_asset: None,
            collab_peers: initial_collab_peers,
            agent_presence: agent_presence::Presence::default(),
            assistant: assistant::Assistant::new(
                std::mem::take(&mut self.ask),
                self.ask_with.as_deref(),
            ),
            fonts,
            bottom_tab: 0,
            active_tool: TransformTool::Move,
            precision_gizmo: Default::default(),
            is_playing: false,
            is_paused: false,
            play_scene_backup: None,
            play_camera_backup: None,
            play: None,
            capture: cairn_play::cursor_capture::CursorCapture::new(false),
            select_tab: None,
            tab_before_play: CenterTab::Scene,
            play_hp_text: String::new(),
            play_voices: Vec::new(),
            audio: audio_out::AudioOutput::start(),
            environment_probe: Default::default(),
            environment_cooldown: 0.0,
            grid_snap: false,
            shading_mode: ShadingMode::Shaded,
            render_debugger: render_debugger::RenderDebugger::new(
                self.workspace.as_deref() == Some("render-debugger"),
            ),
            center_tab: CenterTab::Scene,
            side: if asked {
                SideTab::Assistant
            } else if self.lighting {
                SideTab::Lighting
            } else {
                SideTab::Object
            },
            lighting_drag: false,
            navigation_drag: None,
            inspector_history: Default::default(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            dirty: false,
            console,
            frame_times: vec![16.6; 64],
            time: Time::new(),
            profiler: Profiler::new(),
            animation: Default::default(),
            authoring: Default::default(),
            build_profiles_menu: desktop_build::ProfileMenu::new(),
            pipeline,
            browser,
            overlay: next_46_debug_overlay::DebugOverlay::new(8192),
            overlay_layers: {
                let mut layers = next_46_debug_overlay::Layers::default();
                if self.workspace.as_deref() == Some("colliders") {
                    layers.set(next_46_debug_overlay::Category::Collider, true);
                    layers.set(next_46_debug_overlay::Category::Trigger, true);
                }
                layers
            },
            overlay_error: None,
            initial_workspace: self.workspace.clone(),
            timeline_open: false,
            controls: Default::default(),
            pressed_keys: HashSet::new(),
            modifiers: ModifiersState::empty(),
            right_mouse_down: false,
            mouse_delta: GVec2::ZERO,
            screenshot_path: self.screenshot_arg.clone(),
            screenshot_frames: 0,
            script_editor_path: initial_script_path,
            script_editor_buffer: initial_script_buffer,
            script_build_status: "Ready".to_string(),
            export_passphrase: "cairn-export-key".to_string(),
            job_system: JobSystem::new(worker_threads),
            worker_threads,
            script_build_rx: None,
            export_rx: None,
            is_compiling_script: false,
            is_exporting_game: false,
            script_workbench: Default::default(),
            play_elapsed: 0.0,
            prefs_open: self.workspace.as_deref() == Some("preferences"),
            personal_appearance: personal.appearance,
            personal_capture: None,
            personal_message: String::new(),
            personal_problem,
            prefs_category: prefs_store::PrefsCategory::General,
            prefs_general: personal.general,
            prefs_graphics: prefs_graphics::GraphicsPrefs {
                show_infinite_grid: personal.show_grid,
                ..Default::default()
            },
            prefs_input: personal.input,
            prefs_scripting: prefs_scripting::ScriptingPrefs::default(),
        });
        if let Some(state) = self.state.as_mut() {
            project_settings_panel::apply(state);
            // Explicit hidden debug screenshot fixtures may prove the real separate
            // MCP process + marker/Follow path without touching any running editor.
            #[cfg(debug_assertions)]
            if state.screenshot_path.is_some()
                && matches!(
                    self.workspace.as_deref(),
                    Some("agent-presence-proof" | "agent-presence-follow-proof")
                )
            {
                let path = state
                    .document
                    .active
                    .as_deref()
                    .expect("Presence proof needs a saved fixture scene");
                let follow = self.workspace.as_deref() == Some("agent-presence-follow-proof");
                state
                    .agent_presence
                    .proof(path, &state.camera, follow)
                    .expect("Real MCP camera proof failed");
                log::info!("MCP camera proof acknowledged; follow={follow}");
            }
        }
        if let Some(state) = self.state.as_mut()
            && self.workspace.as_deref() == Some("play")
        {
            state.enter_play_mode();
        }
        if let Some(state) = self.state.as_mut()
            && let Some(warning) = state.audio.warning.clone()
        {
            state.log(LogLevel::Warn, warning);
        }
    }
}

impl ApplicationHandler for CairnEditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() || self.opening.is_some() {
            return;
        }
        let mut console = vec![ConsoleEntry {
            level: LogLevel::Info,
            message: format!("Cairn Editor {} initialized.", env!("CARGO_PKG_VERSION")),
        }];
        let (project, (document, scene), title) = if let Some(path) = &self.project_arg {
            match ProjectManifest::load(path) {
                Ok(manifest) => {
                    let root_dir = if path.is_dir() {
                        path.clone()
                    } else {
                        path.parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .unwrap_or(Path::new("."))
                            .to_path_buf()
                    };
                    let entry_scene = PathBuf::from(manifest.entry_scene);
                    let initial = self.scene_arg.as_deref().unwrap_or(&entry_scene);
                    let doc = documents::Document::from_open(documents::project_scene(
                        &root_dir, initial,
                    ));
                    (
                        Some(LoadedProject {
                            root_dir,
                            entry_scene,
                            script_language: manifest.script_language,
                        }),
                        doc,
                        format!("Cairn Editor - {}", manifest.name),
                    )
                }
                Err(err) => (
                    None,
                    documents::Document::from_open(Err(err)),
                    "Cairn Editor - Project unavailable".to_string(),
                ),
            }
        } else if self.scene_arg.is_some() {
            (
                None,
                documents::Document::from_open(Err(anyhow::anyhow!(
                    "--scene requires --project and a relative scene path."
                ))),
                "Cairn Editor".into(),
            )
        } else {
            (
                None,
                documents::Document::standalone(Path::new("MainScene.cairn")),
                "Cairn Editor - Standalone".into(),
            )
        };
        if let Some(issue) = &document.issue {
            log::warn!("Scene unavailable: {issue}");
            console.push(ConsoleEntry {
                level: LogLevel::Warn,
                message: format!("Scene unavailable; saving is locked. {issue}"),
            });
        } else {
            console.push(ConsoleEntry {
                level: LogLevel::Ok,
                message: format!("Loaded {} ({} objects).", scene.name, scene.entities.len()),
            });
        }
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
            // Shown with its first picture, so that it does not flash white.
            .with_visible(false)
            .with_active(self.screenshot_arg.is_none())
            .with_inner_size(winit::dpi::LogicalSize::new(1480.0, 900.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let gpu = GpuContext::new(window.clone()).expect("init GPU");
        let mut im_ctx = Context::new();
        let (personal, personal_problem) = personal_preferences::Profile::startup();
        personal.appearance.apply(&mut im_ctx);
        let mut im_platform = WinitPlatform::new();
        im_platform.attach_window(&mut im_ctx, &window);
        let mut im_renderer = ImRenderer::new(&gpu.device, &gpu.queue, gpu.surface_config.format);
        let fonts = load_editor_font(&mut im_ctx, &mut im_renderer, &gpu);
        let root = project.as_ref().map(|p| p.root_dir.clone());
        let loader = self.screenshot_arg.is_none().then(|| {
            let root = root.clone();
            Loader::start(&gpu, &scene, FlyCamera::default(), move |renderer| {
                if let Some(root) = &root {
                    renderer.set_project_root(root);
                }
            })
        });
        let opening = Opening {
            console,
            project,
            document,
            scene,
            initial_collab_peers,
            window,
            gpu,
            im_ctx,
            im_platform,
            im_renderer,
            fonts,
            personal,
            personal_problem,
            loader,
        };
        if opening.loader.is_some() {
            let mut opening = opening;
            opening.draw();
            opening.window.set_visible(true);
            self.opening = Some(opening);
        } else {
            let format = opening.gpu.surface_config.format;
            let mut renderer = SceneRenderer::new(&opening.gpu.device, format);
            renderer.configure_adapter(&opening.gpu.adapter);
            if let Some(root) = &root {
                renderer.set_project_root(root);
            }
            self.open(opening, renderer);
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
        if let Some(opening) = &mut self.opening {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(size) => opening.gpu.resize(size.width, size.height),
                WindowEvent::RedrawRequested => {
                    if opening.loader.as_ref().is_some_and(Loader::is_finished) {
                        let mut opening = self.opening.take().expect("checked above");
                        let loader = opening.loader.take().expect("checked above");
                        log::info!("Scene ready after {:.1} s", loader.elapsed().as_secs_f32());
                        self.open(opening, loader.finish());
                    } else {
                        opening.draw();
                    }
                }
                _ => {}
            }
            return;
        }
        let Some(state) = &mut self.state else {
            return;
        };
        if let WindowEvent::KeyboardInput { event: key, .. } = &event
            && key.state.is_pressed()
            && key.physical_key == PhysicalKey::Code(KeyCode::KeyV)
            && state.modifiers.control_key()
        {
            state.im_ctx.clipboard_dirty = false;
            let mut clipboard = clipboard::Clipboard;
            state
                .im_platform
                .sync_clipboard(&mut state.im_ctx, &mut clipboard);
        }
        if !play_view::game_only(state, &event) {
            state
                .im_platform
                .handle_window_event(&mut state.im_ctx, &event);
        }

        match event {
            WindowEvent::CloseRequested => {
                precision_view::cancel(state);
                state.controls.clear();
                if state.is_playing {
                    state.exit_play_mode();
                }
                if state.dirty {
                    state.document.pending_open = None;
                    state.close_requested = true;
                    state.window.request_redraw();
                } else {
                    event_loop.exit();
                }
            }
            WindowEvent::DroppedFile(source)
                if source
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| {
                        s.eq_ignore_ascii_case("glb") || s.eq_ignore_ascii_case("gltf")
                    }) =>
            {
                match state.pipeline.enqueue(&state.job_system, &source) {
                    Ok(()) => state.log(
                        LogLevel::Info,
                        format!("Queued model import: {}", source.display()),
                    ),
                    Err(e) => state.log(LogLevel::Warn, format!("Cannot import: {e:#}")),
                }
            }
            WindowEvent::Resized(size) => {
                state.gpu.resize(size.width, size.height);
            }
            WindowEvent::ModifiersChanged(new_mods) => {
                state.modifiers = new_mods.state();
            }
            WindowEvent::Focused(true) => play_view::focus_changed(state, true),
            WindowEvent::Focused(false) => {
                play_view::focus_changed(state, false);
                precision_view::cancel(state);
                state.controls.clear();
                state.hierarchy_drag = None;
                state.navigation_drag = None;
                state.pressed_keys.clear();
                state.modifiers = ModifiersState::empty();
                state.right_mouse_down = false;
                let _ = state.window.set_cursor_grab(CursorGrabMode::None);
                state.window.set_cursor_visible(true);
            }
            WindowEvent::MouseInput {
                state: button_state,
                button: MouseButton::Left,
                ..
            } => {
                state.controls.left = button_state == ElementState::Pressed;
                if state.controls.left && state.viewport_hovered {
                    play_view::acquire(state);
                }
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button: MouseButton::Middle,
                ..
            } => {
                if btn_state == ElementState::Released {
                    state.navigation_drag = None;
                } else if !state.is_playing
                    && state.center_tab == CenterTab::Scene
                    && state.viewport_hovered
                    && !state.right_mouse_down
                    && !state.precision_gizmo.is_active()
                {
                    // Keep the frame still when a drag starts, even if the selected pivot is off-centre.
                    let center = state.selected_entity_id.and_then(|id| {
                        state.scene.entities.iter().find(|e| e.id == id).map(|e| {
                            let local = e
                                .mesh_path
                                .as_deref()
                                .and_then(|path| state.scene_renderer.model_bounds(path))
                                .map_or(Vec3::ZERO, |(min, max)| (min + max) * 0.5);
                            state.scene.world_matrix(id).transform_point3(local)
                        })
                    });
                    let d = center
                        .map(|p| (p - state.camera.position).dot(state.camera.forward()))
                        .filter(|d| *d > 0.5)
                        .unwrap_or(8.0)
                        .clamp(0.5, state.camera.far);
                    let pivot = state.camera.position + state.camera.forward() * d;
                    state.navigation_drag = Some((pivot, state.modifiers.shift_key()));
                    state.mouse_delta = GVec2::ZERO;
                }
            }
            WindowEvent::MouseInput {
                state: btn_state,
                button: MouseButton::Right,
                ..
            } => {
                let pressed = btn_state == ElementState::Pressed;
                if pressed && state.is_playing && state.capture.enabled() {
                    if state.viewport_hovered {
                        play_view::acquire(state);
                    }
                } else if pressed
                    && !state.precision_gizmo.is_active()
                    && state.viewport_hovered
                    && state.navigation_drag.is_none()
                    && (state.is_playing || state.center_tab == CenterTab::Scene)
                {
                    state.right_mouse_down = true;
                    if state.is_playing || state.prefs_input.lock_cursor_on_rmb {
                        let _ = state
                            .window
                            .set_cursor_grab(CursorGrabMode::Locked)
                            .or_else(|_| state.window.set_cursor_grab(CursorGrabMode::Confined));
                        state.window.set_cursor_visible(false);
                    }
                } else if !pressed && state.right_mouse_down {
                    state.right_mouse_down = false;
                    let _ = state.window.set_cursor_grab(CursorGrabMode::None);
                    state.window.set_cursor_visible(true);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !state.precision_gizmo.is_active()
                    && !state.is_playing
                    && state.viewport_hovered
                    && state.center_tab == CenterTab::Scene
                {
                    let dy = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => y * 24.0,
                        winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32,
                    };
                    state.camera.zoom(dy * state.prefs_input.scroll_zoom_speed);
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
                            if state.prefs_open
                                && (personal_preferences::capture_key(state, code, ctrl, shift)
                                    || state.controls.bind_key(code))
                            {
                                return;
                            }
                            if code == KeyCode::Escape && state.precision_gizmo.is_active() {
                                precision_view::cancel(state);
                                return;
                            }
                            let scene_keys = !state.precision_gizmo.is_active()
                                && !state.prefs_open
                                && !state.im_ctx.io.want_text_input
                                && state.center_tab == CenterTab::Scene
                                && !state.is_playing
                                && !state.timeline_open;
                            let block_keys = !state.prefs_open
                                && !state.im_ctx.io.want_text_input
                                && !state.is_playing
                                && matches!(
                                    state.center_tab,
                                    CenterTab::VisualScript | CenterTab::Game
                                );
                            let shortcut = if (scene_keys || block_keys)
                                && !event.repeat
                                && !state.modifiers.alt_key()
                                && !state.modifiers.super_key()
                                && !state.right_mouse_down
                            {
                                personal_preferences::chord(code, ctrl, shift)
                                    .and_then(|key| {
                                        personal_preferences::action(&state.prefs_input, &key)
                                    })
                                    .filter(|act| {
                                        scene_keys
                                            || matches!(*act, "Undo" | "Redo" | "Save" | "Play")
                                    })
                            } else {
                                None
                            };
                            if let Some(act) = shortcut {
                                match act {
                                    "Undo" => state.undo(),
                                    "Redo" => state.redo(),
                                    "Save" => {
                                        state.save_scene();
                                    }
                                    "Duplicate" => state.duplicate_selected(),
                                    "Focus" => state.focus_selected(),
                                    "Move" => state.active_tool = TransformTool::Move,
                                    "Rotate" => state.active_tool = TransformTool::Rotate,
                                    "Scale" => state.active_tool = TransformTool::Scale,
                                    "Play" => state.enter_play_mode(),
                                    _ => {}
                                }
                            } else if state.is_playing && code == KeyCode::Escape {
                                play_view::escape(state, event.repeat);
                                // Not a game key: Esc is also the default pause binding.
                                return;
                            } else if state.is_playing
                                && !event.repeat
                                && personal_preferences::chord(code, ctrl, shift).is_some_and(
                                    |key| {
                                        personal_preferences::action(&state.prefs_input, &key)
                                            == Some("Play")
                                    },
                                )
                            {
                                state.exit_play_mode();
                                return;
                            } else if state.is_playing && code == KeyCode::F11 && !event.repeat {
                                play_view::release(state);
                                state.prefs_general.fullscreen_play ^= true;
                                return;
                            } else if scene_keys
                                && !ctrl
                                && !shift
                                && !state.right_mouse_down
                                && !event.repeat
                            {
                                match code {
                                    KeyCode::Home => state.frame_scene(),
                                    KeyCode::KeyQ => state.active_tool = TransformTool::View,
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
                let size = state.window.inner_size();
                if !play_lifecycle::can_render(
                    size.width,
                    size.height,
                    state.window.is_minimized().unwrap_or(false),
                    state.screenshot_path.is_some(),
                ) {
                    state.time.tick();
                    return;
                }
                render_frame(state);
                if state.exit_confirmed {
                    event_loop.exit();
                    return;
                }
                if state.screenshot_path.is_some() {
                    state.screenshot_frames += 1;
                    if state.screenshot_frames >= 12 {
                        state.screenshot_path = None;
                        event_loop.exit();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Hidden windows need not receive OS paint events. The screenshot path already draws
        // to an offscreen texture; pump it without focusing or covering the user's editor.
        if let Some(opening) = &self.opening {
            opening.window.request_redraw();
            // A minimized window gets no paint events and has nothing to wait for.
            let next = std::time::Instant::now() + std::time::Duration::from_millis(12);
            event_loop.set_control_flow(ControlFlow::WaitUntil(next));
        }
        if let Some(state) = self.state.as_ref() {
            if state.screenshot_path.is_some() {
                let id = state.window.id();
                self.window_event(event_loop, id, WindowEvent::RedrawRequested);
            } else {
                let size = state.window.inner_size();
                if play_lifecycle::can_render(
                    size.width,
                    size.height,
                    state.window.is_minimized().unwrap_or(false),
                    false,
                ) {
                    event_loop.set_control_flow(ControlFlow::Poll);
                    state.window.request_redraw();
                } else {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(
                        std::time::Instant::now() + std::time::Duration::from_millis(250),
                    ));
                }
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.state = None;
    }
}

fn render_frame(state: &mut EditorState) {
    state.agent_presence.poll(
        state.document.active.as_deref(),
        !state.is_playing && state.center_tab == CenterTab::Scene,
    );
    if state.agent_presence.previewing {
        state.navigation_drag = None;
    }
    for (level, msg, imported) in state.pipeline.poll() {
        if let Some(path) = imported {
            if let Some(b) = state.browser.as_mut() {
                b.refresh();
            }
            state.asset_filter.clear();
            state.asset_folder = "assets".into();
            state.selected_model_asset = Some(path);
        }
        state.log(level, msg);
    }
    if let Some(b) = state.browser.as_mut() {
        b.begin_frame(
            &state.gpu.device,
            &state.gpu.queue,
            state.gpu.surface_config.format,
            &mut state.im_renderer,
        );
    }

    let dt = state.time.tick();
    let owns_input = state.is_playing
        && !state.is_paused
        && !state.prefs_open
        && !state.im_ctx.io.want_text_input;
    let (mapped_input, pause_action) = state.controls.sample(
        &state.pressed_keys,
        if state.is_playing {
            state.capture.accept_motion(state.right_mouse_down)
        } else {
            state.right_mouse_down
        },
        state.mouse_delta,
        owns_input,
        dt,
    );
    if pause_action && state.is_playing {
        play_lifecycle::set_paused(state, true);
    }
    // Like the Player, the game keeps running while the cursor is free, without input.
    let mapped_input = mapped_input.map(|input| {
        if state.capture.accept_keyboard() {
            input
        } else {
            cairn_scene::PlayInput {
                dt: input.dt,
                ..Default::default()
            }
        }
    });

    let frame_ms = (dt * 1000.0).clamp(0.0, 250.0);
    if state.frame_times.len() >= 96 {
        state.frame_times.remove(0);
    }
    state.frame_times.push(frame_ms);
    assistant::poll(state, dt);

    if let Some(rx) = &state.script_build_rx {
        match rx.try_recv() {
            Ok((level, status, message)) => {
                state.script_build_status = status;
                state.is_compiling_script = false;
                state.script_build_rx = None;
                if level == LogLevel::Ok {
                    state.script_workbench.build_succeeded();
                }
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

    if let Some(input) = mapped_input
        && state.is_playing
        && !state.is_paused
    {
        play_lifecycle::tick(state, input, false);
    }

    if !state.is_playing {
        state.camera.speed = state.prefs_input.fly_speed;
        state.camera.sensitivity = 0.003 * state.prefs_input.mouse_sensitivity;
    }
    let look_delta = GVec2::new(
        state.mouse_delta.x,
        if state.prefs_input.invert_y {
            -state.mouse_delta.y
        } else {
            state.mouse_delta.y
        },
    );
    if state.is_playing {
        // Exactly the Player's view, sway and clip planes included.
        if !play_lifecycle::sync_camera(state) && !state.is_paused {
            let key = |k| state.pressed_keys.contains(&k);
            let [x, y] = state
                .project_settings
                .current
                .input
                .scaled(if state.right_mouse_down {
                    state.mouse_delta.to_array()
                } else {
                    [0.0; 2]
                });
            let input = CameraInput {
                forward: key(KeyCode::KeyW),
                backward: key(KeyCode::KeyS),
                left: key(KeyCode::KeyA),
                right: key(KeyCode::KeyD),
                up: key(KeyCode::KeyE) || key(KeyCode::Space),
                down: key(KeyCode::KeyQ) || key(KeyCode::ControlLeft),
                boost: key(KeyCode::ShiftLeft),
                mouse_delta: GVec2::new(x, y),
            };
            state.camera.update(&input, dt);
        }
    } else if state.agent_presence.previewing {
        // Follow uses a render-only camera and leaves the user's view untouched.
    } else if state.center_tab == CenterTab::Scene
        && let Some((mut pivot, pan)) = state.navigation_drag
    {
        if pan {
            let old = state.camera.position;
            state.camera.pan(state.mouse_delta, old.distance(pivot));
            pivot += state.camera.position - old;
            state.navigation_drag = Some((pivot, true));
        } else {
            state.camera.orbit(pivot, look_delta);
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
            boost: false, // Apply the configured editor-only multiplier below.
            mouse_delta: look_delta,
        };
        let boost = if state.pressed_keys.contains(&KeyCode::ShiftLeft)
            || state.pressed_keys.contains(&KeyCode::ShiftRight)
        {
            state.prefs_input.boost_multiplier
        } else {
            1.0
        };
        state.camera.update(&cam_input, dt * boost);
        let floor = state.scene.forest.map_or(0., |f| {
            f.ground(state.camera.position.x, state.camera.position.z)
        });
        state.camera.position.y = state.camera.position.y.max(floor + 0.25);
    }
    state.mouse_delta = GVec2::ZERO;

    if state.is_playing && !state.play_voices.is_empty() {
        let listener = MixerListener::new(state.camera.position, state.camera.right());
        let voices: Vec<(u64, Vec3)> = state
            .play_voices
            .iter()
            .map(|(id, voice)| (*voice, state.scene.world_position(*id)))
            .collect();
        state.environment_cooldown -= dt;
        let environment = if state.environment_cooldown <= 0.0 {
            state.environment_cooldown = 0.12;
            Some(
                state
                    .environment_probe
                    .sample(&state.scene, listener.position, &voices, None),
            )
        } else {
            None
        };
        if let Ok(mut mix) = state.audio.mixer.lock() {
            mix.set_listener(listener);
            if let Some(frame) = environment {
                mix.apply_environment(frame);
            }
            for (voice, position) in voices {
                mix.set_voice_position(voice, Some(position));
            }
        }
    }

    if !state.is_playing {
        state
            .animation
            .advance(state.scene.play_timeline.as_ref(), dt);
    }
    let view_scene = if !state.is_playing {
        state.animation.preview_scene(&state.scene)
    } else {
        std::borrow::Cow::Borrowed(&state.scene)
    };
    if let Some(project) = &state.project {
        state
            .model_previews
            .update(&project.root_dir, &state.gpu, &mut state.im_renderer);
    }

    if let Some(project) = &state.project {
        state
            .model_previews
            .update(&project.root_dir, &state.gpu, &mut state.im_renderer);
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
    state.scene_renderer.set_show_grid(
        !state.is_playing
            && state.center_tab == CenterTab::Scene
            && state.prefs_graphics.show_infinite_grid,
    );
    state
        .scene_renderer
        .set_volume_post(state.center_tab != CenterTab::Scene || state.prefs_general.scene_post_fx);
    let game_fullscreen = play_view::fullscreen(state);
    let mut display_camera = state.agent_presence.camera(&state.camera);
    if !state.is_playing && state.center_tab == CenterTab::Game {
        // Before Play, the Game tab already shows what Play will open with.
        cairn_play::play_runtime::opening_view(&view_scene, &mut display_camera);
    }
    state.scene_renderer.render_to_view_with_mode(
        &state.gpu.device,
        &state.gpu.queue,
        &mut encoder,
        &state.offscreen.view,
        &state.offscreen.depth.view,
        state.offscreen.width,
        state.offscreen.height,
        &display_camera,
        &view_scene,
        if game_fullscreen {
            ShadingMode::Shaded
        } else {
            state.shading_mode
        },
    );
    let sun_shadow_ticket = state.scene_renderer.sun_shadow_submission_ticket();
    use next_46_debug_overlay::Category as Cat;
    if !game_fullscreen
        && (state.center_tab == CenterTab::Scene
            || (state.is_playing && state.center_tab == CenterTab::Game))
        && [Cat::Collider, Cat::Trigger]
            .into_iter()
            .any(|c| state.overlay_layers.enabled(c))
    {
        state.overlay.begin_frame(state.overlay_layers);
        state.overlay.colliders(&view_scene);
        if let Err(e) = state.overlay.record(
            &state.gpu.device,
            &state.gpu.queue,
            &mut encoder,
            &state.offscreen,
            &display_camera,
        ) {
            if state.overlay_error.as_deref() != Some(e) {
                log::warn!("Viewport overlay: {e}");
                state.overlay_error = Some(e.into());
            }
        } else {
            state.overlay_error = None;
        }
    }
    drop(view_scene);
    state
        .profiler
        .record("RenderEncode", render_start.elapsed());

    state
        .im_platform
        .prepare_frame(&mut state.im_ctx, &state.window);
    state.im_ctx.new_frame();

    if play_view::fullscreen(state) {
        play_view::show(state);
    } else {
        build_editor_ui(state);
    }

    state
        .im_platform
        .prepare_render(&state.im_ctx, &state.window);
    if state.im_ctx.clipboard_dirty {
        let mut clipboard = clipboard::Clipboard;
        state
            .im_platform
            .sync_clipboard(&mut state.im_ctx, &mut clipboard);
    }
    let draw_data = state.im_ctx.render();

    if state.screenshot_frames == 11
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
                            r: 0.0097,
                            g: 0.0097,
                            b: 0.0097,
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
        state
            .scene_renderer
            .confirm_sun_shadow_submission(sun_shadow_ticket);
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

    if state.screenshot_path.is_some() {
        state.gpu.queue.submit(std::iter::once(encoder.finish()));
        state
            .scene_renderer
            .confirm_sun_shadow_submission(sun_shadow_ticket);
        return;
    }
    let Some(surface) = state.gpu.surface.as_ref() else {
        return;
    };
    let output = match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(tex)
        | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
        wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
            let size = state.window.inner_size();
            if size.width > 0 && size.height > 0 {
                state.gpu.resize(size.width, size.height);
            }
            return;
        }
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
                        r: 0.0097,
                        g: 0.0097,
                        b: 0.0097,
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
    state
        .scene_renderer
        .confirm_sun_shadow_submission(sun_shadow_ticket);
    state.gpu.queue.present(output);
}

fn build_editor_ui(state: &mut EditorState) {
    let display = state.im_ctx.io.display_size;
    let ctx = &mut state.im_ctx;

    let mut action_save = false;
    let mut author_action = authoring::Action::default();
    let mut anim_action = next_44_animation_editor::Action::default();
    let mut timeline_open = false;
    let mut build_desktop = false;
    let mut export_pak = false;
    let mut open_scene: Option<(String, bool)> = None;
    let mut save_then_open: Option<String> = None;
    let mut save_then_close = false;
    let mut action_reparent = None;
    let mut action_export_game = false;
    let mut action_new_script = false;
    let mut action_script_language: Option<ScriptLanguage> = None;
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
    let mut action_toggle_pause = false;
    let mut action_post = false;
    let mut action_preset = None;
    let mut play_here = false;
    let mut open_blocks = false;
    let mut action_frame_scene = false;
    let mut action_focus_selected = false;
    let mut action_add_component: Option<&'static str> = None;
    let mut action_delete_selected = false;
    let mut action_reset_transform = false;
    let mut action_snap_ground = false;
    let mut action_clear_console = false;
    let mut action_reload_models = false;
    let mut reveal_asset = false;
    let mut action_add_model: Option<String> = None;
    let mut inspector_drawn = false;
    let mut asset_drop_before = None;
    let mut scene_look: Option<(lookdev::Look, bool)> = None;
    let mut forest_change = None;
    if !ctx.io.mouse_down[ImMouseButton::Left as usize] {
        state.lighting_drag = false;
    }
    let mut just_opened_add_comp = false;
    let mut vp_screen_rect: Option<Rect> = None;

    // 1. Top Menu Bar + Toolbar
    let bar_h = if state.close_requested
        || state.document.issue.is_some()
        || state.document.pending_open.is_some()
    {
        cairn_rimgui::BAR_HEIGHT + 30.0
    } else {
        cairn_rimgui::BAR_HEIGHT
    };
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
    // The frame padding sets the height of the menu bar, and only that.
    let slack = (cairn_rimgui::MENU_HEIGHT - ctx.fonts.font_size) * 0.5;
    ctx.push_style_var_vec2(StyleVar::FramePadding, Vec2::new(8.0, slack));
    let bar_open = ctx.begin_ex("##cairn_topbar", None, bar_flags);
    ctx.pop_style_var(1);
    if bar_open {
        if begin_menu_bar(ctx) {
            ctx.set_cursor_screen_pos(Vec2::new(4.0, 1.0));
            if begin_menu(ctx, "File") {
                if menu_item(
                    ctx,
                    &format!(
                        "Save Scene ({})",
                        state.prefs_input.find_binding("Save").unwrap_or("unbound")
                    ),
                    false,
                ) {
                    action_save = true;
                }
                if let Some(project) = &state.project
                    && menu_item(ctx, "Open project entry scene", false)
                {
                    open_scene = Some((project.entry_scene.to_string_lossy().into_owned(), false));
                }
                build_desktop |= state
                    .build_profiles_menu
                    .show(ctx, state.project.as_ref().map(|p| p.root_dir.as_path()));
                if menu_item(ctx, "Export saved project (.pak)", false) {
                    export_pak = true;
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
                if menu_item(
                    ctx,
                    &format!(
                        "Undo ({})",
                        state.prefs_input.find_binding("Undo").unwrap_or("unbound")
                    ),
                    false,
                ) {
                    action_undo = true;
                }
                if menu_item(
                    ctx,
                    &format!(
                        "Redo ({})",
                        state.prefs_input.find_binding("Redo").unwrap_or("unbound")
                    ),
                    false,
                ) {
                    action_redo = true;
                }
                separator(ctx);
                if menu_item(
                    ctx,
                    &format!(
                        "Duplicate ({})",
                        state
                            .prefs_input
                            .find_binding("Duplicate")
                            .unwrap_or("unbound")
                    ),
                    false,
                ) {
                    action_duplicate = true;
                }
                separator(ctx);
                if menu_item(ctx, "Preferences...", false) {
                    state.prefs_open = true;
                    state.prefs_category = prefs_store::PrefsCategory::General;
                }
                if menu_item(ctx, "Project Settings...", false) {
                    state.project_settings.open = true;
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
                if menu_item(ctx, "Post-processing (whole scene)", false) {
                    action_post = true;
                }
                if menu_item(ctx, "Forest landscape...", state.scene.forest.is_some())
                    && !state.is_playing
                {
                    state.side = SideTab::Lighting;
                    if state.scene.forest.is_none() && state.document.active.is_some() {
                        forest_change = Some(Some(cairn_scene::ForestSettings {
                            horizon: true,
                            cloud_cover: Some(
                                cairn_scene::ForestSettings::default().rain_cloud_cover(),
                            ),
                            ..Default::default()
                        }));
                    }
                }
                for (preset, label) in scene_presets::Preset::ALL {
                    if menu_item(ctx, label, false) && !state.is_playing {
                        action_preset = Some(preset);
                    }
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
                    ("Post Process Volume", "Post Process Volume"),
                ] {
                    if menu_item(ctx, label, false) {
                        action_add_component = Some(key);
                    }
                }
                end_menu(ctx);
            }
            if begin_menu(ctx, "View") {
                if menu_item(ctx, "Agent Presence", state.agent_presence.open) {
                    state.agent_presence.open = !state.agent_presence.open;
                }
                if menu_item(ctx, "Render Debugger", state.render_debugger.open) {
                    state.render_debugger.open = !state.render_debugger.open;
                }
                if menu_item(
                    ctx,
                    &format!(
                        "Focus Selected ({})",
                        state.prefs_input.find_binding("Focus").unwrap_or("unbound")
                    ),
                    false,
                ) {
                    action_focus_selected = true;
                }
                if menu_item(ctx, "Frame Scene (Home)", false) {
                    action_frame_scene = true;
                }
                separator(ctx);
                for (cat, label) in [
                    (
                        next_46_debug_overlay::Category::Collider,
                        "Collider wireframes",
                    ),
                    (next_46_debug_overlay::Category::Trigger, "Trigger volumes"),
                ] {
                    let on = state.overlay_layers.enabled(cat);
                    if menu_item(ctx, label, on) {
                        state.overlay_layers.set(cat, !on);
                    }
                }
                if let Some(e) = &state.overlay_error {
                    text_disabled(ctx, e);
                }
                if menu_item(ctx, "Snap transform increments", state.grid_snap) {
                    state.grid_snap = !state.grid_snap;
                }
                if menu_item(ctx, "Reset Layout", false) {
                    state.reset_layout = true;
                }
                end_menu(ctx);
            }
            end_menu_bar(ctx);
        }
        let bar = cairn_rimgui::Workspace {
            width: display.x,
            scene: &state.scene.name,
            playing: state.is_playing,
            paused: state.is_paused,
            dirty: state.dirty,
            assistant: state.side == SideTab::Assistant,
            busy: state.assistant.busy(),
        };

        match workspace_bar(ctx, &bar) {
            Some(TransportAction::Assistant) => {
                state.side = match state.side {
                    SideTab::Assistant => SideTab::Object,
                    _ => SideTab::Assistant,
                };
            }
            Some(TransportAction::TogglePlay) => action_toggle_play = true,
            Some(TransportAction::TogglePause) if state.is_playing => action_toggle_pause = true,
            Some(TransportAction::Step) if state.is_playing && state.is_paused => {
                action_step = true
            }
            _ => (),
        }
        if state.close_requested
            || state.document.issue.is_some()
            || state.document.pending_open.is_some()
        {
            ctx.set_cursor_pos(Vec2::new(14.0, cairn_rimgui::BAR_HEIGHT + 3.0));
        }
        if state.close_requested {
            text_colored(ctx, C_WARN, "Close without losing changes?");
            ctx.same_line();
            if small_button(ctx, "Save and close") {
                save_then_close = true
            }
            ctx.same_line();
            if small_button(ctx, "Discard and close") {
                state.exit_confirmed = true
            }
            ctx.same_line();
            if small_button(ctx, "Keep editing") {
                state.close_requested = false
            }
        } else if let Some(target) = state.document.pending_open.clone() {
            text_colored(ctx, C_WARN, "Unsaved scene. Open another?");
            ctx.same_line();
            if small_button(ctx, "Save and open") {
                save_then_open = Some(target.clone())
            }
            ctx.same_line();
            if small_button(ctx, "Discard and open") {
                open_scene = Some((target.clone(), true))
            }
            ctx.same_line();
            if small_button(ctx, "Cancel") {
                state.document.pending_open = None
            }
            ctx.same_line();
            text_disabled(ctx, &target);
        } else if let Some(message) = state.document.issue.clone() {
            if state.document.active.is_some() {
                if small_button(ctx, "Dismiss") {
                    state.document.issue = None
                }
                ctx.same_line();
            }
            text_colored(
                ctx,
                C_WARN,
                if state.document.active.is_none() {
                    "READ-ONLY RECOVERY"
                } else {
                    "SCENE NOTICE"
                },
            );
            ctx.same_line();
            text(ctx, &message);
            if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
                rimgui::set_tooltip(ctx, &message);
            }
        }
    }
    ctx.end();
    ctx.pop_style_var(1);

    // Docked editor panels with three draggable splitters.
    if state.reset_layout {
        state.split_left_frac = 0.18;
        state.split_right_frac = 0.23;
        state.split_bottom_frac = 0.29;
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
    let footer_h = 25.0_f32;
    let content_h = (display.y - bar_h - footer_h).max(300.0);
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

    let panel_flags = WindowFlags::NO_TITLE_BAR
        | WindowFlags::NO_RESIZE
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_COLLAPSE
        | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS;
    let layout_cond = Cond::ALWAYS;
    let slot_rects = [
        Rect::from_coords(0.0, bar_h, left_w, bar_h + main_h), // 0: Left
        Rect::from_coords(left_w, bar_h, left_w + center_w, bar_h + main_h), // 1: Center
        Rect::from_coords(left_w + center_w, bar_h, display.x, bar_h + content_h), // 2: Right
        Rect::from_coords(0.0, bar_h + main_h, bottom_w, bar_h + main_h + bottom_h), // 3: Bottom
    ]
    .map(|r| Rect::from_coords(r.min.x + 1.0, r.min.y + 1.0, r.max.x - 1.0, r.max.y - 1.0));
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
        cairn_rimgui::tabs(ctx, "hierarchy", &["Hierarchy"], 0);
        ctx.set_next_item_width(ctx.get_content_region_avail().x);
        input_text_hint(
            ctx,
            "##hfilter",
            "Find an object...",
            &mut state.hierarchy_filter,
            64,
        );
        let mouse_button = ImMouseButton::Left as usize;
        if let Some((_, active)) = &mut state.hierarchy_drag {
            *active |= ctx.io.is_mouse_dragging(ImMouseButton::Left, 5.0);
        }
        let drag_source = state
            .hierarchy_drag
            .filter(|(_, active)| *active)
            .map(|(id, _)| id);
        let mut drop_target = None;
        let scene_label = format!("{}##hierarchy_root", state.scene.name);
        if cairn_rimgui::selectable(ctx, &scene_label, state.selected_entity_id.is_none()) {
            state.selected_entity_id = None;
        }
        if hierarchy_drop_hovered(ctx, hierarchy_rect) {
            drop_target = Some(None);
            if drag_source.is_some() {
                draw_hierarchy_drop_target(ctx);
            }
        }

        let rows = build_hierarchy_rows(
            &state.scene,
            &state.collapsed_entities,
            &state.hierarchy_filter,
        );
        for (id, depth, has_children) in rows {
            let Some(ent) = state.scene.entities.iter().find(|e| e.id == id) else {
                continue;
            };
            let indent = depth.min(16) as f32 * 14.0 + 2.0;
            ctx.indent(indent);
            if has_children {
                let open = !state.collapsed_entities.contains(&id);
                if cairn_rimgui::fold(ctx, &format!("##children_{id}"), open)
                    && !state.collapsed_entities.remove(&id)
                {
                    state.collapsed_entities.insert(id);
                }
            } else {
                ctx.dummy(Vec2::new(14.0, 20.0));
            }
            ctx.same_line_ex(0.0, 2.0);
            let icon = if ent.camera_component.is_some() {
                cairn_rimgui::ObjectIcon::Camera
            } else if ent.light.is_some() {
                cairn_rimgui::ObjectIcon::Light
            } else if ent.mesh_path.is_some() {
                cairn_rimgui::ObjectIcon::Model
            } else if ent.has_mesh_renderer {
                cairn_rimgui::ObjectIcon::Mesh
            } else {
                cairn_rimgui::ObjectIcon::Empty
            };
            let dimmed = !state.scene.is_effectively_visible(id);
            if cairn_rimgui::hierarchy_row(
                ctx,
                id,
                &ent.name,
                icon,
                state.selected_entity_id == Some(id),
                dimmed,
            ) {
                state.selected_entity_id = Some(id);
            }
            if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
                if ctx.io.mouse_clicked[mouse_button] {
                    state.selected_entity_id = Some(id);
                    state.hierarchy_drag = Some((id, false));
                    if ctx.io.mouse_double_clicked[mouse_button] {
                        action_focus_selected = true;
                    }
                }
                if ctx.io.mouse_clicked[ImMouseButton::Right as usize] {
                    state.selected_entity_id = Some(id);
                    ctx.open_popup("##hierarchy_ctx");
                }
            }
            if drag_source.is_some_and(|src| !state.scene.is_descendant(id, src))
                && hierarchy_drop_hovered(ctx, hierarchy_rect)
            {
                drop_target = Some(Some(id));
                draw_hierarchy_drop_target(ctx);
            }
            ctx.unindent(indent);
        }
        if !ctx.io.mouse_down[mouse_button] {
            state.hierarchy_drag = None;
            if let (Some(child), Some(parent)) = (drag_source, drop_target) {
                action_reparent = Some((child, parent));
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
                if menu_item(
                    ctx,
                    &format!(
                        "Duplicate ({})",
                        state
                            .prefs_input
                            .find_binding("Duplicate")
                            .unwrap_or("unbound")
                    ),
                    false,
                ) {
                    action_duplicate = true;
                }
                if menu_item(
                    ctx,
                    &format!(
                        "Focus ({})",
                        state.prefs_input.find_binding("Focus").unwrap_or("unbound")
                    ),
                    false,
                ) {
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
    ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(1.0, 1.0));
    state.viewport_hovered = false;
    let mut cards_over = None;
    if ctx.begin_ex("Viewport", None, panel_flags | WindowFlags::NO_SCROLLBAR) {
        if let Some(tab) = state.initial_workspace.as_deref().and_then(|w| match w {
            "code" => Some(CenterTab::Code),
            "prefabs" => Some(CenterTab::Prefabs),
            "materials" => Some(CenterTab::Materials),
            "visual" => Some(CenterTab::VisualScript),
            _ => None,
        }) {
            state.center_tab = tab;
        }
        if state.initial_workspace.as_deref() == Some("ai-settings") {
            state.prefs_open = true;
            state.prefs_category = prefs_store::PrefsCategory::Assistant;
        }
        // The game has the floor while it runs.
        let shown = if state.is_playing { 3 } else { 6 };
        let labels = CenterTab::ALL.map(CenterTab::label);
        let on = CenterTab::ALL.iter().position(|t| *t == state.center_tab);
        if let Some(i) = cairn_rimgui::tabs(ctx, "center", &labels[..shown], on.unwrap_or_default())
            && !(state.is_playing && i == 0)
        {
            state.center_tab = CenterTab::ALL[i];
        }

        if let Some(tab) = state.center_tab.authoring() {
            if ctx.begin_child("##authoring_canvas", Vec2::new(0.0, 0.0)) {
                author_action = state.authoring.show(
                    ctx,
                    tab,
                    &state.scene,
                    state.selected_entity_id,
                    (
                        state.project.as_ref().map(|p| p.root_dir.as_path()),
                        state.document.active.as_deref(),
                    ),
                    !state.is_playing && state.document.active.is_some(),
                );
            }
            ctx.end_child();
        } else if state.center_tab == CenterTab::Code {
            let debugging = state.script_workbench.show(
                ctx,
                state.project.as_ref().map(|p| p.root_dir.as_path()),
                state.document.active.as_deref(),
                state.is_playing,
                state.prefs_scripting.hot_reload_enabled,
            );
            if !debugging {
                let language = state
                    .project
                    .as_ref()
                    .map(|p| p.script_language)
                    .unwrap_or_default();
                ctx.begin_disabled(state.project.is_none());
                if button(ctx, &format!("New scripts: {} (switch)", language.label())) {
                    action_script_language = Some(language.other());
                }
                ctx.end_disabled();
                ctx.same_line_ex(0.0, 6.0);
                if button(ctx, &format!("New {} Script", language.label())) {
                    action_new_script = true;
                }
                ctx.same_line_ex(0.0, 6.0);
                if button(ctx, "Save") {
                    action_save_script = true;
                }
                ctx.same_line_ex(0.0, 6.0);
                let build_label = if state.is_compiling_script {
                    "Building..."
                } else if state.script_editor_path.ends_with(".cs") {
                    "Build C#"
                } else {
                    "Build Rust DLL"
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
                    if language == ScriptLanguage::CSharp {
                        "scripts/MyScript.cs"
                    } else {
                        "scripts/MyScript.rs"
                    },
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
            }
        } else {
            cairn_rimgui::toolbar_begin(ctx);
            let toolbar_width = ctx.get_content_region_avail().x;
            if chip(ctx, state.shading_mode.label(), false) {
                state.shading_mode = state.shading_mode.next();
            }
            if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
                rimgui::set_tooltip(ctx, "How surfaces are drawn. Click for the next way.");
            }
            ctx.same_line_ex(0.0, 2.0);
            if chip(ctx, if state.camera.is_2d { "2D" } else { "3D" }, false) {
                state.camera.is_2d = !state.camera.is_2d;
            }
            if toolbar_width >= 430.0 {
                let grid = &mut state.prefs_graphics.show_infinite_grid;
                ctx.same_line_ex(0.0, 2.0);
                *grid ^= chip(ctx, "Grid", *grid);
                let effects = &mut state.prefs_general.scene_post_fx;
                ctx.same_line_ex(0.0, 2.0);
                *effects ^= chip(ctx, "Post FX", *effects);
            }
            if toolbar_width >= 540.0 {
                ctx.same_line_ex(0.0, 2.0);
                if state.center_tab == CenterTab::Scene && !state.is_playing {
                    play_here = chip(ctx, "Play here", false);
                    if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
                        rimgui::set_tooltip(ctx, "Start Play with the player at this view.");
                    }
                } else {
                    let whole = &mut state.prefs_general.fullscreen_play;
                    *whole ^= chip(ctx, "Whole window", *whole);
                }
            }
            if state.is_playing && toolbar_width >= 820.0 {
                ctx.same_line_ex(0.0, 10.0);
                text_colored(ctx, C_GREEN_OK, &format!("PLAYING{}", state.play_hp_text));
            }
            cairn_rimgui::toolbar_end(ctx);
            if state.agent_presence.previewing {
                text_colored(
                    ctx,
                    im_col32(107, 211, 255, 255),
                    "Following MCP camera - read-only",
                );
                ctx.same_line();
                if button(ctx, "Return to my camera") {
                    state.agent_presence.stop_follow();
                }
            }
            let avail = ctx.get_content_region_avail();
            let vw = avail.x.max(64.0);
            let vh = avail.y.max(64.0);
            let scale = state.im_platform.scale_factor() as f32;
            state.viewport_size_px = [(vw * scale).round() as u32, (vh * scale).round() as u32];

            let vp_pos = ctx.get_cursor_screen_pos();
            image(ctx, TEX_ID_VIEWPORT, Vec2::new(vw, vh));
            let vp_rect = Rect::from_coords(vp_pos.x, vp_pos.y, vp_pos.x + vw, vp_pos.y + vh);
            vp_screen_rect = (!state.agent_presence.previewing).then_some(vp_rect);
            let mouse = ctx.io.mouse_pos;
            let corner = Vec2::new(vp_pos.x + 10.0, vp_pos.y + 10.0);
            let tools = Rect::new(corner, corner + cairn_rimgui::TOOLS);
            state.viewport_hovered = !state.agent_presence.previewing
                && vp_rect.contains(mouse)
                && !tools.contains(mouse)
                && !state.assistant.covers(mouse);
            cards_over =
                (state.center_tab == CenterTab::Scene && !state.is_playing).then_some(vp_rect);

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

            if state.center_tab == CenterTab::Scene && !state.is_playing {
                let projection = if state.camera.is_2d { "Iso" } else { "Persp" };
                cairn_rimgui::view_badge(ctx, vp_pos, vp_rect.max, projection);
            }
            let mut gizmo_consumed_click = false;

            // 3D Transform Gizmo + Unity-style Orientation Triad (Scene View, clipped to 3D viewport)
            if !state.is_playing
                && state.center_tab == CenterTab::Scene
                && !state.agent_presence.previewing
            {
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
                // 1. 2D billboard icons in 3D Scene View for non-mesh entities (Camera, Light, Audio)
                let mut hovered_icon_id: Option<u64> = None;
                for ent in &state.scene.entities {
                    if !state.prefs_general.show_gizmo_icons
                        || !state.scene.is_effectively_visible(ent.id)
                    {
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
                                im_col32(240, 240, 240, 245)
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
                    if !state.prefs_general.show_collab_cameras {
                        break;
                    }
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

                state.agent_presence.draw(ctx, &project);
                let view = assistant::View {
                    scene: &state.scene,
                    renderer: &state.scene_renderer,
                    camera: &state.camera,
                    small: &state.fonts.small,
                    area: vp_rect,
                };
                assistant::outline(&state.assistant, ctx, &view, &project);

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
                        let (min, max) = state
                            .scene
                            .entities
                            .iter()
                            .find(|e| e.id == sel_id)
                            .and_then(|e| e.mesh_path.as_deref())
                            .and_then(|path| state.scene_renderer.model_bounds(path))
                            .unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
                        let world_corners =
                            box_corners(min, max).map(|p| model.transform_point3(p));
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
                        let col = im_col32(240, 240, 240, 220);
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

                    let allow_press = state.viewport_hovered
                        && !gizmo_consumed_click
                        && state.dragging_asset.is_none()
                        && state.navigation_drag.is_none()
                        && !state.right_mouse_down;
                    gizmo_consumed_click |= state.precision_gizmo.draw(
                        ctx,
                        &mut state.scene,
                        &state.camera,
                        sel_id,
                        state.active_tool,
                        vp_rect,
                        allow_press,
                        state.grid_snap,
                    );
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
                && state.center_tab == CenterTab::Scene
                && state.dragging_asset.is_none()
                && !state.is_playing
                && ctx.io.mouse_clicked[ImMouseButton::Left as usize]
            {
                let uv = GVec2::new((mouse.x - vp_pos.x) / vw, (mouse.y - vp_pos.y) / vh);
                let (origin, dir) = state.camera.screen_ray(uv, vw / vh);
                state.selected_entity_id =
                    state.scene.pick_entity_with_bounds(origin, dir, |entity| {
                        entity
                            .mesh_path
                            .as_deref()
                            .and_then(|path| state.scene_renderer.model_bounds(path))
                    });
            }

            let tool = match state.active_tool {
                TransformTool::Move => Some(cairn_rimgui::ViewportTool::Move),
                TransformTool::Rotate => Some(cairn_rimgui::ViewportTool::Rotate),
                TransformTool::Scale => Some(cairn_rimgui::ViewportTool::Scale),
                TransformTool::View => None,
            };
            if state.center_tab == CenterTab::Scene
                && !state.is_playing
                && let Some(tool) = cairn_rimgui::viewport_tools(ctx, corner, tool)
            {
                state.active_tool = match tool {
                    cairn_rimgui::ViewportTool::Move => TransformTool::Move,
                    cairn_rimgui::ViewportTool::Rotate => TransformTool::Rotate,
                    cairn_rimgui::ViewportTool::Scale => TransformTool::Scale,
                };
            }
        }
    }
    ctx.end();
    ctx.pop_style_var(1);

    if let Some(view) = cards_over {
        let view = assistant::View {
            scene: &state.scene,
            renderer: &state.scene_renderer,
            camera: &state.camera,
            small: &state.fonts.small,
            area: view,
        };
        state.assistant.cards(ctx, &view);
    }

    // 5. Panel: Inspector / Lighting
    let inspector_rect = i_rect;
    ctx.set_next_window_pos(i_rect.min, layout_cond);
    ctx.set_next_window_size(
        Vec2::new(i_rect.max.x - i_rect.min.x, i_rect.max.y - i_rect.min.y),
        layout_cond,
    );
    if ctx.begin_ex("Inspector", None, panel_flags) {
        let tabs = [
            (SideTab::Object, "Inspector"),
            (SideTab::Lighting, "Lighting"),
            (SideTab::Assistant, "AI"),
        ];
        let on = tabs.iter().position(|t| t.0 == state.side).unwrap_or(0);
        if let Some(i) = cairn_rimgui::tabs(ctx, "side", &tabs.map(|t| t.1), on) {
            state.side = tabs[i].0;
        }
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
        if state.side == SideTab::Assistant {
            state.assistant.chat(ctx, &state.fonts.small);
        } else if state.side == SideTab::Object {
            if let Some(sel_id) = state.selected_entity_id {
                let inspector_before = state
                    .scene
                    .entities
                    .iter()
                    .find(|e| e.id == sel_id)
                    .cloned();
                let post_volume_center = state.scene.world_position(sel_id);
                let post_volume_visible = state.scene.is_effectively_visible(sel_id);
                let post_volume_eye = state.agent_presence.camera(&state.camera).position;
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
                    let object_kind = if ent.camera_component.is_some() {
                        "Camera"
                    } else if ent.light.is_some() {
                        "Light"
                    } else if ent.mesh_path.is_some() {
                        "Model instance"
                    } else if ent.has_mesh_renderer {
                        "Mesh object"
                    } else {
                        "Scene object"
                    };
                    let icon = if ent.camera_component.is_some() {
                        cairn_rimgui::ObjectIcon::Camera
                    } else if ent.light.is_some() {
                        cairn_rimgui::ObjectIcon::Light
                    } else if ent.has_mesh_renderer {
                        cairn_rimgui::ObjectIcon::Mesh
                    } else {
                        cairn_rimgui::ObjectIcon::Empty
                    };
                    cairn_rimgui::object_line(ctx, icon);
                    checkbox(ctx, "##visible", &mut ent.visible);
                    if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
                        rimgui::set_tooltip(ctx, "Visible");
                    }
                    ctx.same_line_ex(0.0, 2.0);
                    let room = ctx.get_content_region_avail().x - 72.0;
                    ctx.set_next_item_width(room.max(60.0));
                    input_text_hint(ctx, "##ename", "GameObject name", &mut ent.name, 64);
                    ctx.same_line_ex(0.0, 8.0);
                    checkbox(ctx, "Static", &mut ent.is_static);
                    text_disabled(ctx, &format!("{object_kind}   #{}", ent.id));
                    ctx.spacing();

                    if cairn_rimgui::transform_header(ctx) {
                        let mut pos = [ent.position.x, ent.position.y, ent.position.z];
                        if transform_row(ctx, "Position", &mut pos, 0.05, -500.0, 500.0) {
                            ent.position = Vec3::from_array(pos);
                        }
                        let mut rot = [ent.rotation_deg.x, ent.rotation_deg.y, ent.rotation_deg.z];
                        if transform_row(ctx, "Rotation", &mut rot, 0.5, -360.0, 360.0) {
                            ent.rotation_deg = Vec3::from_array(rot);
                        }
                        let mut scl = [ent.scale.x, ent.scale.y, ent.scale.z];
                        if transform_row(ctx, "Scale", &mut scl, 0.05, 0.05, 100.0) {
                            ent.scale = Vec3::from_array(scl);
                        }
                        if button(ctx, "Reset Transform") {
                            ent.position = Vec3::ZERO;
                            ent.rotation_deg = Vec3::ZERO;
                            ent.scale = Vec3::ONE;
                        }
                        ctx.same_line();
                        if button(ctx, "Snap Ground") {
                            ent.position.y = ent.scale.y * 0.5;
                        }
                    }

                    if ent.has_mesh_renderer {
                        let mut keep = true;
                        if component_header(ctx, "Mesh Renderer", &mut keep) {
                            if let Some(path) = &ent.mesh_path {
                                let glb = path.to_ascii_lowercase().ends_with(".glb");
                                let bounds = state.scene_renderer.model_bounds(path);
                                let texture = if glb && state.project.is_some() {
                                    state.model_previews.request(path)
                                } else {
                                    None
                                };
                                cairn_rimgui::eyebrow(
                                    ctx,
                                    "SOURCE ASSET",
                                    if glb { "glTF binary" } else { "glTF" },
                                );
                                if let Some(texture) = texture {
                                    let width = ctx.get_content_region_avail().x.min(350.0);
                                    let h = (width * 0.49).clamp(50.0, 150.0);
                                    let p = ctx.get_cursor_screen_pos();
                                    ctx.current_draw_list_mut().add_rect_filled_ex(
                                        p,
                                        Vec2::new(p.x + width, p.y + h),
                                        im_col32(50, 50, 50, 255),
                                        5.0,
                                        rimgui::DrawFlags::NONE,
                                    );
                                    let iw = (h * 160.0 / 90.0).min(width);
                                    let ih = iw * 90.0 / 160.0;
                                    let ix = p.x + (width - iw) * 0.5;
                                    let iy = p.y + (h - ih) * 0.5;
                                    rimgui::engine::image_widgets::draw_image_quad(
                                        ctx.current_draw_list_mut(),
                                        texture,
                                        Rect::from_coords(ix, iy, ix + iw, iy + ih),
                                        Vec2::ZERO,
                                        Vec2::new(1.0, 1.0),
                                        im_col32(255, 255, 255, 255),
                                        0,
                                        4.0,
                                    );
                                    ctx.dummy(Vec2::new(width, h));
                                }
                                rimgui::text_wrapped(ctx, path);
                                if let Some((min, max)) = bounds {
                                    let e = max - min;
                                    text_disabled(
                                        ctx,
                                        &format!("Bounds   {:.2} x {:.2} x {:.2}", e.x, e.y, e.z),
                                    );
                                }
                                text_disabled(ctx, "Materials from source model");
                                if small_button(ctx, "Frame object") {
                                    action_focus_selected = true;
                                }
                                if state.project.is_some()
                                    && Path::new(path).components().all(|p| {
                                        matches!(
                                            p,
                                            std::path::Component::Normal(_)
                                                | std::path::Component::CurDir
                                        )
                                    })
                                {
                                    ctx.same_line_ex(0.0, 5.0);
                                    if small_button(ctx, "Show in Project") {
                                        reveal_asset = true;
                                        let rel = path.replace('\\', "/");
                                        state.asset_folder = rel
                                            .rsplit_once('/')
                                            .map_or_else(String::new, |(folder, _)| {
                                                folder.to_owned()
                                            });
                                        state.asset_filter.clear();
                                        state.selected_model_asset = Some(rel);
                                    }
                                }
                            } else {
                                text(ctx, &format!("Mesh: {:?}", ent.mesh));
                            }
                        }
                        if !keep {
                            remove_mesh = true;
                        }
                        slider_float(ctx, "Opacity", &mut ent.opacity, 0.0, 1.0);
                        if ent.mesh_path.is_none()
                            && collapsing_header_ex(ctx, "PBR Material Properties", true)
                        {
                            color_edit3(ctx, "Albedo", &mut ent.color);
                            slider_float(ctx, "Roughness", &mut ent.roughness, 0.0, 1.0);
                            slider_float(ctx, "Metallic", &mut ent.metallic, 0.0, 1.0);
                            property_toggle(ctx, "Normal Map", &mut ent.normal_map);
                            slider_float(ctx, "AO", &mut ent.ao, 0.0, 1.0);
                            if small_button(ctx, "Mirror") {
                                ent.color = [0.96, 0.97, 0.99];
                                ent.metallic = 1.0;
                                ent.roughness = 0.04;
                                ent.normal_map = false;
                            }
                            ctx.same_line();
                            if small_button(ctx, "Gold") {
                                ent.color = [1.0, 0.78, 0.34];
                                ent.metallic = 1.0;
                                ent.roughness = 0.08;
                                ent.normal_map = false;
                            }
                            ctx.same_line();
                            if small_button(ctx, "Matte") {
                                ent.metallic = 0.0;
                                ent.roughness = 0.85;
                            }
                        }
                    }

                    if let Some(rb) = &mut ent.rigidbody {
                        let mut keep = true;
                        if component_header(ctx, "Rigidbody", &mut keep) {
                            drag_float(ctx, "Mass", &mut rb.mass, 0.1, 0.01, 1000.0);
                            drag_float(ctx, "Drag", &mut rb.drag, 0.05, 0.0, 100.0);
                            property_toggle(ctx, "Use Gravity", &mut rb.use_gravity);
                            property_toggle(ctx, "Is Kinematic", &mut rb.is_kinematic);
                        }
                        if !keep {
                            remove_rb = true;
                        }
                    }

                    if let Some(col) = &mut ent.box_collider {
                        let mut keep = true;
                        if component_header(ctx, "Box Collider", &mut keep) {
                            let mut sz = [col.size.x, col.size.y, col.size.z];
                            if drag_float3(ctx, "Size", &mut sz, 0.05, 0.05, 100.0) {
                                col.size = Vec3::from_array(sz);
                            }
                            property_toggle(ctx, "Is Trigger", &mut col.is_trigger);
                        }
                        if !keep {
                            remove_col = true;
                        }
                    }

                    if let Some(lgt) = &mut ent.light {
                        let mut keep = true;
                        if component_header(ctx, "Light", &mut keep) {
                            color_edit3(ctx, "Color", &mut lgt.color);
                            slider_float(ctx, "Intensity", &mut lgt.intensity, 0.0, 10.0);
                            drag_float(ctx, "Range", &mut lgt.range, 0.5, 0.1, 200.0);
                        }
                        if !keep {
                            remove_light = true;
                        }
                    }

                    if let Some(cam) = &mut ent.camera_component {
                        let mut keep = true;
                        if component_header(ctx, "Camera", &mut keep) {
                            slider_float(ctx, "FOV", &mut cam.fov_deg, 15.0, 120.0);
                            property_toggle(ctx, "Main Camera", &mut cam.is_main);
                            if cam.is_main {
                                // Play and the Player read this choice from the tag.
                                const VIEWS: [(&str, &str); 4] = [
                                    ("Untagged", "Hold right mouse"),
                                    ("FirstPersonCursor", "Mouse look"),
                                    ("CinematicWalk", "Mouse look, smooth walk and sway"),
                                    ("SmoothWalk", "Hold right mouse, smooth walk"),
                                ];
                                let now = VIEWS.iter().find(|(tag, _)| *tag == ent.tag);
                                let label = now.map_or("Hold right mouse", |v| v.1);
                                if cairn_rimgui::begin_combo(ctx, "Look in Play", label) {
                                    for (tag, label) in VIEWS {
                                        if rimgui::selectable(ctx, label, ent.tag == tag) {
                                            ent.tag = tag.into();
                                        }
                                    }
                                    rimgui::end_combo(ctx);
                                }
                            }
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
                        let mut keep = true;
                        if component_header(ctx, "Script", &mut keep) {
                            property_toggle(ctx, "Enabled##sc", &mut sc.enabled);
                            input_text_hint(ctx, "##scname", "Script name", &mut sc.name, 64);
                        }
                        if !keep {
                            remove_script = true;
                        }
                    }

                    if let Some(au) = &mut ent.audio_source {
                        let mut keep = true;
                        if component_header(ctx, "Audio Source", &mut keep) {
                            input_text_hint(ctx, "##auclip", "Clip path", &mut au.clip, 128);
                            slider_float(ctx, "Volume", &mut au.volume, 0.0, 1.0);
                            property_toggle(ctx, "Loop", &mut au.looping);
                            property_toggle(ctx, "Play On Awake", &mut au.play_on_awake);
                        }
                        if !keep {
                            remove_audio = true;
                        }
                    }

                    if let Some(health) = &mut ent.health {
                        let mut keep = true;
                        if component_header(ctx, "Health", &mut keep) {
                            let hp_changed =
                                drag_float(ctx, "HP", &mut health.hp, 1.0, 0.0, 10000.0);
                            let max_changed =
                                drag_float(ctx, "Max HP", &mut health.max_hp, 1.0, 1.0, 10000.0);
                            if hp_changed || max_changed {
                                health.hp = health.hp.clamp(0.0, health.max_hp.max(1.0));
                            }
                            text_disabled(ctx, if health.alive { "Alive" } else { "Dead" });
                        }
                        if !keep {
                            remove_health = true;
                        }
                    }

                    if let Some(trigger) = &mut ent.trigger {
                        let mut keep = true;
                        if component_header(ctx, "Trigger Volume", &mut keep) {
                            property_toggle(ctx, "Enabled##trig", &mut trigger.enabled);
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
                        let mut keep = true;
                        if component_header(ctx, "Checkpoint", &mut keep) {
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
                        let mut keep = true;
                        if component_header(ctx, "Spawner", &mut keep) {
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
                            if spawner.waves.is_empty() && small_button(ctx, "Add initial wave") {
                                spawner.add_wave(SpawnWave::new(
                                    "Wave",
                                    vec![SpawnEntry::new("Cube", 1)],
                                ));
                            }
                            if let Some(wave) = spawner.waves.first_mut() {
                                if wave.entries.is_empty() && small_button(ctx, "Add initial entry")
                                {
                                    wave.entries.push(SpawnEntry::new("Cube", 1));
                                }
                                if let Some(entry) = wave.entries.first_mut() {
                                    input_text_hint(
                                        ctx,
                                        "##prefab",
                                        "Prefab name",
                                        &mut entry.prefab_id,
                                        64,
                                    );
                                    let mut count = entry.count as f32;
                                    if drag_float(ctx, "Count", &mut count, 1.0, 1.0, 100.0) {
                                        entry.count = count.max(1.0) as u32;
                                    }
                                }
                            }
                        }
                        if !keep {
                            remove_spawner = true;
                        }
                    }

                    if let Some(blocks) = &mut ent.blocks {
                        separator(ctx);
                        let count = block_editor::runnable(blocks);
                        text_disabled(ctx, &format!("BLOCKS   {count} script(s)"));
                        ctx.begin_disabled(state.is_playing);
                        checkbox(ctx, "Run in Play##blocks", &mut blocks.enabled);
                        ctx.same_line();
                        if small_button(ctx, "Edit blocks") {
                            open_blocks = true;
                        }
                        ctx.end_disabled();
                    }
                    if let Some(volume) = &ent.post_process_volume
                        && let Some(change) = post_volume_panel::inspect(
                            ctx,
                            volume,
                            post_volume_eye,
                            post_volume_center,
                            post_volume_visible,
                            state.is_playing,
                        )
                    {
                        ent.post_process_volume = change;
                    }
                    if !state.is_playing
                        && let Some(leaves) = &ent.falling_leaves
                        && let Some(change) = scene_presets::inspect_leaves(ctx, leaves)
                    {
                        ent.falling_leaves = change;
                    }
                    for (idx, comp_name) in ent.extra_components.iter().enumerate() {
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
                    state.console.push(ConsoleEntry {
                        level: LogLevel::Info,
                        message: "Removed component.".to_string(),
                    });
                }
                if let Some(before) = inspector_before
                    && !state.is_playing
                {
                    inspector_drawn = true;
                    // Current active widget (or its release frame) scopes drag/text history.
                    let active = if ctx.active_id.is_valid()
                        && ctx.active_id_window_idx == ctx.current_window_idx
                    {
                        Some(ctx.active_id.0)
                    } else if !ctx.active_id.is_valid()
                        && ctx.active_id_previous_frame.is_valid()
                        && ctx.active_id_previous_frame_window_idx == ctx.current_window_idx
                        && !ctx.io.mouse_clicked.iter().any(|clicked| *clicked)
                    {
                        Some(ctx.active_id_previous_frame.0)
                    } else {
                        None
                    };
                    if ctx.active_id_is_just_activated && active.is_some() {
                        state.inspector_history.clear();
                    }
                    let edit = state
                        .inspector_history
                        .capture(&state.scene, &before, active);
                    if edit.changed {
                        state.dirty = true;
                    }
                    if let Some(previous) = edit.prior {
                        editor_history::record(
                            &mut state.authoring,
                            &mut state.undo_stack,
                            &mut state.redo_stack,
                            previous,
                            state.prefs_general.undo_history_limit,
                        );
                    }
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
                    if menu_item(
                        ctx,
                        &format!(
                            "Duplicate ({})",
                            state
                                .prefs_input
                                .find_binding("Duplicate")
                                .unwrap_or("unbound")
                        ),
                        false,
                    ) {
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
        } else {
            let before = lookdev::Look::from_scene(&state.scene);
            let mut next = before;
            let mut preset = false;
            let editable = !state.is_playing && state.document.active.is_some();
            cairn_rimgui::identity(
                ctx,
                "Environment",
                "Scene lighting",
                "WORLD",
                cairn_rimgui::ObjectIcon::Light,
            );
            lookdev::compass(ctx, before);
            ctx.begin_disabled(!editable);
            cairn_rimgui::eyebrow(ctx, "LIGHTING PRESETS", "03");
            let aw = ctx.get_content_region_avail().x;
            for (i, name) in ["Noon", "Sunset", "Night"].into_iter().enumerate() {
                if i > 0 {
                    ctx.same_line_ex(0.0, 4.0);
                }
                if rimgui::button_ex(ctx, name, Vec2::new(((aw - 8.0) / 3.0).floor(), 26.0)) {
                    next = lookdev::Look {
                        snow: next.snow,
                        ..lookdev::Look::preset(i)
                    };
                    preset = true;
                }
            }
            ctx.spacing();
            cairn_rimgui::eyebrow(ctx, "DIRECTION", "Degrees");
            let (mut az, mut el) = next.angles();
            let a = slider_float(ctx, "Azimuth", &mut az, 0.0, 360.0);
            let b = slider_float(ctx, "Elevation", &mut el, -90.0, 90.0);
            if a || b {
                next.direct(az, el);
            }
            ctx.spacing();
            cairn_rimgui::eyebrow(ctx, "PALETTE", "Linear RGB");
            color_edit3(ctx, "Sun", &mut next.sun);
            color_edit3(ctx, "Ambient", &mut next.ambient);
            color_edit3(ctx, "Sky / fog", &mut next.sky);
            slider_float(ctx, "Night", &mut next.night, 0., 1.);
            slider_float(ctx, "Clear air", &mut next.clear_air, 0., 1.);
            let mut bounce = next
                .bounce_light
                .unwrap_or(cairn_render::renderer::DEFAULT_BOUNCE_LIGHT);
            if slider_float(ctx, "Bounce light", &mut bounce, 0., 1.) {
                next.bounce_light = Some(bounce);
            }
            ctx.spacing();
            cairn_rimgui::eyebrow(ctx, "SNOW", "Whole scene");
            let mut lies = next.snow.is_some();
            if property_toggle(ctx, "Snow", &mut lies) {
                next.snow = lies.then(Default::default);
                preset = true;
            }
            if let Some(snow) = &mut next.snow {
                slider_float(ctx, "Amount", &mut snow.amount, 0., 1.);
                slider_float(ctx, "Depth (m)", &mut snow.depth, 0., 1.);
                slider_float(ctx, "Wind from", &mut snow.wind, 0., 360.);
                property_toggle(ctx, "Tracks", &mut snow.physical);
                if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
                    rimgui::set_tooltip(ctx, "Objects and the player press into the snow.");
                }
            }
            ctx.spacing();
            cairn_rimgui::eyebrow(ctx, "LOCAL LIGHTS", "Auto");
            text_disabled(
                ctx,
                &format!(
                    "{} GPU slots allocated",
                    state.scene_renderer.dynamic_light_capacity()
                ),
            );
            text_disabled(ctx, "First 4 eligible for shadows");
            ctx.spacing();
            cairn_rimgui::eyebrow(ctx, "POST-PROCESSING", "Whole scene");
            if button(ctx, "Edit look and presets") {
                action_post = true;
            }
            ctx.spacing();
            cairn_rimgui::eyebrow(ctx, "FOREST", "768 m");
            if let Some(mut f) = state.scene.forest {
                text_disabled(ctx, "Preview in Scene view");
                let grove_y = f.ground(-13.5, -13.) + 1.58;
                let mut view = None;
                if small_button(ctx, "Ridge") {
                    view = Some((Vec3::new(8., 23., 9.), Vec3::new(-41., -1., -116.), 43_f32));
                }
                ctx.same_line();
                if small_button(ctx, "Grove") {
                    view = Some((
                        Vec3::new(-13.5, grove_y, -13.),
                        Vec3::new(-4., grove_y - 3.8, -34.),
                        63.,
                    ));
                }
                if f.has_river() {
                    ctx.same_line();
                    if small_button(ctx, "River") {
                        view = Some((Vec3::new(55., -3.2, 67.), Vec3::new(59., -10., 21.), 48.));
                    }
                }
                ctx.same_line();
                if small_button(ctx, "Woodland") {
                    let y = f.ground(-31., -19.) + 1.58;
                    view = Some((
                        Vec3::new(-31., y, -19.),
                        Vec3::new(-10., y - 1.8, -13.),
                        58.,
                    ));
                }
                if small_button(ctx, "Valley") {
                    view = Some((Vec3::new(8., 52., 9.), Vec3::new(-41., 23., -160.), 39.));
                }
                if f.has_river() {
                    ctx.same_line();
                    if small_button(ctx, "Shallows") {
                        let level = cairn_scene::forest::RIVER_LEVEL;
                        let eye_y = f.ground(54., 7.).max(level) + 1.3;
                        view = Some((Vec3::new(54., eye_y, 7.), Vec3::new(53., level, 0.), 55.));
                    }
                    ctx.same_line();
                    if small_button(ctx, "Golden bend") {
                        use cairn_render::forest::sun_shower::{GOLDEN_BEND, river_flight};
                        let (eye, aim, fov) = river_flight(GOLDEN_BEND);
                        view = Some((Vec3::from(eye), Vec3::from(aim), fov));
                    }
                }
                if let Some((eye, aim, fov)) = view {
                    let forward = (aim - eye).normalize();
                    state.center_tab = CenterTab::Scene;
                    state.camera.is_2d = false;
                    state.camera.position = eye;
                    state.camera.yaw = forward.z.atan2(forward.x);
                    state.camera.pitch = forward.y.asin();
                    state.camera.fov_y_radians = fov.to_radians();
                }
                if let Some(s) = state.scene_renderer.forest_stats() {
                    text_disabled(
                        ctx,
                        &format!("{} / {} trees in view", s.visible_trees, s.trees),
                    );
                    if s.outline_trees > 0 {
                        text_disabled(ctx, &format!("{} distant silhouettes", s.outline_trees));
                    }
                    text_disabled(
                        ctx,
                        &format!("{} young shrub clumps in view", s.visible_thickets),
                    );
                    text_disabled(
                        ctx,
                        &format!("{} ferns ({} close)", s.visible_ferns, s.detailed_ferns),
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "{} brambles ({} close)",
                            s.visible_brambles, s.detailed_brambles
                        ),
                    );
                    text_disabled(
                        ctx,
                        &format!(
                            "{} grass patches ({} distant)",
                            s.grass_patches.iter().sum::<u32>(),
                            s.grass_patches[0]
                        ),
                    );
                    text_disabled(
                        ctx,
                        &format!("{} draws, {} triangles", s.draws, s.triangles),
                    );
                }
                text(ctx, &format!("Seed {}", f.seed));
                if small_button(ctx, "New seed") {
                    f.seed = f.seed.wrapping_add(1);
                }
                ctx.same_line();
                if small_button(ctx, "River on/off") {
                    f.river = !f.river;
                }
                for (field, label, max) in [
                    (&mut f.density, "Trees", 1.),
                    (&mut f.understory, "Ground cover", 1.),
                    (&mut f.relief, "Hills", 1.6),
                ] {
                    if small_button(ctx, &format!("-##{label}")) {
                        *field = (*field - 0.1).max(0.);
                    }
                    ctx.same_line();
                    if small_button(ctx, &format!("+##{label}")) {
                        *field = (*field + 0.1).min(max);
                    }
                    ctx.same_line();
                    text(ctx, &format!("{label}  {:.0}%", *field * 100.));
                }
                scene_presets::forest_controls(ctx, &mut f);
                slider_float(ctx, "Wind", &mut f.wind, 0., 1.5);
                slider_float(ctx, "Rain", &mut f.rain, 0., 1.);
                slider_float(ctx, "Canopy mist", &mut f.mist, 0., 2.);
                if let Some(cover) = &mut f.cloud_cover {
                    slider_float(ctx, "Cloud cover", cover, 0., 1.);
                    if small_button(ctx, "Follow CloudLayer marker") {
                        f.cloud_cover = None;
                    }
                } else if small_button(ctx, "Set cloud cover") {
                    f.cloud_cover = Some(f.rain_cloud_cover());
                }
                let range_label = if f.horizon {
                    "Detail distance"
                } else {
                    "Distance"
                };
                slider_float(ctx, range_label, &mut f.view_distance, 48., 500.);
                let hills_label = if f.horizon {
                    "Hide distant hills"
                } else {
                    "Show distant hills"
                };
                if small_button(ctx, hills_label) {
                    f.horizon = !f.horizon;
                }
                if small_button(ctx, "Apply sun shower") {
                    use cairn_render::forest::sun_shower;
                    next.direction = sun_shower::direction();
                    next.sun = sun_shower::SUN;
                    next.ambient = sun_shower::AMBIENT;
                    next.sky = sun_shower::SKY;
                    sun_shower::weather(&mut f);
                    preset = true;
                }
                if Some(f) != state.scene.forest {
                    forest_change = Some(Some(f));
                }
                if button(ctx, "Remove forest") {
                    forest_change = Some(None);
                }
            } else if button(ctx, "Create forest landscape") {
                forest_change = Some(Some(cairn_scene::ForestSettings {
                    horizon: true,
                    cloud_cover: Some(cairn_scene::ForestSettings::default().rain_cloud_cover()),
                    ..Default::default()
                }));
            }
            ctx.end_disabled();
            if !editable {
                text_disabled(ctx, "Lighting is read-only in this view.");
            }
            if editable && before != next {
                scene_look = Some((next, preset));
            }
        }
    }
    ctx.end();

    // Top-level Unity-style Add Component floating popup (all 94 components, 8 tabs!)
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
                                ("Falling Leaves", "Falling Leaves"),
                                ("Wet Surface", "Wet Surface"),
                                ("Contrast Sharpen", "Contrast Sharpen"),
                                ("Fast Approximate AA", "Fast Approximate AA"),
                                ("Sun Contact Shadows", "Sun Contact Shadows"),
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
                                ("Falling Leaves", "Falling Leaves"),
                                ("Wet Surface", "Wet Surface"),
                                ("Contrast Sharpen", "Contrast Sharpen"),
                                ("Fast Approximate AA", "Fast Approximate AA"),
                                ("Sun Contact Shadows", "Sun Contact Shadows"),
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
    if ctx.begin_ex("Project", None, panel_flags) {
        const TABS: [&str; 5] = ["Project", "Console", "Timeline", "Profiler", "MCP"];
        if state.initial_workspace.as_deref() == Some("timeline") {
            state.bottom_tab = 2;
        }
        if reveal_asset {
            state.bottom_tab = 0;
        }
        if let Some(i) = cairn_rimgui::tabs(ctx, "bottom", &TABS, state.bottom_tab) {
            state.bottom_tab = i;
        }
        let bottom = TABS[state.bottom_tab.min(TABS.len() - 1)];
        if bottom == "Project" {
            let has_project = state.project.is_some();
            let available = ctx.get_content_region_avail().x;
            let single_row = available >= 360.0;
            ctx.set_next_item_width(if single_row && has_project {
                (available - 225.0).clamp(128.0, 320.0)
            } else {
                available.max(1.0)
            });
            input_text_hint(
                ctx,
                "##afilter",
                "Search  name, type:model, #tag, in:project",
                &mut state.asset_filter,
                192,
            );
            if has_project {
                if single_row {
                    ctx.same_line_ex(0.0, 8.0);
                }
                ctx.begin_disabled(state.selected_model_asset.is_none());
                if button(ctx, "Add to scene") {
                    action_add_model = state.selected_model_asset.clone();
                }
                ctx.end_disabled();
                ctx.same_line_ex(0.0, 6.0);
                if button(ctx, "Refresh library") {
                    action_reload_models = true;
                }
            }
            separator(ctx);
            state.pipeline.show(ctx);
            let show_folders = has_project && available >= 400.0;
            let body_height =
                (ctx.get_content_region_avail().y - ctx.style.item_spacing.y - 2.0).max(1.0);
            let mut next_folder = None;
            if show_folders {
                let folder_width = (available * 0.19).clamp(128.0, 192.0);
                if ctx.begin_child("##project_folders", Vec2::new(folder_width, body_height)) {
                    cairn_rimgui::eyebrow(ctx, "LOCATIONS", "");
                    if selectable(ctx, "Project root", state.asset_folder.is_empty()) {
                        next_folder = Some(String::new());
                    }
                    if let Some(proj) = &state.project {
                        for (_, folder) in list_asset_entries(&proj.root_dir, "")
                            .into_iter()
                            .take_while(|(kind, _)| *kind == 0)
                        {
                            let name = folder.trim_end_matches('/');
                            let active = state.asset_folder == name
                                || state
                                    .asset_folder
                                    .strip_prefix(name)
                                    .is_some_and(|tail| tail.starts_with('/'));
                            if selectable(ctx, &format!("    {name}"), active) {
                                next_folder = Some(name.to_owned());
                            }
                        }
                    }
                }
                ctx.end_child();
                ctx.same_line_ex(0.0, 8.0);
            }
            if ctx.begin_child("##project_files", Vec2::new(0.0, body_height)) {
                if !state.asset_folder.is_empty() {
                    if small_button(ctx, "Up") {
                        next_folder = Some(
                            state
                                .asset_folder
                                .rsplit_once('/')
                                .map_or("", |(parent, _)| parent)
                                .to_owned(),
                        );
                    }
                    ctx.same_line();
                }
                text_disabled(
                    ctx,
                    if state.asset_folder.is_empty() {
                        "Project"
                    } else {
                        &state.asset_folder
                    },
                );
                separator(ctx);
                let (entries, scan_error) = if let Some(b) = state.browser.as_mut() {
                    match b.entries(&state.asset_folder, &state.asset_filter) {
                        Ok(entries) => (entries, None),
                        Err(e) => (Arc::from([]), Some(format!("{e:#}"))),
                    }
                } else {
                    (Arc::from([]), None)
                };
                if let Some(e) = scan_error.as_ref() {
                    text_colored(ctx, C_WARN, &format!("Cannot read folder: {e}"));
                }
                if let Some(e) = state.browser.as_ref().and_then(|b| b.tag_error()) {
                    text_colored(ctx, C_WARN, &format!("Tags unavailable: {e}"));
                }
                let scanning = state.browser.as_ref().is_some_and(|b| b.loading());
                if !scanning && scan_error.is_none() && !entries.is_empty() {
                    let count = format!(
                        "{} {}",
                        entries.len(),
                        if entries.len() == 1 {
                            "asset"
                        } else {
                            "assets"
                        }
                    );
                    let at = ctx.get_cursor_pos();
                    let width = ctx.get_content_region_avail().x;
                    if width > 260.0 {
                        let top = Vec2::new(
                            at.x + (width - ctx.calc_text_size(&count, false).x - 8.0).max(0.0),
                            at.y - 27.0,
                        );
                        ctx.set_cursor_pos(top);
                        text_disabled(ctx, &count);
                        ctx.set_cursor_pos(at);
                    }
                }
                // Fixed grid origins keep every column aligned even after a popup or wrapped label.
                let origin = ctx.get_cursor_pos();
                let row_width = ctx.get_content_region_avail().x.max(1.0);
                let spacing = 8.0;
                let cols = ((row_width + spacing) / 134.0).floor().max(1.0) as usize;
                let card_width = ((row_width - spacing * (cols - 1) as f32) / cols as f32)
                    .floor()
                    .clamp(1.0, 170.0);
                let card_height = (ctx.get_content_region_avail().y - 3.0).clamp(69.0, 107.0);
                let mut drawn = 0usize;
                for asset in entries.iter() {
                    let kind = asset.kind;
                    let name = asset.path.clone();
                    let col = drawn % cols;
                    let row = drawn / cols;
                    ctx.set_cursor_pos(Vec2::new(
                        origin.x + col as f32 * (card_width + spacing),
                        origin.y + row as f32 * (card_height + spacing),
                    ));
                    let selected = state.selected_model_asset.as_deref() == Some(&name);
                    let dragging = state
                        .dragging_asset
                        .as_ref()
                        .is_some_and(|(_, path)| path == &name);
                    let pos = ctx.get_cursor_screen_pos();
                    let size = Vec2::new(card_width, card_height);
                    let preview = if kind == 5
                        && has_project
                        && ctx.is_rect_visible(size)
                        && name.to_ascii_lowercase().ends_with(".glb")
                    {
                        state.model_previews.request(&name)
                    } else if ctx.is_rect_visible(size) {
                        state.browser.as_mut().and_then(|b| b.thumbnail(asset))
                    } else {
                        None
                    };
                    let clicked = rimgui::invisible_button(
                        ctx,
                        &format!("##asset_{kind}_{name}"),
                        size,
                        rimgui::ButtonFlags::NONE,
                    );
                    let hovered = ctx.is_item_hovered(rimgui::HoveredFlags::NONE);
                    if hovered && ctx.io.mouse_clicked[ImMouseButton::Left as usize] {
                        if kind == 0 && has_project {
                            if ctx.io.mouse_double_clicked[ImMouseButton::Left as usize] {
                                next_folder = Some(name.trim_end_matches('/').to_owned());
                            }
                        } else if has_project && documents::scene_asset(&name) {
                            if ctx.io.mouse_double_clicked[ImMouseButton::Left as usize] {
                                open_scene = Some((name.clone(), false));
                            }
                        } else {
                            state.dragging_asset = Some((kind, name.clone()));
                        }
                        state.selected_model_asset = (kind == 5).then(|| name.clone());
                    }
                    if let Some(b) = state.browser.as_mut() {
                        b.tag_popup(ctx, asset);
                    }
                    draw_asset_card(
                        ctx,
                        pos,
                        size,
                        kind,
                        &name,
                        preview,
                        selected || dragging,
                        hovered,
                    );
                    if hovered
                        && !ctx.io.mouse_down[ImMouseButton::Left as usize]
                        && state.prefs_general.show_tooltips
                    {
                        if kind == 5 {
                            rimgui::set_tooltip(
                                ctx,
                                &format!("{name}\nDrag into the viewport or select Add to scene."),
                            );
                        } else if has_project && documents::scene_asset(&name) {
                            rimgui::set_tooltip(
                                ctx,
                                &format!("{name}\nDouble-click to open this scene."),
                            );
                        } else {
                            rimgui::set_tooltip(ctx, &name);
                        }
                    }
                    if clicked && kind == 4 {
                        action_load_script = Some(name);
                    }
                    drawn += 1;
                }
                if drawn > 0 {
                    let rows = drawn.div_ceil(cols);
                    ctx.set_cursor_pos(Vec2::new(
                        origin.x,
                        origin.y + (rows as f32) * (card_height + spacing) - spacing,
                    ));
                    ctx.dummy(Vec2::new(1.0, 1.0));
                }
                if drawn == 0 {
                    text_disabled(
                        ctx,
                        if !has_project {
                            "Open a project to browse its files."
                        } else if scanning {
                            "Reading asset library..."
                        } else if scan_error.is_some() {
                            "Folder unavailable."
                        } else if state.asset_filter.trim().is_empty() {
                            "Empty folder. Drop a GLB or glTF model to import."
                        } else {
                            "No files match your search."
                        },
                    );
                }
            }
            ctx.end_child();
            if let Some(folder) = next_folder {
                state.asset_folder = folder;
                state.asset_filter.clear();
                state.selected_model_asset = None;
            }
        }
        if bottom == "Profiler" {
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
        }
        if bottom == "Timeline" {
            if state.is_playing {
                text_disabled(ctx, "Stop Play to edit animation.");
            } else {
                timeline_open = true;
                anim_action =
                    state
                        .animation
                        .show(ctx, &state.scene, state.selected_entity_id, None);
            }
        }
        if bottom == "MCP" {
            text(ctx, "Headless MCP Server (cairn-mcp)");
            text_disabled(ctx, "Transport: stdio / JSON-RPC 2.0");
            text_colored(ctx, C_GREEN_OK, "● MCP: Ready");
        }
        if bottom == "Console" {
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
        }
    }
    ctx.end();

    state
        .render_debugger
        .show(ctx, &mut state.shading_mode, &mut state.scene_renderer);

    ctx.set_next_window_pos(Vec2::new(0.0, bar_h + content_h), Cond::ALWAYS);
    ctx.set_next_window_size(Vec2::new(display.x, footer_h), Cond::ALWAYS);
    ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(12.0, 3.0));
    if ctx.begin_ex(
        "##document_status",
        None,
        WindowFlags::NO_TITLE_BAR
            | WindowFlags::NO_RESIZE
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_SCROLLBAR
            | WindowFlags::NO_INPUTS,
    ) {
        let filename = state
            .document
            .active
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Protected recovery");
        cairn_rimgui::status(
            ctx,
            display.x,
            filename,
            state.scene.entities.len(),
            if state.camera.is_2d {
                "Ortho"
            } else {
                "Perspective"
            },
            state.time.fps(),
        );
    }
    ctx.end();
    ctx.pop_style_var(1);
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
            let before_drop = state.scene.clone();
            state.dragging_asset = None;
            if let Some(vp) = vp_screen_rect
                && vp.contains(mouse)
            {
                let vw = (vp.max.x - vp.min.x).max(1.0);
                let vh = (vp.max.y - vp.min.y).max(1.0);
                let uv = GVec2::new((mouse.x - vp.min.x) / vw, (mouse.y - vp.min.y) / vh);
                let (origin, dir) = state.camera.screen_ray(uv, vw / vh);
                let hit_ent = state.scene.pick_entity_with_bounds(origin, dir, |entity| {
                    entity
                        .mesh_path
                        .as_deref()
                        .and_then(|path| state.scene_renderer.model_bounds(path))
                });
                let ground_pos = if dir.y < -0.001 {
                    let t = (-origin.y / dir.y).clamp(1.0, 40.0);
                    let p = origin + dir * t;
                    Vec3::new(p.x, 0.5, p.z)
                } else {
                    origin + dir * 6.0
                };
                match dkind {
                    5 => {
                        state.add_project_model(&dname, ground_pos, dir.y < -0.001);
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
                            asset_drop_before = Some(before_drop);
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
                            let stem = script_binding_name(&dname);
                            let ename = ent.name.clone();
                            ent.script = Some(ScriptComponent {
                                name: stem.clone(),
                                enabled: true,
                            });
                            state.selected_entity_id = Some(tid);
                            asset_drop_before = Some(before_drop);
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
                            asset_drop_before = Some(before_drop);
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
                        asset_drop_before = Some(before_drop);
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
                        asset_drop_before = Some(before_drop);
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
                        let stem = script_binding_name(&dname);
                        ent.script = Some(ScriptComponent {
                            name: stem.clone(),
                            enabled: true,
                        });
                        asset_drop_before = Some(before_drop);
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
                        asset_drop_before = Some(before_drop);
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

    if !inspector_drawn {
        state.inspector_history.clear();
    }
    if let Some(previous) = asset_drop_before {
        state.record_scene_undo(previous);
    }
    personal_preferences::window(state, display);

    project_settings_panel::show(state);
    agent_presence::show(state);

    // Apply deferred actions
    precision_view::commit_pending(state);
    if state.screenshot_path.is_none() || state.screenshot_frames > 3 {
        state.initial_workspace = None;
    }
    if !timeline_open && state.timeline_open {
        state.animation.close();
    }
    state.timeline_open = timeline_open;
    author_action.apply(state);
    anim_action.apply(state);
    if build_desktop {
        desktop_build::run(state);
    }
    if export_pak {
        pipeline::export_saved(state);
    }

    if let Some((child, parent)) = action_reparent {
        let mut updated = state.scene.clone();
        if updated.reparent_keep_world(child, parent) {
            state.push_undo();
            state.scene = updated;
            state.selected_entity_id = Some(child);
            if let Some(parent) = parent {
                state.collapsed_entities.remove(&parent);
            }
        }
    }
    if let Some(path) = action_add_model {
        state.add_project_model(&path, Vec3::ZERO, true);
    }
    if action_reload_models {
        if let Some(b) = state.browser.as_mut() {
            b.reload();
        }
        state.scene_renderer.reload_project_models();
        state.model_previews.clear();
        state.log(
            LogLevel::Info,
            "Model assets scheduled to reload from disk.",
        );
    }
    if let Some(forest) = forest_change
        && !state.is_playing
        && state.document.active.is_some()
    {
        if !state.lighting_drag {
            state.push_undo();
        }
        state.lighting_drag = state.im_ctx.io.mouse_down[ImMouseButton::Left as usize];
        state.scene.forest = forest;
        // A weather preset changes the sun and precipitation as one edit.
        if let Some((look, _)) = scene_look.take() {
            look.write(&mut state.scene);
        }
    }
    if let Some((look, preset)) = scene_look {
        if !state.lighting_drag || preset {
            state.push_undo();
        }
        state.lighting_drag = state.im_ctx.io.mouse_down[ImMouseButton::Left as usize] && !preset;
        look.write(&mut state.scene);
    }
    if save_then_close {
        if state.save_scene() {
            state.exit_confirmed = true
        } else {
            state.close_requested = false;
        }
    }
    if let Some(path) = save_then_open
        && state.save_scene()
    {
        open_scene = Some((path, true))
    }
    if let Some((path, discard)) = open_scene {
        state.open_project_scene(path, discard);
    }
    if action_save {
        state.save_scene();
    }
    if action_export_game {
        state.export_game_bundle();
    }
    if let Some(language) = action_script_language {
        state.set_script_language(language);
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
        && !state.is_playing
        && let Some(sel_id) = state.selected_entity_id
        && state.scene.entities.iter().any(|e| {
            e.id == sel_id
                && (e.position != Vec3::ZERO
                    || e.rotation_deg != Vec3::ZERO
                    || e.scale != Vec3::ONE)
        })
    {
        state.push_undo();
        if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id) {
            ent.position = Vec3::ZERO;
            ent.rotation_deg = Vec3::ZERO;
            ent.scale = Vec3::ONE;
        }
    }
    if action_snap_ground
        && !state.is_playing
        && let Some(sel_id) = state.selected_entity_id
        && state
            .scene
            .entities
            .iter()
            .any(|e| e.id == sel_id && e.position.y != e.scale.y * 0.5)
    {
        state.push_undo();
        if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == sel_id) {
            ent.position.y = ent.scale.y * 0.5;
        }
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
    if open_blocks {
        state.select_tab = Some(CenterTab::VisualScript);
    }
    if action_toggle_pause {
        play_lifecycle::set_paused(state, !state.is_paused);
    }
    if action_step {
        play_lifecycle::step_paused(state);
    }
    if action_reset_scene && state.is_playing {
        state.log(LogLevel::Warn, "Stop Play before replacing the scene.");
    }
    if action_reset_scene && !state.is_playing {
        assistant::leave_scene(state);
        state.push_undo();
        state.authoring.on_scene_changed();
        state.animation = Default::default();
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
    if action_post && !state.is_playing {
        // Jump to the scene's global volume, or add the first one.
        let global = state.scene.entities.iter().find(|e| {
            e.post_process_volume
                .as_ref()
                .is_some_and(|v| v.is_global())
        });
        let id = global.map(|e| e.id).unwrap_or_else(|| {
            state.push_undo();
            let id = state.scene.add_empty("Post-processing", None);
            if let Some(ent) = state.scene.entities.iter_mut().find(|e| e.id == id) {
                ent.post_process_volume = Some(Default::default());
            }
            id
        });
        state.selected_entity_id = Some(id);
        state.side = SideTab::Object;
    }
    if let Some(preset) = action_preset {
        let root = state.project_root();
        // Single effects land a few steps in front of the editor camera.
        let focus = state.camera.position + state.camera.forward() * 8.0;
        state.push_undo();
        match scene_presets::add(&mut state.scene, preset, &root, focus) {
            Ok(id) => {
                state.selected_entity_id = id;
                let view = id.and_then(|id| state.scene.entities.iter().find(|e| e.id == id));
                if let Some((e, lens)) = view.and_then(|e| Some((e, e.camera_component.as_ref()?)))
                {
                    // Show a new landscape from its own viewpoint.
                    state.camera.is_2d = false;
                    state.camera.position = e.position;
                    state.camera.pitch = e.rotation_deg.x.to_radians();
                    state.camera.yaw = e.rotation_deg.y.to_radians();
                    state.camera.fov_y_radians = lens.fov_deg.to_radians();
                    state.center_tab = CenterTab::Scene;
                }
                state.log(LogLevel::Ok, "Added the preset. Undo removes it.");
            }
            Err(e) => state.log(LogLevel::Warn, format!("Could not add the preset: {e:#}")),
        }
    }
    if play_here {
        state.play_from_view();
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
                    "Post Process Volume" => {
                        ent.post_process_volume.get_or_insert_with(Default::default);
                        ent.extra_components
                            .retain(|name| name != "Post Process Volume");
                    }
                    "Falling Leaves" => {
                        ent.falling_leaves.get_or_insert_with(Default::default);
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
        lighting: cli.lighting,
        ask: cli.ask,
        ask_with: cli.ask_with,
        workspace: cli.workspace,
        project_arg: cli.project,
        screenshot_arg: cli.screenshot,
        scene_arg: cli.scene,
        collab_addr: cli.collab_addr,
        collab_room: cli.collab_room,
        collab_name: cli.collab_name,
        opening: None,
        state: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{asset_stem_name, build_hierarchy_rows, classify_asset_kind, script_binding_name};
    use cairn_scene::{Scene, resolve_player_collision};

    use std::collections::HashSet;

    #[test]
    fn inserted_animated_asset_retains_existing_tag_across_scene_serde() {
        let mut scene = Scene::default_demo();
        let path = "assets/neutral-character.glb";
        let id = super::insert_model(&mut scene, path, glam::Vec3::X, true);
        let static_id = super::insert_model(
            &mut scene,
            "assets/neutral-statue.glb",
            glam::Vec3::ZERO,
            false,
        );
        let reopened: Scene =
            serde_json::from_str(&serde_json::to_string(&scene).unwrap()).unwrap();
        let entity = reopened.entities.iter().find(|e| e.id == id).unwrap();
        assert_eq!(entity.mesh_path.as_deref(), Some(path));
        assert_eq!(entity.tag, "Skinned");
        assert_ne!(
            reopened
                .entities
                .iter()
                .find(|e| e.id == static_id)
                .unwrap()
                .tag,
            "Skinned"
        );
    }

    #[test]
    fn browser_import_insert_save_reopen() {
        let root = std::env::temp_dir().join(format!(
            "cairn-browser-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/stone-arch/assets/arch.glb");
        assert!(super::import_glb_asset(&root, &source).unwrap().is_empty());
        assert!(super::import_glb_asset(&root, &source).is_err());
        let (_, relative) = super::list_asset_entries(&root, "assets")
            .into_iter()
            .find(|(kind, _)| *kind == 5)
            .unwrap();
        assert_eq!(relative, "assets/arch.glb");
        let mut scene = Scene::default_demo();
        let id = super::insert_model(&mut scene, &relative, glam::Vec3::X, false);
        let path = root.join("saved.cairn");
        scene.save(&path).unwrap();
        let loaded = Scene::load(&path).unwrap();
        let entity = loaded.entities.iter().find(|e| e.id == id).unwrap();
        assert_eq!(entity.position, glam::Vec3::X);
        assert_eq!(entity.mesh_path.as_deref(), Some("assets/arch.glb"));
        let model = cairn_render::gltf_import::import_gltf_file(
            &root.join(entity.mesh_path.as_ref().unwrap()),
        )
        .unwrap();
        assert_eq!(model.parts.len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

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
        assert_eq!(classify_asset_kind("PlayerController.cs", false), 4);
        assert_eq!(
            script_binding_name("scripts/PlayerController.cs"),
            "cs:PlayerController"
        );
        assert_eq!(
            script_binding_name("scripts/out/PlayerController.cs.dll"),
            "cs:PlayerController"
        );
        assert_eq!(
            script_binding_name("scripts/PlayerController.rs"),
            "PlayerController"
        );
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
