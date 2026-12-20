#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[allow(dead_code)]
mod asset_store_index;
#[allow(dead_code)]
mod changelog_parser;
#[allow(dead_code)]
mod crash_report;
#[allow(dead_code)]
mod discord_presence;
#[allow(dead_code)]
mod doctor;
#[allow(dead_code)]
mod download_queue;
#[allow(dead_code)]
mod editor_installer;
#[allow(dead_code)]
mod game_exporter;
#[allow(dead_code)]
mod hub_archive_inspector;
#[allow(dead_code)]
mod hub_collab;
#[allow(dead_code)]
mod hub_dialogs;
#[allow(dead_code)]
mod hub_dll_doctor;
#[allow(dead_code)]
mod hub_git;
#[allow(dead_code)]
mod hub_icons;
#[allow(dead_code)]
mod hub_layout;
#[allow(dead_code)]
mod hub_notifications;
#[allow(dead_code)]
mod hub_projects_meta;
#[allow(dead_code)]
mod hub_search;
#[allow(dead_code)]
mod hub_settings;
#[allow(dead_code)]
mod hub_templates;
#[allow(dead_code)]
mod hub_theme;
#[allow(dead_code)]
mod hub_update;
#[allow(dead_code)]
mod hub_updates_model;
#[allow(dead_code)]
mod hub_versions;
#[allow(dead_code)]
mod plugin_manifest;
#[allow(dead_code)]
mod project_tags;
#[allow(dead_code)]
mod registry;
#[allow(dead_code)]
mod shortcut_registry;
#[allow(dead_code)]
mod signature;
#[allow(dead_code)]
mod telemetry;
#[allow(dead_code)]
mod template_gallery;
#[allow(dead_code)]
mod workspace_launcher;
#[allow(dead_code)]
mod zip_extractor;

use anyhow::Result;
use cairn_tools::{
    DEFAULT_UPDATE_MANIFEST_URL, ProjectManifest, ProjectTemplate, UpdateStatus, check_for_updates,
};

use cairn_render::{GpuContext, readback_texture_rgba};
use hub_collab::{
    CollabBookmark, CollabSessionStore, build_editor_collab_args, validate_server_addr,
};
use hub_dialogs::{default_user_projects_dir, pick_folder};
use hub_dll_doctor::{DllHealthReport, scan_dlls};
use hub_git::inspect_repo;
use hub_icons::{
    draw_cairn_logo, draw_collab_icon, draw_folder_icon, draw_status_dot, draw_update_icon,
    draw_versions_icon,
};
use hub_layout::{compute_hub_layout, truncate_middle};
use hub_notifications::{ToastLevel, ToastQueue};
use hub_projects_meta::{ProjectMeta, ProjectMetaStore};
use hub_search::fuzzy_score;
use hub_settings::HubSettings;
use hub_templates::all_templates;
use hub_theme::{HubThemePreset, apply_hub_theme, palette};
use hub_updates_model::{HubUpdatesModel, format_changelog_lines};
use hub_versions::{InstallsCatalog, ReleaseChannel};
use rimgui::{
    Col, Cond, Context, DrawFlags, Rect, StyleVar, Vec2, WindowFlags, button, checkbox, im_col32,
    input_text_hint, separator, small_button, text, text_colored, text_disabled,
};
use rimgui_ttf::{FontRequest, POLISH_CHARS, build_multi_font_atlas};
use rimgui_wgpu::Renderer as ImRenderer;
use rimgui_winit::WinitPlatform;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

const TEX_ID_FONTS: u64 = 1;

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
    Installs,
    Collab,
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
    #[cfg(windows)]
    if let Ok(appdata) = std::env::var("APPDATA")
        && !appdata.is_empty()
    {
        return PathBuf::from(appdata)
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
    default_user_projects_dir()
}

fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn project_meta_path() -> PathBuf {
    catalog_file_path().with_file_name("hub_projects_meta.json")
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
        cairn_base::atomic_write(&path, json.as_bytes())
    }

    fn add_or_update(&mut self, entry: RecentProject) {
        self.projects.retain(|p| p.path != entry.path);
        self.projects.insert(0, entry);
    }
}

fn spawn_binary_with_args(bin_name: &str, extra_args: &[String]) -> Result<()> {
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

    cmd.args(extra_args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.spawn()?;
    Ok(())
}

fn spawn_binary(bin_name: &str, project_dir: Option<&Path>) -> Result<()> {
    let mut args = Vec::new();
    if let Some(dir) = project_dir {
        args.push("--project".to_string());
        args.push(dir.display().to_string());
    }
    spawn_binary_with_args(bin_name, &args)
}

fn open_folder_in_explorer(dir: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .arg(dir)
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(dir).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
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
        "playground" | "play" => ProjectTemplate::Playground,
        _ => ProjectTemplate::Cairn3DDemo,
    }
}

fn template_from_hub(tpl: &hub_templates::HubTemplateInfo) -> ProjectTemplate {
    match tpl.id {
        "empty-3d-world" => ProjectTemplate::Empty3DWorld,
        "playground" => ProjectTemplate::Playground,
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

fn load_hub_font(ctx: &mut Context, renderer: &mut ImRenderer, gpu: &GpuContext) {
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

struct HubState {
    gpu: GpuContext,
    window: Arc<Window>,
    im_renderer: ImRenderer,
    im_platform: WinitPlatform,
    im_ctx: Context,
    theme: HubThemePreset,
    settings: HubSettings,
    catalog: HubCatalog,
    meta: ProjectMetaStore,
    installs: InstallsCatalog,
    install_channel_filter: Option<ReleaseChannel>,
    dll_report: DllHealthReport,
    collab_store: CollabSessionStore,
    collab_addr: String,
    collab_room: String,
    collab_name: String,
    collab_label: String,
    nav: HubNav,
    search_query: String,
    new_project_name: String,
    new_project_parent: String,
    new_project_git_remote: String,
    new_project_auto_git: bool,
    new_project_template: ProjectTemplate,
    existing_project_path: String,
    update_state: UpdateCheckUiState,
    update_rx: Option<mpsc::Receiver<Result<UpdateStatus, String>>>,
    folder_pick_rx: Option<mpsc::Receiver<(bool, Option<PathBuf>)>>,
    updates_model: HubUpdatesModel,
    status_message: String,
    toasts: ToastQueue,
    last_frame: Instant,
    screenshot_path: Option<PathBuf>,
    screenshot_frames: u32,
}

impl HubState {
    fn notify(&mut self, level: ToastLevel, msg: impl Into<String>) {
        let s = msg.into();
        self.status_message = s.clone();
        self.toasts.push(level, s, 4.0);
    }

    fn trigger_update_check(&mut self) {
        let url = DEFAULT_UPDATE_MANIFEST_URL.to_string();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let (tx, rx) = mpsc::channel();
        self.update_state = UpdateCheckUiState::Checking;
        self.update_rx = Some(rx);
        self.notify(ToastLevel::Info, "Checking for updates...");

        std::thread::spawn(move || {
            let res = check_for_updates(&current, &url).map_err(|e| format!("{e:#}"));
            let _ = tx.send(res);
        });
    }

    fn create_and_register_project(
        &mut self,
        dir: &Path,
        name: &str,
        template: ProjectTemplate,
        auto_git: bool,
        remote_url: Option<&str>,
    ) -> Result<()> {
        if auto_git {
            ProjectManifest::create_project_dir_with_git(dir, name, template, remote_url)?;
        } else {
            ProjectManifest::create_project_dir_with_template(dir, name, template)?;
        }
        self.catalog.add_or_update(RecentProject {
            name: name.to_string(),
            path: dir.to_path_buf(),
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
        });
        let _ = self.catalog.save();
        let info = inspect_repo(dir);
        let mut entry = ProjectMeta::new(dir.to_path_buf());
        entry.last_opened_epoch = current_epoch_secs();
        entry.git_branch = if info.initialized {
            Some(info.branch)
        } else {
            None
        };
        self.meta.upsert(entry);
        let _ = self.meta.save(project_meta_path());
        Ok(())
    }

    fn render_ui(&mut self) {
        let display = self.im_ctx.io.display_size;
        let layout = compute_hub_layout(display.x, display.y);
        let pal = palette(self.theme);
        let ctx = &mut self.im_ctx;

        let mut action_open_editor: Option<PathBuf> = None;
        let mut action_open_sandbox = false;
        let mut action_run_app: Option<PathBuf> = None;
        let mut action_remove_idx: Option<usize> = None;
        let mut action_toggle_pin: Option<PathBuf> = None;
        let mut action_quick_create: Option<(&'static str, ProjectTemplate)> = None;
        let mut action_create_project = false;
        let mut action_add_existing = false;
        let mut action_browse_parent = false;
        let mut action_browse_existing = false;
        let mut action_check_updates = false;
        let mut action_cycle_theme = false;
        let mut action_join_collab = false;
        let mut action_join_bookmark: Option<CollabBookmark> = None;
        let mut action_remove_bookmark: Option<String> = None;
        let mut action_open_folder: Option<PathBuf> = None;
        let mut action_set_default_install: Option<String> = None;
        let mut action_rescan_dlls = false;

        let panel_flags = WindowFlags::NO_TITLE_BAR
            | WindowFlags::NO_RESIZE
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_COLLAPSE
            | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS;

        // 1. Left Navigation Sidebar
        ctx.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::ALWAYS);
        ctx.set_next_window_size(
            Vec2::new(layout.sidebar_w, display.y - layout.status_h),
            Cond::ALWAYS,
        );
        ctx.push_style_color(Col::WindowBg, pal.bg_sidebar);
        ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(14.0, 16.0));
        if ctx.begin_ex(
            "##hub_sidebar",
            None,
            panel_flags | WindowFlags::NO_SCROLLBAR,
        ) {
            let cur = ctx.get_cursor_screen_pos();
            draw_cairn_logo(
                ctx.current_draw_list_mut(),
                Vec2::new(cur.x + 14.0, cur.y + 13.0),
                13.0,
                pal.col32_accent,
            );
            ctx.set_cursor_screen_pos(Vec2::new(cur.x + 34.0, cur.y + 4.0));
            text_colored(ctx, pal.col32_text, "CAIRN HUB");
            ctx.dummy(Vec2::new(0.0, 16.0));

            let nav_items: [(HubNav, &str, u8); 5] = [
                (HubNav::Projects, "Projects", 0),
                (HubNav::Create, "New Project", 1),
                (HubNav::Installs, "Installs", 2),
                (HubNav::Collab, "Join Collab", 3),
                (HubNav::Updates, "Updates", 4),
            ];
            let btn_w = (layout.sidebar_w - 28.0).max(100.0);
            for (item, label, icon_id) in nav_items {
                let active = self.nav == item;
                let p = ctx.get_cursor_screen_pos();
                let clicked = rimgui::invisible_button(
                    ctx,
                    &format!("##nav_{label}"),
                    Vec2::new(btn_w, 36.0),
                    rimgui::ButtonFlags::NONE,
                );
                let hovered =
                    Rect::from_coords(p.x, p.y, p.x + btn_w, p.y + 36.0).contains(ctx.io.mouse_pos);
                let dl = ctx.current_draw_list_mut();
                if active {
                    dl.add_rect_filled_ex(
                        p,
                        Vec2::new(p.x + btn_w, p.y + 36.0),
                        pal.col32_accent_glow,
                        6.0,
                        DrawFlags::NONE,
                    );
                    dl.add_rect_filled_ex(
                        Vec2::new(p.x, p.y + 7.0),
                        Vec2::new(p.x + 3.0, p.y + 29.0),
                        pal.col32_accent,
                        2.0,
                        DrawFlags::NONE,
                    );
                } else if hovered {
                    dl.add_rect_filled_ex(
                        p,
                        Vec2::new(p.x + btn_w, p.y + 36.0),
                        pal.col32_bg_card,
                        6.0,
                        DrawFlags::NONE,
                    );
                }
                let ic = if active {
                    pal.col32_accent
                } else {
                    pal.col32_text_muted
                };
                let ic_pos = Vec2::new(p.x + 20.0, p.y + 18.0);
                match icon_id {
                    0 => draw_folder_icon(dl, ic_pos, 15.0, ic),
                    1 => draw_cairn_logo(dl, ic_pos, 8.0, ic),
                    2 => draw_versions_icon(dl, ic_pos, 15.0, ic),
                    3 => draw_collab_icon(dl, ic_pos, 15.0, ic),
                    _ => draw_update_icon(dl, ic_pos, 15.0, ic),
                }
                let atlas = ctx.fonts.clone();
                let tc = if active {
                    pal.col32_text
                } else {
                    pal.col32_text_muted
                };
                ctx.current_draw_list_mut().add_text_with_atlas(
                    &atlas,
                    Vec2::new(p.x + 38.0, p.y + 10.0),
                    tc,
                    label,
                );
                if clicked {
                    self.nav = item;
                }
                ctx.dummy(Vec2::new(0.0, 2.0));
            }

            // Bottom pinned theme & version info
            let bottom_y = (display.y - layout.status_h - 86.0).max(260.0);
            ctx.set_cursor_screen_pos(Vec2::new(14.0, bottom_y));
            if button(ctx, &format!("Theme: {}", self.theme.label())) {
                action_cycle_theme = true;
            }
            ctx.set_cursor_screen_pos(Vec2::new(14.0, bottom_y + 34.0));
            text_disabled(
                ctx,
                &format!("Engine v{}  •  rimgui 0.2", env!("CARGO_PKG_VERSION")),
            );
            ctx.set_cursor_screen_pos(Vec2::new(14.0, bottom_y + 54.0));
            text_disabled(
                ctx,
                &format!(
                    "{} DLLs • {}",
                    self.dll_report.items.len(),
                    if self.dll_report.missing_count() == 0 {
                        "OK"
                    } else {
                        "Missing"
                    }
                ),
            );
        }
        ctx.end();
        ctx.pop_style_var(1);
        ctx.pop_style_color(1);

        // 2. Main Content Panel
        ctx.set_next_window_pos(Vec2::new(layout.content_x, 0.0), Cond::ALWAYS);
        ctx.set_next_window_size(Vec2::new(layout.content_w, layout.content_h), Cond::ALWAYS);
        ctx.push_style_color(Col::WindowBg, pal.bg_panel);
        ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(22.0, 18.0));
        if ctx.begin_ex("##hub_content", None, panel_flags) {
            match self.nav {
                HubNav::Projects => {
                    text_colored(ctx, pal.col32_text, "Projects");
                    ctx.same_line_ex(0.0, 18.0);
                    ctx.set_next_item_width(240.0);
                    input_text_hint(
                        ctx,
                        "##proj_search",
                        "Search projects...",
                        &mut self.search_query,
                        64,
                    );
                    ctx.same_line_ex(0.0, 10.0);
                    if button(ctx, "+ New Project") {
                        self.nav = HubNav::Create;
                    }
                    ctx.same_line_ex(0.0, 8.0);
                    if button(ctx, "Join Collab") {
                        self.nav = HubNav::Collab;
                    }

                    ctx.dummy(Vec2::new(0.0, 8.0));

                    // Hero banner
                    let bp = ctx.get_cursor_screen_pos();
                    let bw = (layout.content_w - 44.0).max(320.0);
                    let bh = 86.0_f32;
                    let dl = ctx.current_draw_list_mut();
                    dl.add_rect_filled_ex(
                        bp,
                        Vec2::new(bp.x + bw, bp.y + bh),
                        pal.col32_bg_card,
                        8.0,
                        DrawFlags::NONE,
                    );
                    dl.add_rect_ex(
                        bp,
                        Vec2::new(bp.x + bw, bp.y + bh),
                        pal.col32_border,
                        8.0,
                        DrawFlags::NONE,
                        1.0,
                    );
                    dl.add_rect_filled_ex(
                        Vec2::new(bp.x + 12.0, bp.y + 16.0),
                        Vec2::new(bp.x + 16.0, bp.y + bh - 16.0),
                        pal.col32_accent,
                        2.0,
                        DrawFlags::NONE,
                    );
                    draw_cairn_logo(
                        dl,
                        Vec2::new(bp.x + 48.0, bp.y + 43.0),
                        19.0,
                        pal.col32_accent,
                    );
                    ctx.set_cursor_screen_pos(Vec2::new(bp.x + 82.0, bp.y + 16.0));
                    text_colored(
                        ctx,
                        pal.col32_text,
                        &format!(
                            "Cairn Engine v{}  ·  Studio Workspace",
                            env!("CARGO_PKG_VERSION")
                        ),
                    );
                    ctx.set_cursor_screen_pos(Vec2::new(bp.x + 82.0, bp.y + 38.0));
                    text_disabled(
                        ctx,
                        "Rust 2024  •  wgpu 30  •  rimgui 0.2  •  7 Native DLLs  •  Double-AEAD Export",
                    );
                    ctx.set_cursor_screen_pos(Vec2::new(bp.x + bw - 178.0, bp.y + 29.0));
                    if button(ctx, "Open Sandbox Editor") {
                        action_open_sandbox = true;
                    }
                    ctx.set_cursor_screen_pos(Vec2::new(bp.x, bp.y + bh + 14.0));

                    // Starter Templates Grid (templates from hub_templates.rs)
                    text_disabled(ctx, "STARTER TEMPLATES");
                    ctx.dummy(Vec2::new(0.0, 4.0));
                    let cols = layout.template_cols.clamp(1, 3);
                    let gap = 10.0_f32;
                    let card_w = ((bw - gap * (cols as f32 - 1.0)) / cols as f32).max(180.0);
                    let card_h = 74.0_f32;
                    let tpls = all_templates();
                    for (idx, tpl) in tpls.iter().enumerate() {
                        if idx % cols != 0 {
                            ctx.same_line_ex(0.0, gap);
                        }
                        let cp = ctx.get_cursor_screen_pos();
                        let atlas = ctx.fonts.clone();
                        let dl = ctx.current_draw_list_mut();
                        dl.add_rect_filled_ex(
                            cp,
                            Vec2::new(cp.x + card_w, cp.y + card_h),
                            pal.col32_bg_card,
                            6.0,
                            DrawFlags::NONE,
                        );
                        dl.add_rect_ex(
                            cp,
                            Vec2::new(cp.x + card_w, cp.y + card_h),
                            pal.col32_border,
                            6.0,
                            DrawFlags::NONE,
                            1.0,
                        );
                        let accent =
                            im_col32(tpl.accent_rgb[0], tpl.accent_rgb[1], tpl.accent_rgb[2], 255);
                        dl.add_rect_filled_ex(
                            Vec2::new(cp.x, cp.y + 8.0),
                            Vec2::new(cp.x + 4.0, cp.y + card_h - 8.0),
                            accent,
                            2.0,
                            DrawFlags::NONE,
                        );
                        dl.add_text_with_atlas(
                            &atlas,
                            Vec2::new(cp.x + 14.0, cp.y + 12.0),
                            pal.col32_text,
                            tpl.title,
                        );
                        dl.add_text_with_atlas(
                            &atlas,
                            Vec2::new(cp.x + 14.0, cp.y + 31.0),
                            pal.col32_text_muted,
                            &truncate_middle(tpl.subtitle, 28),
                        );
                        ctx.set_cursor_screen_pos(Vec2::new(cp.x + 14.0, cp.y + 49.0));
                        let pt = template_from_hub(tpl);
                        if small_button(ctx, &format!("Launch##tpl_{idx}")) {
                            action_quick_create = Some((tpl.preset_name, pt));
                        }
                        ctx.same_line_ex(0.0, 6.0);
                        if small_button(ctx, &format!("Use##tpl_{idx}")) {
                            self.new_project_name = tpl.preset_name.to_string();
                            self.new_project_template = pt;
                            self.nav = HubNav::Create;
                        }
                        ctx.set_cursor_screen_pos(Vec2::new(cp.x + card_w, cp.y));
                        ctx.dummy(Vec2::new(0.0, card_h + 6.0));
                        if (idx + 1) % cols != 0 && idx + 1 < tpls.len() {
                            ctx.set_cursor_screen_pos(Vec2::new(cp.x, cp.y));
                        }
                    }

                    ctx.dummy(Vec2::new(0.0, 8.0));
                    text_disabled(ctx, "RECENT PROJECTS");
                    ctx.dummy(Vec2::new(0.0, 4.0));

                    if self.catalog.projects.is_empty() {
                        text_disabled(
                            ctx,
                            "No projects yet. Click '+ New Project' or launch a template above.",
                        );
                    } else {
                        let q = self.search_query.trim().to_string();
                        for (idx, proj) in self.catalog.projects.iter().enumerate() {
                            if !q.is_empty() && fuzzy_score(&q, &proj.name).is_none() {
                                continue;
                            }
                            let is_missing = !proj.path.exists();
                            let has_git = proj.path.join(".git").exists();
                            let is_pinned = self.meta.is_pinned(&proj.path);

                            let rp = ctx.get_cursor_screen_pos();
                            let rh = 56.0_f32;
                            let dl = ctx.current_draw_list_mut();
                            dl.add_rect_filled_ex(
                                rp,
                                Vec2::new(rp.x + bw, rp.y + rh),
                                pal.col32_bg_card,
                                6.0,
                                DrawFlags::NONE,
                            );
                            dl.add_rect_ex(
                                rp,
                                Vec2::new(rp.x + bw, rp.y + rh),
                                if is_pinned {
                                    pal.col32_accent
                                } else {
                                    pal.col32_border
                                },
                                6.0,
                                DrawFlags::NONE,
                                1.0,
                            );
                            ctx.set_cursor_screen_pos(Vec2::new(rp.x + 14.0, rp.y + 9.0));
                            let mut title_line = proj.name.clone();
                            if is_pinned {
                                title_line.push_str("  [PIN]");
                            }
                            if has_git {
                                title_line.push_str("  [GIT]");
                            }
                            if is_missing {
                                title_line.push_str("  [MISSING]");
                            }
                            text_colored(
                                ctx,
                                if is_missing {
                                    pal.col32_error
                                } else {
                                    pal.col32_text
                                },
                                &title_line,
                            );
                            ctx.set_cursor_screen_pos(Vec2::new(rp.x + 14.0, rp.y + 30.0));
                            text_disabled(
                                ctx,
                                &format!(
                                    "v{}  •  {}",
                                    proj.engine_version,
                                    truncate_middle(&proj.path.display().to_string(), 62)
                                ),
                            );

                            ctx.set_cursor_screen_pos(Vec2::new(rp.x + bw - 256.0, rp.y + 16.0));
                            if small_button(ctx, &format!("Pin##p_{idx}")) {
                                action_toggle_pin = Some(proj.path.clone());
                            }
                            ctx.same_line_ex(0.0, 6.0);
                            if small_button(ctx, &format!("Open##p_{idx}")) {
                                action_open_editor = Some(proj.path.clone());
                            }
                            ctx.same_line_ex(0.0, 6.0);
                            if small_button(ctx, &format!("Run##p_{idx}")) {
                                action_run_app = Some(proj.path.clone());
                            }
                            ctx.same_line_ex(0.0, 6.0);
                            if small_button(ctx, &format!("Folder##p_{idx}")) {
                                action_open_folder = Some(proj.path.clone());
                            }
                            ctx.same_line_ex(0.0, 6.0);
                            if small_button(ctx, &format!("X##p_{idx}")) {
                                action_remove_idx = Some(idx);
                            }
                            ctx.set_cursor_screen_pos(Vec2::new(rp.x, rp.y + rh + 8.0));
                        }
                    }
                }
                HubNav::Create => {
                    text_colored(ctx, pal.col32_text, "Create or Open Project");
                    ctx.dummy(Vec2::new(0.0, 8.0));

                    text(ctx, "New 3D Project");
                    separator(ctx);
                    ctx.dummy(Vec2::new(0.0, 4.0));

                    text_disabled(ctx, "Project Name");
                    ctx.set_next_item_width(420.0);
                    input_text_hint(
                        ctx,
                        "##new_name",
                        "MyCairnProject",
                        &mut self.new_project_name,
                        64,
                    );

                    ctx.dummy(Vec2::new(0.0, 6.0));
                    text_disabled(ctx, "Location");
                    ctx.set_next_item_width(420.0);
                    input_text_hint(
                        ctx,
                        "##new_parent",
                        "C:\\Users\\...\\CairnProjects",
                        &mut self.new_project_parent,
                        260,
                    );
                    ctx.same_line_ex(0.0, 8.0);
                    let picking = self.folder_pick_rx.is_some();
                    if button(
                        ctx,
                        if picking {
                            "Opening...##loc"
                        } else {
                            "Browse...##loc"
                        },
                    ) && !picking
                    {
                        action_browse_parent = true;
                    }

                    ctx.dummy(Vec2::new(0.0, 6.0));
                    text_disabled(ctx, "Template");
                    if button(
                        ctx,
                        if self.new_project_template == ProjectTemplate::Cairn3DDemo {
                            "[3D Cairn Demo]"
                        } else {
                            "3D Cairn Demo"
                        },
                    ) {
                        self.new_project_template = ProjectTemplate::Cairn3DDemo;
                    }
                    ctx.same_line_ex(0.0, 8.0);
                    if button(
                        ctx,
                        if self.new_project_template == ProjectTemplate::Empty3DWorld {
                            "[Empty 3D World]"
                        } else {
                            "Empty 3D World"
                        },
                    ) {
                        self.new_project_template = ProjectTemplate::Empty3DWorld;
                    }
                    ctx.same_line_ex(0.0, 8.0);
                    if button(
                        ctx,
                        if self.new_project_template == ProjectTemplate::Playground {
                            "[Playground]"
                        } else {
                            "Playground"
                        },
                    ) {
                        self.new_project_template = ProjectTemplate::Playground;
                    }

                    ctx.dummy(Vec2::new(0.0, 8.0));
                    checkbox(
                        ctx,
                        "Initialize Git repository (.git + .gitignore) automatically",
                        &mut self.new_project_auto_git,
                    );
                    if self.new_project_auto_git {
                        text_disabled(ctx, "Optional Git Remote URL (origin)");
                        ctx.set_next_item_width(420.0);
                        input_text_hint(
                            ctx,
                            "##git_remote",
                            "https://github.com/user/my-game.git",
                            &mut self.new_project_git_remote,
                            240,
                        );
                    }

                    ctx.dummy(Vec2::new(0.0, 10.0));
                    if button(ctx, "Create & Open Project") {
                        action_create_project = true;
                    }

                    ctx.dummy(Vec2::new(0.0, 22.0));
                    text(ctx, "Open Existing Project");
                    separator(ctx);
                    ctx.dummy(Vec2::new(0.0, 4.0));
                    text_disabled(ctx, "Path to project folder or project.cairn");
                    ctx.set_next_item_width(420.0);
                    input_text_hint(
                        ctx,
                        "##existing_path",
                        "C:\\path\\to\\project",
                        &mut self.existing_project_path,
                        260,
                    );
                    ctx.same_line_ex(0.0, 8.0);
                    let picking = self.folder_pick_rx.is_some();
                    if button(
                        ctx,
                        if picking {
                            "Opening...##exist"
                        } else {
                            "Browse...##exist"
                        },
                    ) && !picking
                    {
                        action_browse_existing = true;
                    }
                    ctx.dummy(Vec2::new(0.0, 6.0));
                    if button(ctx, "Add & Open Project") {
                        action_add_existing = true;
                    }
                }
                HubNav::Installs => {
                    text_colored(ctx, pal.col32_text, "Installed Engine Versions");
                    ctx.same_line_ex(0.0, 16.0);
                    if small_button(ctx, "All") {
                        self.install_channel_filter = None;
                    }
                    ctx.same_line_ex(0.0, 6.0);
                    if small_button(ctx, "Stable") {
                        self.install_channel_filter = Some(ReleaseChannel::Stable);
                    }
                    ctx.same_line_ex(0.0, 6.0);
                    if small_button(ctx, "Beta") {
                        self.install_channel_filter = Some(ReleaseChannel::Beta);
                    }
                    ctx.same_line_ex(0.0, 6.0);
                    if small_button(ctx, "Nightly") {
                        self.install_channel_filter = Some(ReleaseChannel::Nightly);
                    }
                    ctx.dummy(Vec2::new(0.0, 6.0));
                    text_disabled(ctx, &self.installs.format_summary());
                    separator(ctx);
                    ctx.dummy(Vec2::new(0.0, 6.0));

                    let bw = (layout.content_w - 44.0).max(320.0);
                    let list: Vec<_> = match self.install_channel_filter {
                        Some(ch) => self.installs.filtered_by_channel(ch),
                        None => self.installs.installs.iter().collect(),
                    };
                    if list.is_empty() {
                        text_disabled(ctx, "No engine builds found for selected channel.");
                    } else {
                        for (idx, inst) in list.iter().enumerate() {
                            let rp = ctx.get_cursor_screen_pos();
                            let rh = 62.0_f32;
                            let dl = ctx.current_draw_list_mut();
                            dl.add_rect_filled_ex(
                                rp,
                                Vec2::new(rp.x + bw, rp.y + rh),
                                pal.col32_bg_card,
                                6.0,
                                DrawFlags::NONE,
                            );
                            dl.add_rect_ex(
                                rp,
                                Vec2::new(rp.x + bw, rp.y + rh),
                                if inst.is_default {
                                    pal.col32_accent
                                } else {
                                    pal.col32_border
                                },
                                6.0,
                                DrawFlags::NONE,
                                1.0,
                            );
                            ctx.set_cursor_screen_pos(Vec2::new(rp.x + 14.0, rp.y + 10.0));
                            text_colored(
                                ctx,
                                pal.col32_text,
                                &format!(
                                    "Cairn Engine {}  [{}]{}",
                                    inst.version,
                                    inst.channel.label(),
                                    if inst.is_default { "  • DEFAULT" } else { "" }
                                ),
                            );
                            ctx.set_cursor_screen_pos(Vec2::new(rp.x + 14.0, rp.y + 33.0));
                            text_disabled(
                                ctx,
                                &format!(
                                    "{} MB  •  {} DLLs  •  {}",
                                    inst.size_mb,
                                    inst.dll_count,
                                    truncate_middle(&inst.path.display().to_string(), 54)
                                ),
                            );
                            ctx.set_cursor_screen_pos(Vec2::new(rp.x + bw - 230.0, rp.y + 20.0));
                            if small_button(ctx, &format!("Default##inst_{idx}")) {
                                action_set_default_install = Some(inst.version.clone());
                            }
                            ctx.same_line_ex(0.0, 6.0);
                            if small_button(ctx, &format!("Editor##inst_{idx}")) {
                                action_open_sandbox = true;
                            }
                            ctx.same_line_ex(0.0, 6.0);
                            if small_button(ctx, &format!("Folder##inst_{idx}")) {
                                action_open_folder = Some(inst.path.clone());
                            }
                            ctx.set_cursor_screen_pos(Vec2::new(rp.x, rp.y + rh + 8.0));
                        }
                    }

                    ctx.dummy(Vec2::new(0.0, 14.0));
                    text(ctx, "Runtime DLL Health Check");
                    ctx.same_line_ex(0.0, 12.0);
                    if small_button(ctx, "Rescan") {
                        action_rescan_dlls = true;
                    }
                    separator(ctx);
                    text_disabled(ctx, &self.dll_report.summary_line());
                    for item in &self.dll_report.items {
                        let col = if item.present {
                            pal.col32_success
                        } else {
                            pal.col32_error
                        };
                        text_colored(
                            ctx,
                            col,
                            &format!(
                                "{}  {}  ({:.1} MB)",
                                if item.present { "[OK]" } else { "[MISSING]" },
                                item.name,
                                item.size_bytes as f64 / (1024.0 * 1024.0)
                            ),
                        );
                    }
                }
                HubNav::Collab => {
                    text_colored(ctx, pal.col32_text, "Join Collab Project");
                    ctx.dummy(Vec2::new(0.0, 4.0));
                    text_disabled(
                        ctx,
                        "Connect to a teammate's live Cairn Editor session and collaborate in real time.",
                    );
                    separator(ctx);
                    ctx.dummy(Vec2::new(0.0, 8.0));

                    text_disabled(ctx, "Server Address (host:port)");
                    ctx.set_next_item_width(360.0);
                    input_text_hint(
                        ctx,
                        "##collab_addr",
                        "127.0.0.1:7777",
                        &mut self.collab_addr,
                        128,
                    );

                    ctx.dummy(Vec2::new(0.0, 6.0));
                    text_disabled(ctx, "Room / Project ID");
                    ctx.set_next_item_width(360.0);
                    input_text_hint(
                        ctx,
                        "##collab_room",
                        "my-game-room",
                        &mut self.collab_room,
                        64,
                    );

                    ctx.dummy(Vec2::new(0.0, 6.0));
                    text_disabled(ctx, "Display Name");
                    ctx.set_next_item_width(360.0);
                    input_text_hint(ctx, "##collab_name", "Developer", &mut self.collab_name, 48);

                    ctx.dummy(Vec2::new(0.0, 6.0));
                    text_disabled(ctx, "Bookmark Label (optional)");
                    ctx.set_next_item_width(360.0);
                    input_text_hint(
                        ctx,
                        "##collab_label",
                        "Team Server",
                        &mut self.collab_label,
                        48,
                    );

                    ctx.dummy(Vec2::new(0.0, 10.0));
                    if button(ctx, "Join Collab Session") {
                        action_join_collab = true;
                    }

                    ctx.dummy(Vec2::new(0.0, 20.0));
                    text(ctx, "Saved Sessions");
                    separator(ctx);
                    if self.collab_store.bookmarks.is_empty() {
                        text_disabled(ctx, "No saved collab sessions yet.");
                    } else {
                        for (idx, bm) in self.collab_store.bookmarks.iter().enumerate() {
                            text(
                                ctx,
                                &format!(
                                    "{}  •  {}  (room: {})",
                                    bm.label, bm.server_addr, bm.room_id
                                ),
                            );
                            ctx.same_line_ex(0.0, 10.0);
                            if small_button(ctx, &format!("Join##bm_{idx}")) {
                                action_join_bookmark = Some(bm.clone());
                            }
                            ctx.same_line_ex(0.0, 6.0);
                            if small_button(ctx, &format!("Remove##bm_{idx}")) {
                                action_remove_bookmark = Some(bm.label.clone());
                            }
                        }
                    }
                }
                HubNav::Updates => {
                    text_colored(ctx, pal.col32_text, "Engine Updates");
                    separator(ctx);
                    ctx.dummy(Vec2::new(0.0, 8.0));

                    text(
                        ctx,
                        &format!(
                            "Installed Version: Cairn Engine v{}",
                            env!("CARGO_PKG_VERSION")
                        ),
                    );
                    ctx.dummy(Vec2::new(0.0, 6.0));
                    text_disabled(ctx, "Official Update Source (read-only)");
                    text_colored(ctx, pal.col32_text_muted, DEFAULT_UPDATE_MANIFEST_URL);
                    ctx.dummy(Vec2::new(0.0, 4.0));
                    text_disabled(
                        ctx,
                        &format!("Channel: {}", self.updates_model.channel().name),
                    );
                    ctx.dummy(Vec2::new(0.0, 10.0));

                    let checking = matches!(self.update_state, UpdateCheckUiState::Checking);
                    if checking {
                        text_disabled(ctx, "Checking for updates...");
                    } else if button(ctx, "Check for Updates") {
                        action_check_updates = true;
                    }

                    ctx.dummy(Vec2::new(0.0, 12.0));
                    match &self.update_state {
                        UpdateCheckUiState::Idle => {
                            text_disabled(
                                ctx,
                                "Click 'Check for Updates' to check GitHub Releases.",
                            );
                        }
                        UpdateCheckUiState::Checking => {}
                        UpdateCheckUiState::Result(Ok(UpdateStatus::UpToDate { current })) => {
                            text_colored(
                                ctx,
                                pal.col32_success,
                                &format!("You are up to date (v{current})."),
                            );
                        }
                        UpdateCheckUiState::Result(Ok(UpdateStatus::UpdateAvailable {
                            latest,
                            notes,
                            ..
                        })) => {
                            text_colored(
                                ctx,
                                pal.col32_accent,
                                &format!("Update available: v{latest}!"),
                            );
                            for line in format_changelog_lines(notes) {
                                text_disabled(ctx, &format!("• {line}"));
                            }
                        }
                        UpdateCheckUiState::Result(Err(err)) => {
                            text_colored(
                                ctx,
                                pal.col32_warning,
                                &format!("Update check failed: {err}"),
                            );
                        }
                    }
                }
            }
        }
        ctx.end();
        ctx.pop_style_var(1);
        ctx.pop_style_color(1);

        // 3. Bottom Status Bar
        ctx.set_next_window_pos(Vec2::new(0.0, display.y - layout.status_h), Cond::ALWAYS);
        ctx.set_next_window_size(Vec2::new(display.x, layout.status_h), Cond::ALWAYS);
        ctx.push_style_color(Col::WindowBg, pal.bg_sidebar);
        ctx.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(14.0, 5.0));
        if ctx.begin_ex(
            "##hub_status",
            None,
            panel_flags | WindowFlags::NO_SCROLLBAR,
        ) {
            let cur = ctx.get_cursor_screen_pos();
            let dot_col = if self.dll_report.missing_count() == 0 {
                im_col32(72, 198, 120, 255)
            } else {
                im_col32(236, 112, 92, 255)
            };
            draw_status_dot(
                ctx.current_draw_list_mut(),
                Vec2::new(cur.x + 6.0, cur.y + 8.0),
                4.0,
                dot_col,
            );
            ctx.set_cursor_screen_pos(Vec2::new(cur.x + 18.0, cur.y + 1.0));
            let msg = if let Some(t) = self.toasts.latest() {
                t.message.as_str()
            } else {
                self.status_message.as_str()
            };
            text_disabled(ctx, msg);
        }
        ctx.end();
        ctx.pop_style_var(1);
        ctx.pop_style_color(1);

        // Apply deferred actions
        if action_cycle_theme {
            self.theme = self.theme.next();
            apply_hub_theme(&mut self.im_ctx, self.theme);
            self.settings.theme_index = match self.theme {
                HubThemePreset::Obsidian => 0,
                HubThemePreset::Midnight => 1,
                HubThemePreset::Espresso => 2,
            };
            let _ = self.settings.save_to(HubSettings::default_path());
            self.notify(ToastLevel::Info, format!("Theme: {}", self.theme.label()));
        }
        if action_browse_parent && self.folder_pick_rx.is_none() {
            let init = PathBuf::from(&self.new_project_parent);
            let (tx, rx) = mpsc::channel();
            self.folder_pick_rx = Some(rx);
            std::thread::spawn(move || {
                let picked = pick_folder(
                    "Select Parent Folder for New Cairn Project",
                    if init.exists() { Some(&init) } else { None },
                );
                let _ = tx.send((true, picked));
            });
            self.notify(ToastLevel::Info, "Opened folder picker...");
        }
        if action_browse_existing && self.folder_pick_rx.is_none() {
            let init = PathBuf::from(&self.existing_project_path);
            let (tx, rx) = mpsc::channel();
            self.folder_pick_rx = Some(rx);
            std::thread::spawn(move || {
                let picked = pick_folder(
                    "Select Existing Cairn Project Folder",
                    if init.exists() { Some(&init) } else { None },
                );
                let _ = tx.send((false, picked));
            });
            self.notify(ToastLevel::Info, "Opened folder picker...");
        }
        if let Some((preset, tpl)) = action_quick_create {
            let parent = PathBuf::from(&self.new_project_parent);
            let (name, dir) = unique_project_dir(&parent, preset);
            match self.create_and_register_project(&dir, &name, tpl, true, None) {
                Ok(()) => {
                    self.notify(
                        ToastLevel::Ok,
                        format!("Created '{name}' (.git initialized)."),
                    );
                    if let Err(err) = spawn_binary("cairn-editor", Some(&dir)) {
                        self.notify(ToastLevel::Error, format!("Launch failed: {err}"));
                    }
                }
                Err(err) => self.notify(ToastLevel::Error, format!("Create failed: {err}")),
            }
        }
        if action_create_project {
            let raw_name = self.new_project_name.trim().to_string();
            let parent = PathBuf::from(self.new_project_parent.trim());
            if raw_name.is_empty() {
                self.notify(ToastLevel::Warn, "Please enter a project name.");
            } else {
                let dir = parent.join(&raw_name);
                let remote = if self.new_project_git_remote.trim().is_empty() {
                    None
                } else {
                    Some(self.new_project_git_remote.trim().to_string())
                };
                match self.create_and_register_project(
                    &dir,
                    &raw_name,
                    self.new_project_template,
                    self.new_project_auto_git,
                    remote.as_deref(),
                ) {
                    Ok(()) => {
                        self.notify(
                            ToastLevel::Ok,
                            format!(
                                "Created '{raw_name}'{}.",
                                if self.new_project_auto_git {
                                    " with .git + .gitignore"
                                } else {
                                    ""
                                }
                            ),
                        );
                        self.nav = HubNav::Projects;
                        if let Err(err) = spawn_binary("cairn-editor", Some(&dir)) {
                            self.notify(ToastLevel::Error, format!("Launch failed: {err}"));
                        }
                    }
                    Err(err) => self.notify(ToastLevel::Error, format!("Create failed: {err}")),
                }
            }
        }
        if action_add_existing {
            let p = PathBuf::from(self.existing_project_path.trim());
            match ProjectManifest::load(&p) {
                Ok(manifest) => {
                    let root = if p.is_dir() {
                        p
                    } else {
                        p.parent().unwrap_or(&p).to_path_buf()
                    };
                    self.catalog.add_or_update(RecentProject {
                        name: manifest.name.clone(),
                        path: root.clone(),
                        engine_version: manifest.engine_version,
                    });
                    let _ = self.catalog.save();
                    self.nav = HubNav::Projects;
                    self.notify(ToastLevel::Ok, format!("Added '{}'.", manifest.name));
                    let _ = spawn_binary("cairn-editor", Some(&root));
                }
                Err(err) => self.notify(ToastLevel::Error, format!("Invalid project: {err}")),
            }
        }
        if action_open_sandbox {
            if let Err(err) = spawn_binary("cairn-editor", None) {
                self.notify(ToastLevel::Error, format!("Launch failed: {err}"));
            } else {
                self.notify(ToastLevel::Ok, "Opened Cairn Editor (sandbox).");
            }
        }
        if let Some(dir) = action_open_editor {
            if let Err(err) = spawn_binary("cairn-editor", Some(&dir)) {
                self.notify(ToastLevel::Error, format!("Launch failed: {err}"));
            } else {
                self.notify(ToastLevel::Ok, format!("Opened {}", dir.display()));
            }
        }
        if let Some(dir) = action_run_app {
            if let Err(err) = spawn_binary("cairn-app", Some(&dir)) {
                self.notify(ToastLevel::Error, format!("Player failed: {err}"));
            } else {
                self.notify(ToastLevel::Ok, "Launched Cairn Runtime player.");
            }
        }
        if let Some(dir) = action_open_folder {
            open_folder_in_explorer(&dir);
        }
        if let Some(idx) = action_remove_idx
            && idx < self.catalog.projects.len()
        {
            let removed = self.catalog.projects.remove(idx);
            let _ = self.catalog.save();
            self.notify(
                ToastLevel::Info,
                format!("Removed '{}' from list.", removed.name),
            );
        }
        if let Some(path) = action_toggle_pin {
            self.meta.toggle_pin(&path);
            self.meta.sort_pinned_first();
            let _ = self.meta.save(project_meta_path());
        }
        if let Some(version) = action_set_default_install {
            let _ = self.installs.set_default(&version);
            self.notify(ToastLevel::Ok, format!("Default engine set to v{version}."));
        }
        if action_rescan_dlls {
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("."));
            self.dll_report = scan_dlls(&exe_dir);
            self.notify(ToastLevel::Info, self.dll_report.summary_line());
        }
        if action_check_updates {
            self.trigger_update_check();
        }
        if action_join_collab {
            match validate_server_addr(&self.collab_addr) {
                Ok(_) => {
                    let room = self.collab_room.trim().to_string();
                    let name = self.collab_name.trim().to_string();
                    let label = if self.collab_label.trim().is_empty() {
                        format!("{} ({})", self.collab_addr.trim(), room)
                    } else {
                        self.collab_label.trim().to_string()
                    };
                    let bm = CollabBookmark::new(
                        label,
                        self.collab_addr.trim().to_string(),
                        room.clone(),
                        name.clone(),
                        current_epoch_secs(),
                    );
                    let args =
                        build_editor_collab_args(&bm.server_addr, &bm.room_id, &bm.display_name);
                    self.collab_store.add_or_update(bm);
                    let _ = self.collab_store.save(&CollabSessionStore::default_path());
                    self.settings.collab_display_name = name;
                    let _ = self.settings.save_to(HubSettings::default_path());
                    match spawn_binary_with_args("cairn-editor", &args) {
                        Ok(()) => self.notify(
                            ToastLevel::Ok,
                            format!("Joining Collab {}...", self.collab_addr.trim()),
                        ),
                        Err(err) => self.notify(ToastLevel::Error, format!("Join failed: {err}")),
                    }
                }
                Err(err) => self.notify(ToastLevel::Warn, err),
            }
        }
        if let Some(bm) = action_join_bookmark {
            let args = bm.to_editor_args();
            match spawn_binary_with_args("cairn-editor", &args) {
                Ok(()) => self.notify(ToastLevel::Ok, format!("Joining '{}'...", bm.label)),
                Err(err) => self.notify(ToastLevel::Error, format!("Join failed: {err}")),
            }
        }
        if let Some(label) = action_remove_bookmark {
            self.collab_store.remove(&label);
            let _ = self.collab_store.save(&CollabSessionStore::default_path());
        }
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
            .with_title("Cairn Hub — Project & Collab Manager")
            .with_inner_size(winit::dpi::LogicalSize::new(1080.0, 680.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create hub window"));
        let gpu = GpuContext::new(window.clone()).expect("init GPU context");

        let settings = HubSettings::load_from(HubSettings::default_path()).unwrap_or_default();
        let theme = match settings.theme_index {
            1 => HubThemePreset::Midnight,
            2 => HubThemePreset::Espresso,
            _ => HubThemePreset::Obsidian,
        };

        let mut im_ctx = Context::new();
        apply_hub_theme(&mut im_ctx, theme);
        let mut im_platform = WinitPlatform::new();
        im_platform.attach_window(&mut im_ctx, &window);
        let mut im_renderer = ImRenderer::new(&gpu.device, &gpu.queue, gpu.surface_config.format);
        load_hub_font(&mut im_ctx, &mut im_renderer, &gpu);

        let catalog = HubCatalog::load();
        let meta = ProjectMetaStore::load(project_meta_path()).unwrap_or_default();
        let mut installs = InstallsCatalog::new();
        if let Ok(cur) = InstallsCatalog::detect_current_install() {
            let _ = installs.add_install(cur);
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let dll_report = scan_dlls(&exe_dir);
        let collab_store =
            CollabSessionStore::load(&CollabSessionStore::default_path()).unwrap_or_default();

        let default_parent = if settings.default_projects_dir.is_empty() {
            default_projects_root().display().to_string()
        } else {
            settings.default_projects_dir.clone()
        };
        let collab_name = if settings.collab_display_name.is_empty() {
            "Developer".to_string()
        } else {
            settings.collab_display_name.clone()
        };

        self.state = Some(HubState {
            gpu,
            window,
            im_renderer,
            im_platform,
            im_ctx,
            theme,
            settings,
            catalog,
            meta,
            installs,
            install_channel_filter: None,
            dll_report,
            collab_store,
            collab_addr: "127.0.0.1:7777".to_string(),
            collab_room: "default".to_string(),
            collab_name,
            collab_label: String::new(),
            nav: HubNav::Projects,
            search_query: String::new(),
            new_project_name: "MyCairnProject".to_string(),
            new_project_parent: default_parent,
            new_project_git_remote: String::new(),
            new_project_auto_git: true,
            new_project_template: ProjectTemplate::Cairn3DDemo,
            existing_project_path: String::new(),
            update_state: UpdateCheckUiState::Idle,
            update_rx: None,
            folder_pick_rx: None,
            updates_model: HubUpdatesModel::new(env!("CARGO_PKG_VERSION")),
            status_message: "Ready.".to_string(),
            toasts: ToastQueue::new(),
            last_frame: Instant::now(),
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
        state
            .im_platform
            .handle_window_event(&mut state.im_ctx, &event);

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                state.gpu.resize(size.width, size.height);
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - state.last_frame).as_secs_f32().clamp(0.001, 0.1);
                state.last_frame = now;
                state.toasts.tick(dt);

                if let Some(rx) = &state.folder_pick_rx
                    && let Ok((is_parent, picked)) = rx.try_recv()
                {
                    if let Some(dir) = picked {
                        let s = dir.display().to_string();
                        if is_parent {
                            state.new_project_parent = s.clone();
                            state.notify(ToastLevel::Ok, format!("Selected folder: {s}"));
                        } else {
                            state.existing_project_path = s.clone();
                            state.notify(ToastLevel::Ok, format!("Selected project: {s}"));
                        }
                    }
                    state.folder_pick_rx = None;
                }

                if let Some(rx) = &state.update_rx
                    && let Ok(res) = rx.try_recv()
                {
                    let msg = match &res {
                        Ok(UpdateStatus::UpToDate { current }) => (
                            ToastLevel::Ok,
                            format!("Cairn Engine v{current} is up to date."),
                        ),
                        Ok(UpdateStatus::UpdateAvailable { latest, .. }) => {
                            (ToastLevel::Info, format!("Update available: v{latest}!"))
                        }
                        Err(err) => (ToastLevel::Warn, format!("Update check failed: {err}")),
                    };
                    state.notify(msg.0, msg.1);
                    state.update_state = UpdateCheckUiState::Result(res);
                    state.update_rx = None;
                }

                state.im_ctx.io.delta_time = dt;
                state
                    .im_platform
                    .prepare_frame(&mut state.im_ctx, &state.window);
                state.im_ctx.new_frame();
                state.render_ui();
                state.im_ctx.render();
                let draw_data = state.im_ctx.get_draw_data();

                let mut encoder =
                    state
                        .gpu
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("Cairn Hub Encoder"),
                        });

                if let Some(shot_path) = state.screenshot_path.clone() {
                    let w = state.gpu.surface_config.width.max(1);
                    let h = state.gpu.surface_config.height.max(1);
                    let shot_tex = state.gpu.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("Hub Screenshot"),
                        size: wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: state.gpu.surface_config.format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    });
                    let shot_view = shot_tex.create_view(&wgpu::TextureViewDescriptor::default());
                    {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("Hub Screenshot Pass"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &shot_view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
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
                    state.gpu.queue.submit(Some(encoder.finish()));
                    state.screenshot_frames += 1;
                    if state.screenshot_frames >= 2 {
                        let mut bytes = readback_texture_rgba(
                            &state.gpu.device,
                            &state.gpu.queue,
                            &shot_tex,
                            w,
                            h,
                        );
                        if matches!(
                            state.gpu.surface_config.format,
                            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
                        ) {
                            for px in bytes.as_chunks_mut::<4>().0 {
                                px.swap(0, 2);
                            }
                        }
                        if let Some(parent) = shot_path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Some(img) = image::RgbaImage::from_raw(w, h, bytes) {
                            let _ = img.save(&shot_path);
                        }
                        event_loop.exit();
                    }
                    return;
                }

                let Some(surface) = state.gpu.surface.as_ref() else {
                    return;
                };
                let frame = match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                        let size = state.window.inner_size();
                        state.gpu.resize(size.width, size.height);
                        return;
                    }
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded => return,
                    other => {
                        log::error!("Surface error: {other:?}");
                        event_loop.exit();
                        return;
                    }
                };
                let view = frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let w = state.gpu.surface_config.width.max(1);
                let h = state.gpu.surface_config.height.max(1);
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Cairn Hub RimGui Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color {
                                    r: 0.08,
                                    g: 0.09,
                                    b: 0.11,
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
    use cairn_tools::ProjectTemplate;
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

        let playground = parse_hub_cli_args_from(["--template=playground".to_string()]);
        assert_eq!(playground.template, ProjectTemplate::Playground);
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
