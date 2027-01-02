//! Personal editor preferences. Never read or written inside a game project.
use crate::{DockPanel, EditorState, prefs_input::InputPrefs};
use anyhow::{Context as _, Result, ensure};
use cairn_rimgui::{slider as slider_float, toggle as checkbox};
use rimgui::{
    Col, Cond, Context, Vec2, Vec4, WindowFlags, button, separator, small_button, text_disabled,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use winit::keyboard::KeyCode;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Appearance {
    pub high_contrast: bool,
    pub compact: bool,
}
impl Appearance {
    pub fn apply(&self, ctx: &mut Context) {
        cairn_rimgui::configure_theme(ctx);
        if self.high_contrast {
            let style = &mut ctx.style;
            for (slot, col) in [
                (Col::WindowBg, Vec4::new(0.035, 0.043, 0.054, 1.0)),
                (Col::Text, Vec4::new(1.0, 1.0, 1.0, 1.0)),
                (Col::TextDisabled, Vec4::new(0.76, 0.79, 0.82, 1.0)),
                (Col::Border, Vec4::new(0.38, 0.45, 0.50, 1.0)),
                (Col::Header, Vec4::new(0.12, 0.32, 0.30, 1.0)),
            ] {
                style.colors[slot as usize] = col;
            }
        }
        if self.compact {
            ctx.style.frame_padding = Vec2::new(6.0, 2.0);
            ctx.style.item_spacing = Vec2::new(5.0, 3.0);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Layout {
    pub sizes: [f32; 3],
    pub panels: [DockPanel; 4],
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            sizes: [0.18, 0.23, 0.29],
            panels: [
                DockPanel::Hierarchy,
                DockPanel::Viewport,
                DockPanel::Inspector,
                DockPanel::Project,
            ],
        }
    }
}
impl Layout {
    fn validate(&mut self) {
        let default = Self::default();
        for (i, (lo, hi)) in [(0.12, 0.36), (0.16, 0.38), (0.15, 0.46)]
            .into_iter()
            .enumerate()
        {
            self.sizes[i] = if self.sizes[i].is_finite() {
                self.sizes[i].clamp(lo, hi)
            } else {
                default.sizes[i]
            };
        }
        if (0..4).any(|i| self.panels[..i].contains(&self.panels[i])) {
            self.panels = default.panels;
        }
    }
}

// Keep only settings with an editor consumer. Do not mix inactive legacy
// fields or per-project simulation defaults into the personal document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Behavior {
    pub undo_history_limit: usize,
    pub show_tooltips: bool,
    pub show_gizmo_icons: bool,
    pub show_collab_cameras: bool,
    /// Play covers the whole editor window, like the standalone Player.
    pub fullscreen_play: bool,
    /// Post-process volumes in the Scene view. Play always shows them.
    pub scene_post_fx: bool,
}
impl Default for Behavior {
    fn default() -> Self {
        Self {
            undo_history_limit: 50,
            show_tooltips: true,
            show_gizmo_icons: true,
            show_collab_cameras: true,
            fullscreen_play: true,
            scene_post_fx: true,
        }
    }
}
impl Behavior {
    fn validate(&mut self) {
        self.undo_history_limit = self.undo_history_limit.clamp(10, 500);
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Profile {
    version: u32,
    pub appearance: Appearance,
    pub layout: Layout,
    pub input: InputPrefs,
    pub general: Behavior,
    pub show_grid: bool,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            version: 1,
            appearance: Default::default(),
            layout: Default::default(),
            input: Default::default(),
            general: Default::default(),
            show_grid: true,
        }
    }
}
impl Profile {
    pub fn local_path() -> Option<PathBuf> {
        let base = crate::prefs_store::PreferencesIndex::default_path();
        base.is_absolute()
            .then(|| base.with_file_name("editor-workspace-v1.json"))
    }
    pub fn load(path: &Path) -> Result<Self> {
        let raw = match std::fs::read(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut p: Self =
            serde_json::from_slice(&raw).context("Unreadable personal preferences")?;
        ensure!(
            p.version == 1,
            "Unsupported personal preferences version {}",
            p.version
        );
        p.input.validate();
        p.general.validate();
        p.layout.validate();
        validate_shortcuts(&p.input)?;
        Ok(p)
    }
    fn save(&self, path: &Path) -> Result<()> {
        validate_shortcuts(&self.input)?;
        cairn_base::atomic_write(path, &serde_json::to_vec_pretty(self)?)
    }
    pub fn startup() -> (Self, Option<String>) {
        match Self::local_path()
            .context("No absolute user configuration directory available")
            .and_then(|path| Self::load(&path))
        {
            Ok(p) => (p, None),
            Err(e) => (
                Self::default(),
                Some(format!(
                    "{e:#}. Original preferences are protected; no file will be overwritten."
                )),
            ),
        }
    }
}
const ACTIONS: [&str; 9] = [
    "Move",
    "Rotate",
    "Scale",
    "Save",
    "Undo",
    "Redo",
    "Duplicate",
    "Focus",
    "Play",
];
fn validate_shortcuts(input: &InputPrefs) -> Result<()> {
    for (i, act) in ACTIONS.iter().enumerate() {
        let key = input
            .find_binding(act)
            .with_context(|| format!("Missing shortcut: {act}"))?;
        let plain = key.strip_prefix("Ctrl+").unwrap_or(key);
        let plain = plain.strip_prefix("Shift+").unwrap_or(plain);
        let letter = plain.len() == 1 && plain.as_bytes()[0].is_ascii_uppercase();
        let digit = plain.len() == 1 && plain.as_bytes()[0].is_ascii_digit();
        let function = (1..=12).any(|n| plain == format!("F{n}"));
        ensure!(
            (letter || digit || function) && key != "Q",
            "Unsupported shortcut for {act}: {key}"
        );
        ensure!(
            !ACTIONS[..i].iter().any(|a| input
                .find_binding(a)
                .is_some_and(|k| k.eq_ignore_ascii_case(key))),
            "Duplicate shortcut: {key}"
        );
    }
    Ok(())
}
pub fn chord(code: KeyCode, ctrl: bool, shift: bool) -> Option<String> {
    // Intentionally exclude editor-reserved navigation, delete, escape, OS, and modifier keys.
    let key = format!("{code:?}");
    let base = key
        .strip_prefix("Key")
        .filter(|s| s.len() == 1)
        .or_else(|| key.strip_prefix("Digit").filter(|s| s.len() == 1))
        .or_else(|| {
            key.strip_prefix('F')
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| (1..=12).contains(n))
                .map(|_| key.as_str())
        })?;
    if base == "Q" && !ctrl && !shift {
        return None;
    }
    Some(format!(
        "{}{}{base}",
        if ctrl { "Ctrl+" } else { "" },
        if shift { "Shift+" } else { "" }
    ))
}
pub fn action(input: &InputPrefs, chord: &str) -> Option<&'static str> {
    ACTIONS
        .into_iter()
        .find(|a| {
            input
                .find_binding(a)
                .is_some_and(|b| b.eq_ignore_ascii_case(chord))
        })
        .or_else(|| {
            (chord == "Ctrl+Shift+Z" && input.find_binding("Redo") == Some("Ctrl+Y"))
                .then_some("Redo")
        })
}
pub(super) fn capture_key(state: &mut EditorState, code: KeyCode, ctrl: bool, shift: bool) -> bool {
    let Some(target) = state.personal_capture else {
        return false;
    };
    if code == KeyCode::Escape {
        state.personal_capture = None;
        return true;
    }
    if let Some(key) = chord(code, ctrl, shift) {
        if action(&state.prefs_input, &key).is_some_and(|other| other != target) {
            state.personal_message = format!("{key} is already assigned.");
        } else {
            state.prefs_input.set_binding(target, &key);
            state.personal_message = format!("{target}: {key}. Save to keep.");
            state.personal_capture = None;
        }
    }
    true
}

pub(super) fn window(state: &mut EditorState, display: Vec2) {
    if !state.prefs_open {
        return;
    }
    let ctx = &mut state.im_ctx;
    let size = Vec2::new(
        660.0_f32.min((display.x - 20.0).max(200.0)),
        500.0_f32.min((display.y - 40.0).max(180.0)),
    );
    ctx.set_next_window_pos(
        Vec2::new((display.x - size.x) * 0.5, (display.y - size.y) * 0.5),
        Cond::APPEARING,
    );
    ctx.set_next_window_size(size, Cond::APPEARING);
    let mut open = true;
    if ctx.begin_ex(
        "Editor Preferences",
        Some(&mut open),
        WindowFlags::NO_COLLAPSE,
    ) {
        text_disabled(
            ctx,
            "Personal to this OS user. Changes preview immediately; Save persists them across projects.",
        );
        let cat = &mut state.prefs_category;
        use crate::prefs_store::PrefsCategory::{Appearance as Style, Assistant, General, Input};
        if !matches!(cat, General | Style | Input | Assistant) {
            *cat = General;
        }
        for (i, (tab, title)) in [
            (General, "General"),
            (Style, "Appearance & layout"),
            (Input, "Navigation & shortcuts"),
            (Assistant, "AI"),
        ]
        .into_iter()
        .enumerate()
        {
            if i > 0 {
                ctx.same_line();
            }
            if small_button(
                ctx,
                &format!("{}{}##tab_{i}", if *cat == tab { "> " } else { "" }, title),
            ) {
                *cat = tab;
                state.personal_capture = None;
                state.controls.clear();
            }
        }
        separator(ctx);
        if button(ctx, "Save preferences") {
            let write = (|| -> Result<()> {
                ensure!(
                    state.personal_problem.is_none(),
                    "Preferences file is protected."
                );
                let path = Profile::local_path().context("Missing settings directory")?;
                Profile {
                    layout: Layout {
                        sizes: [
                            state.split_left_frac,
                            state.split_right_frac,
                            state.split_bottom_frac,
                        ],
                        panels: state.panel_slots,
                    },
                    appearance: state.personal_appearance.clone(),
                    general: state.prefs_general.clone(),
                    input: state.prefs_input.clone(),
                    show_grid: state.prefs_graphics.show_infinite_grid,
                    ..Default::default()
                }
                .save(&path)
            })();
            state.personal_message = match write {
                Ok(()) => "Saved for this user.".into(),
                Err(e) => format!("Not saved: {e:#}"),
            };
        }
        ctx.same_line();
        if small_button(ctx, "Reset this tab") {
            match *cat {
                General => {
                    state.prefs_general = Default::default();
                    state.prefs_graphics.show_infinite_grid = true;
                }
                Style => {
                    state.personal_appearance = Default::default();
                    state.personal_appearance.apply(ctx);
                    state.reset_layout = true;
                }
                Input => {
                    state.prefs_input = Default::default();
                    state.personal_capture = None;
                }
                _ => {}
            }
            state.personal_message = "Defaults restored in this session. Save to keep.".into();
        }
        if let Some(problem) = &state.personal_problem {
            rimgui::text_wrapped(ctx, problem);
        }
        rimgui::text_wrapped(ctx, &state.personal_message);
        separator(ctx);
        match *cat {
            General => {
                checkbox(
                    ctx,
                    "Asset hover tooltips",
                    &mut state.prefs_general.show_tooltips,
                );
                checkbox(
                    ctx,
                    "Scene object icons",
                    &mut state.prefs_general.show_gizmo_icons,
                );
                checkbox(
                    ctx,
                    "Collaborator camera icons",
                    &mut state.prefs_general.show_collab_cameras,
                );
                checkbox(
                    ctx,
                    "Play in the whole window (F11)",
                    &mut state.prefs_general.fullscreen_play,
                );
                checkbox(
                    ctx,
                    "Viewport grid",
                    &mut state.prefs_graphics.show_infinite_grid,
                );
                let mut n = state.prefs_general.undo_history_limit as f32;
                if slider_float(ctx, "Undo history", &mut n, 10.0, 500.0) {
                    state.prefs_general.undo_history_limit = n.round() as usize;
                }
                text_disabled(ctx, "Unsaved documents always prompt before closing.");
            }
            Style => {
                let changed = checkbox(
                    ctx,
                    "High-contrast dark theme",
                    &mut state.personal_appearance.high_contrast,
                );
                let compact = checkbox(
                    ctx,
                    "Compact control spacing",
                    &mut state.personal_appearance.compact,
                );
                if changed || compact {
                    state.personal_appearance.apply(ctx);
                }
                slider_float(
                    ctx,
                    "Hierarchy width",
                    &mut state.split_left_frac,
                    0.12,
                    0.36,
                );
                slider_float(
                    ctx,
                    "Inspector width",
                    &mut state.split_right_frac,
                    0.16,
                    0.38,
                );
                slider_float(
                    ctx,
                    "Bottom panel height",
                    &mut state.split_bottom_frac,
                    0.15,
                    0.46,
                );
                text_disabled(
                    ctx,
                    "Saving also remembers dock order and dragged splitters.",
                );
            }
            Assistant => crate::assistant::settings(&mut state.assistant, ctx),
            Input => {
                slider_float(
                    ctx,
                    "Fly speed",
                    &mut state.prefs_input.fly_speed,
                    0.1,
                    100.0,
                );
                slider_float(
                    ctx,
                    "Shift speed multiplier",
                    &mut state.prefs_input.boost_multiplier,
                    1.0,
                    10.0,
                );
                slider_float(
                    ctx,
                    "Look sensitivity",
                    &mut state.prefs_input.mouse_sensitivity,
                    0.05,
                    10.0,
                );
                slider_float(
                    ctx,
                    "Wheel zoom",
                    &mut state.prefs_input.scroll_zoom_speed,
                    0.1,
                    10.0,
                );
                checkbox(ctx, "Invert vertical look", &mut state.prefs_input.invert_y);
                checkbox(
                    ctx,
                    "Lock cursor on right-drag",
                    &mut state.prefs_input.lock_cursor_on_rmb,
                );
                separator(ctx);
                for name in ACTIONS {
                    let key = state.prefs_input.find_binding(name).unwrap_or("Unbound");
                    let label = if state.personal_capture == Some(name) {
                        format!("Press shortcut (Esc cancels)##capture_{name}")
                    } else {
                        format!("{name}: {key}##capture_{name}")
                    };
                    if small_button(ctx, &label) {
                        state.controls.clear();
                        state.personal_capture = Some(name);
                    }
                }
                separator(ctx);
                if state.personal_capture.is_none() {
                    state.controls.show(ctx);
                }
            }
            _ => {}
        }
    }
    ctx.end();
    if !open {
        state.prefs_open = false;
        state.personal_capture = None;
        state.controls.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_roundtrip_and_legacy_defaults() {
        let path = std::env::temp_dir().join(format!(
            "cairn-personal-roundtrip-{}.json",
            std::process::id()
        ));
        let mut p = Profile::default();
        p.input.set_binding("Focus", "Shift+F");
        p.input.fly_speed = 19.0;
        p.appearance.high_contrast = true;
        p.layout.panels.swap(0, 2);
        p.layout.sizes[1] = 0.37;
        p.general.show_tooltips = false;
        p.show_grid = false;
        p.save(&path).unwrap();
        assert_eq!(Profile::load(&path).unwrap(), p);
        std::fs::write(&path, br#"{"version":1,"appearance":{"compact":true}}"#).unwrap();
        let recovered = Profile::load(&path).unwrap();
        assert!(recovered.appearance.compact);
        assert!(recovered.show_grid);
        assert_eq!(recovered.input, InputPrefs::default());
        std::fs::write(&path, b"{bad").unwrap();
        assert!(Profile::load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{bad");
        std::fs::write(&path, br#"{"version":1000}"#).unwrap();
        assert!(Profile::load(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn invalid_layout_is_sanitized() {
        let mut l = Layout {
            sizes: [f32::NAN, -1.0, 2.0],
            panels: [DockPanel::Viewport; 4],
        };
        l.validate();
        assert_eq!(l.sizes, [0.18, 0.16, 0.46]);
        assert_eq!(l.panels, Layout::default().panels);
    }
    #[test]
    fn shortcut_dispatch_uses_personal_bindings() {
        let mut p = InputPrefs::default();
        let f5 = chord(KeyCode::F5, false, false).unwrap();
        assert_eq!(
            action(&p, &chord(KeyCode::KeyS, true, false).unwrap()),
            Some("Save")
        );
        assert_eq!(action(&p, &f5), None);
        p.set_binding("Play", &f5);
        assert_eq!(action(&p, &f5), Some("Play"));
        assert_eq!(action(&p, "Ctrl+P"), None);
        assert!(chord(KeyCode::Escape, false, false).is_none());
        assert!(chord(KeyCode::KeyQ, false, false).is_none());
        assert!(validate_shortcuts(&p).is_ok());
        p.set_binding("Focus", "F5");
        assert!(validate_shortcuts(&p).is_err());
        p.set_binding("Focus", "Ctrl+Delete");
        assert!(validate_shortcuts(&p).is_err());
    }
}
