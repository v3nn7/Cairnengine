//! Godot/Unity-style Script Code Editor panel for native Rust `cdylib` scripts.

use cairn_script_core::CAIRN_SCRIPT_ABI_VERSION;

// Cairn Graphite Dark Theme palette tokens (kept in sync with `main.rs`).
const BG_BAR: egui::Color32 = egui::Color32::from_rgb(22, 26, 33); // #161A21
const BG_GUTTER: egui::Color32 = egui::Color32::from_rgb(17, 20, 25); // #111419
const BG_CODE: egui::Color32 = egui::Color32::from_rgb(19, 22, 29); // #13161D
const BORDER: egui::Color32 = egui::Color32::from_rgb(41, 47, 59); // #292F3B
const TEXT: egui::Color32 = egui::Color32::from_rgb(226, 232, 240); // #E2E8F0
const MUTED: egui::Color32 = egui::Color32::from_rgb(138, 148, 166); // #8A94A6
const ACCENT: egui::Color32 = egui::Color32::from_rgb(76, 158, 245); // #4C9EF5
const GREEN_OK: egui::Color32 = egui::Color32::from_rgb(52, 211, 153); // #34D399
const AMBER_DIRTY: egui::Color32 = egui::Color32::from_rgb(245, 183, 76); // #F5B74C

const CODE_FONT_SIZE: f32 = 13.0;
const GUTTER_MIN_WIDTH: f32 = 42.0;

/// Built-in starter templates for Cairn native Rust `cdylib` C-ABI scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScriptTemplate {
    /// Minimal `on_update` tick returning an identity transform delta.
    #[default]
    BasicTick,
    /// Rotates and gently oscillates the attached entity each frame.
    SpinOscillator,
    /// Full lifecycle stub wiring `on_start`, `on_update`, and `on_destroy`.
    LifecycleHooks,
}

impl ScriptTemplate {
    pub const ALL: &'static [ScriptTemplate] = &[
        ScriptTemplate::BasicTick,
        ScriptTemplate::SpinOscillator,
        ScriptTemplate::LifecycleHooks,
    ];

    /// Display name shown in the editor toolbar template selector.
    pub fn label(self) -> &'static str {
        match self {
            ScriptTemplate::BasicTick => "Basic C-ABI Tick",
            ScriptTemplate::SpinOscillator => "Spin & Oscillator",
            ScriptTemplate::LifecycleHooks => "Full Lifecycle Hooks",
        }
    }

    /// Suggested source filename when switching to this template.
    pub fn default_filename(self) -> &'static str {
        match self {
            ScriptTemplate::BasicTick => "basic_script.rs",
            ScriptTemplate::SpinOscillator => "spin_oscillator.rs",
            ScriptTemplate::LifecycleHooks => "lifecycle_script.rs",
        }
    }

    /// Generates Rust `cdylib` source targeting the engine's `CAIRN_SCRIPT_ABI_VERSION`.
    pub fn source(self) -> String {
        let abi = CAIRN_SCRIPT_ABI_VERSION;
        match self {
            ScriptTemplate::BasicTick => format!(
                r#"//! Cairn native Rust `cdylib` script (C-ABI v{abi}).
//!
//! Compile with `crate-type = ["cdylib"]` and hot-reload from the Cairn editor.

use cairn_sdk::{{
    CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext, ScriptTransformDelta, ScriptVTable,
}};

extern "C" fn on_update(ctx: ScriptTickContext) -> ScriptTransformDelta {{
    if ctx.abi_version != CAIRN_SCRIPT_ABI_VERSION {{
        return ScriptTransformDelta::default();
    }}

    ScriptTransformDelta {{
        position_offset: [0.0, 0.0, 0.0],
        rotation_offset_deg: [0.0, ctx.dt * 45.0, 0.0],
        scale_mul: [1.0, 1.0, 1.0],
    }}
}}

#[unsafe(no_mangle)]
pub extern "C" fn cairn_script_vtable() -> ScriptVTable {{
    ScriptVTable {{
        abi_version: CAIRN_SCRIPT_ABI_VERSION, // {abi}
        on_start: None,
        on_update: Some(on_update),
        on_destroy: None,
    }}
}}
"#
            ),
            ScriptTemplate::SpinOscillator => format!(
                r#"//! Cairn native Rust `cdylib` script: Spin & Oscillator (C-ABI v{abi}).

use cairn_sdk::{{
    CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext, ScriptTransformDelta, ScriptVTable,
}};

const SPIN_DEG_PER_SEC: f32 = 60.0;
const BOB_AMPLITUDE: f32 = 0.015;
const BOB_SPEED: f32 = 2.5;

extern "C" fn on_update(ctx: ScriptTickContext) -> ScriptTransformDelta {{
    if ctx.abi_version != CAIRN_SCRIPT_ABI_VERSION {{
        return ScriptTransformDelta::default();
    }}

    let bob_y = (ctx.elapsed * BOB_SPEED).sin() * BOB_AMPLITUDE;
    ScriptTransformDelta {{
        position_offset: [0.0, bob_y, 0.0],
        rotation_offset_deg: [0.0, ctx.dt * SPIN_DEG_PER_SEC, 0.0],
        scale_mul: [1.0, 1.0, 1.0],
    }}
}}

#[unsafe(no_mangle)]
pub extern "C" fn cairn_script_vtable() -> ScriptVTable {{
    ScriptVTable {{
        abi_version: CAIRN_SCRIPT_ABI_VERSION, // {abi}
        on_start: None,
        on_update: Some(on_update),
        on_destroy: None,
    }}
}}
"#
            ),
            ScriptTemplate::LifecycleHooks => format!(
                r#"//! Cairn native Rust `cdylib` script: Full Lifecycle Hooks (C-ABI v{abi}).

use cairn_sdk::{{
    CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext, ScriptTransformDelta, ScriptVTable,
}};

extern "C" fn on_start(entity_id: u64) {{
    let _ = entity_id;
}}

extern "C" fn on_update(ctx: ScriptTickContext) -> ScriptTransformDelta {{
    if ctx.abi_version != CAIRN_SCRIPT_ABI_VERSION {{
        return ScriptTransformDelta::default();
    }}

    ScriptTransformDelta::default()
}}

extern "C" fn on_destroy(entity_id: u64) {{
    let _ = entity_id;
}}

#[unsafe(no_mangle)]
pub extern "C" fn cairn_script_vtable() -> ScriptVTable {{
    ScriptVTable {{
        abi_version: CAIRN_SCRIPT_ABI_VERSION, // {abi}
        on_start: Some(on_start),
        on_update: Some(on_update),
        on_destroy: Some(on_destroy),
    }}
}}
"#
            ),
        }
    }
}

/// Persistent UI state for the Script Code Editor panel.
#[derive(Debug, Clone)]
pub struct CodeEditorState {
    pub filename: String,
    pub source: String,
    pub template: ScriptTemplate,
    pub dirty: bool,
    pub status_message: Option<String>,
}

impl Default for CodeEditorState {
    fn default() -> Self {
        Self::new(ScriptTemplate::default())
    }
}

impl CodeEditorState {
    /// Creates editor state populated with the given Cairn script template.
    pub fn new(template: ScriptTemplate) -> Self {
        Self {
            filename: template.default_filename().to_string(),
            source: template.source(),
            template,
            dirty: false,
            status_message: Some(format!("Loaded {}", template.label())),
        }
    }

    /// Switches to a different template, updating filename and source buffer.
    pub fn apply_template(&mut self, template: ScriptTemplate) {
        self.template = template;
        self.filename = template.default_filename().to_string();
        self.source = template.source();
        self.dirty = false;
        self.status_message = Some(format!("Switched to {}", template.label()));
    }

    /// Restores the source buffer to the currently selected template's default code.
    pub fn reset_template(&mut self) {
        self.source = self.template.source();
        self.dirty = false;
        self.status_message = Some(format!("Reset to {}", self.template.label()));
    }

    /// Returns the number of visible lines in the source buffer (at least 1).
    pub fn line_count(&self) -> usize {
        if self.source.is_empty() {
            return 1;
        }
        let lines = self.source.lines().count();
        if self.source.ends_with('\n') {
            lines + 1
        } else {
            lines.max(1)
        }
    }
}

/// Renders the Godot/Unity-style Script Code Editor panel with line-number gutter,
/// dark `#13161D` code surface, template selector, and Reset Template button.
pub fn show_code_editor(ui: &mut egui::Ui, state: &mut CodeEditorState) {
    let available = ui.available_size();

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

        // Top toolbar: filename, dirty indicator, template selector, Reset Template.
        egui::Frame::new()
            .fill(BG_BAR)
            .stroke(egui::Stroke::new(1.0, BORDER))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);

                    let indicator = if state.dirty {
                        egui::RichText::new("●").color(AMBER_DIRTY).size(12.0)
                    } else {
                        egui::RichText::new("●").color(GREEN_OK).size(10.0)
                    };
                    ui.label(indicator);

                    let file_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.filename)
                            .font(egui::FontId::monospace(12.0))
                            .desired_width(170.0)
                            .hint_text("script.rs"),
                    );
                    if file_resp.changed() {
                        state.dirty = true;
                        state.status_message = None;
                    }

                    ui.separator();

                    ui.label(egui::RichText::new("Template").color(MUTED).size(11.5));
                    let mut selected = state.template;
                    egui::ComboBox::from_id_salt("cairn_code_editor_template")
                        .selected_text(state.template.label())
                        .width(170.0)
                        .show_ui(ui, |ui| {
                            for &tmpl in ScriptTemplate::ALL {
                                ui.selectable_value(&mut selected, tmpl, tmpl.label());
                            }
                        });
                    if selected != state.template {
                        state.apply_template(selected);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(egui::RichText::new("Reset Template").size(11.5))
                            .on_hover_text("Restore the source buffer to the selected template")
                            .clicked()
                        {
                            state.reset_template();
                        }
                    });
                });
            });

        // Main scrollable code surface with synchronized line-number gutter.
        let status_bar_height = 24.0;
        let toolbar_height = 34.0;
        let body_height = (available.y - toolbar_height - status_bar_height).max(160.0);
        let line_count = state.line_count();
        let line_digits = line_count.to_string().len();
        let gutter_width = GUTTER_MIN_WIDTH.max((line_digits as f32) * 9.0 + 18.0);
        let font_id = egui::FontId::monospace(CODE_FONT_SIZE);

        egui::Frame::new()
            .fill(BG_CODE)
            .stroke(egui::Stroke::new(1.0, BORDER))
            .show(ui, |ui| {
                egui::ScrollArea::both()
                    .id_salt("cairn_code_editor_scroll")
                    .max_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

                            // Line numbers gutter.
                            egui::Frame::new()
                                .fill(BG_GUTTER)
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(gutter_width - 16.0);
                                    let mut gutter_text =
                                        String::with_capacity(line_count * (line_digits + 1));
                                    for i in 1..=line_count {
                                        if i > 1 {
                                            gutter_text.push('\n');
                                        }
                                        gutter_text
                                            .push_str(&format!("{i:>width$}", width = line_digits));
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(gutter_text)
                                                .font(font_id.clone())
                                                .color(MUTED),
                                        )
                                        .selectable(false),
                                    );
                                });

                            // Hairline divider between gutter and code surface.
                            let (divider_rect, _) = ui.allocate_exact_size(
                                egui::vec2(1.0, body_height.max((line_count as f32) * 16.5)),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(divider_rect, 0.0, BORDER);

                            // Editable dark code surface (#13161D).
                            egui::Frame::new()
                                .fill(BG_CODE)
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.scope(|ui| {
                                        let visuals = ui.visuals_mut();
                                        visuals.extreme_bg_color = BG_CODE;
                                        visuals.override_text_color = Some(TEXT);
                                        visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
                                        visuals.widgets.hovered.bg_stroke = egui::Stroke::NONE;
                                        visuals.widgets.active.bg_stroke = egui::Stroke::NONE;

                                        let response = ui.add(
                                            egui::TextEdit::multiline(&mut state.source)
                                                .code_editor()
                                                .font(font_id.clone())
                                                .desired_width(f32::INFINITY)
                                                .desired_rows(line_count.max(16))
                                                .lock_focus(true),
                                        );
                                        if response.changed() {
                                            state.dirty = true;
                                            state.status_message = None;
                                        }
                                    });
                                });
                        });
                    });
            });

        // Bottom status bar.
        egui::Frame::new()
            .fill(BG_BAR)
            .stroke(egui::Stroke::new(1.0, BORDER))
            .inner_margin(egui::Margin::symmetric(10, 3))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(12.0, 0.0);

                    ui.label(
                        egui::RichText::new(format!(
                            "Rust cdylib • ABI v{CAIRN_SCRIPT_ABI_VERSION}"
                        ))
                        .color(ACCENT)
                        .size(11.0),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{line_count} lines • {} bytes",
                            state.source.len()
                        ))
                        .color(MUTED)
                        .size(11.0),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let status = if let Some(msg) = state.status_message.as_deref() {
                            egui::RichText::new(msg).color(GREEN_OK).size(11.0)
                        } else if state.dirty {
                            egui::RichText::new("Modified")
                                .color(AMBER_DIRTY)
                                .size(11.0)
                        } else {
                            egui::RichText::new("Clean").color(MUTED).size(11.0)
                        };
                        ui.label(status);
                    });
                });
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_uses_current_abi_version() {
        let state = CodeEditorState::default();
        assert_eq!(state.template, ScriptTemplate::BasicTick);
        assert_eq!(state.filename, "basic_script.rs");
        assert!(!state.dirty);
        assert!(state.source.contains("CAIRN_SCRIPT_ABI_VERSION"));
        assert!(
            state
                .source
                .contains(&format!("v{CAIRN_SCRIPT_ABI_VERSION}"))
        );
    }

    #[test]
    fn all_templates_export_cairn_script_vtable_and_abi_version() {
        for &template in ScriptTemplate::ALL {
            let src = template.source();
            assert!(
                src.contains("CAIRN_SCRIPT_ABI_VERSION"),
                "template {:?} missing CAIRN_SCRIPT_ABI_VERSION",
                template
            );
            assert!(
                src.contains("pub extern \"C\" fn cairn_script_vtable() -> ScriptVTable"),
                "template {:?} missing cairn_script_vtable export",
                template
            );
            assert!(
                src.contains(&format!("v{CAIRN_SCRIPT_ABI_VERSION}")),
                "template {:?} missing ABI version tag",
                template
            );
        }
    }

    #[test]
    fn apply_template_switches_source_and_filename_and_clears_dirty() {
        let mut state = CodeEditorState::default();
        state.source.push_str("\n// user edit");
        state.dirty = true;

        state.apply_template(ScriptTemplate::LifecycleHooks);

        assert_eq!(state.template, ScriptTemplate::LifecycleHooks);
        assert_eq!(state.filename, "lifecycle_script.rs");
        assert_eq!(state.source, ScriptTemplate::LifecycleHooks.source());
        assert!(!state.dirty);
    }

    #[test]
    fn reset_template_restores_original_source_and_clears_dirty() {
        let mut state = CodeEditorState::new(ScriptTemplate::SpinOscillator);
        let original = state.source.clone();
        state.source = "fn broken() {}".to_string();
        state.dirty = true;

        state.reset_template();

        assert_eq!(state.source, original);
        assert_eq!(state.template, ScriptTemplate::SpinOscillator);
        assert!(!state.dirty);
    }

    #[test]
    fn line_count_handles_empty_single_and_trailing_newline() {
        let mut state = CodeEditorState::default();
        state.source.clear();
        assert_eq!(state.line_count(), 1);

        state.source = "one line".to_string();
        assert_eq!(state.line_count(), 1);

        state.source = "line 1\nline 2".to_string();
        assert_eq!(state.line_count(), 2);

        state.source = "line 1\nline 2\n".to_string();
        assert_eq!(state.line_count(), 3);
    }
}
