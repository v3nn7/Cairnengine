//! Godot/Unity-style Project & Editor Settings panel for the Cairn editor.
//!
//! Provides persistent configuration (`EditorSettings`) with `serde` defaults
//! covering transform snapping, viewport rendering, auto-save cadence, and UI
//! scaling. Styled with Cairn's Graphite Dark slate palette.

use egui::{
    Align, Color32, CornerRadius, DragValue, Frame, Grid, Layout, Margin, RichText, ScrollArea,
    Slider, Stroke, Ui,
};

// Cairn Graphite Dark Theme palette (matches `cairn-editor/src/main.rs`).
const C_CARD_BG: Color32 = Color32::from_rgb(33, 38, 48); // #212630
const C_BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const C_BG_WIDGET: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const C_BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const C_SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80); // #384050
const C_BLUE: Color32 = Color32::from_rgb(36, 98, 168); // #2462A8
const C_BLUE_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const C_TEXT: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const C_MUTED: Color32 = Color32::from_rgb(138, 148, 166); // #8A94A6
const C_GREEN_OK: Color32 = Color32::from_rgb(52, 211, 153);
const C_GREEN_BG: Color32 = Color32::from_rgb(20, 48, 41);
const C_GREEN_BORDER: Color32 = Color32::from_rgb(42, 112, 87);
const C_AMBER: Color32 = Color32::from_rgb(245, 184, 76);

/// Valid bounds for [`EditorSettings`] fields.
pub const MIN_MOVE_SNAP: f32 = 0.01;
pub const MAX_MOVE_SNAP: f32 = 100.0;
pub const MIN_ROTATE_SNAP_DEG: f32 = 1.0;
pub const MAX_ROTATE_SNAP_DEG: f32 = 180.0;
pub const MIN_SCALE_SNAP: f32 = 0.01;
pub const MAX_SCALE_SNAP: f32 = 10.0;
pub const MAX_AUTO_SAVE_SECS: u32 = 3600;
pub const MIN_FONT_SCALE: f32 = 0.75;
pub const MAX_FONT_SCALE: f32 = 2.0;

const MOVE_SNAP_PRESETS: &[f32] = &[0.1, 0.25, 0.5, 1.0];
const ROTATE_SNAP_PRESETS: &[f32] = &[5.0, 15.0, 45.0, 90.0];
const SCALE_SNAP_PRESETS: &[f32] = &[0.05, 0.1, 0.25, 0.5];
const AUTO_SAVE_PRESETS: &[u32] = &[0, 60, 300, 600];

/// Serializable editor and project-level preferences.
///
/// Annotated with `#[serde(default)]` so missing fields in older settings
/// files seamlessly fall back to [`Default`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Grid snap increment for translation in world units (meters).
    pub move_snap: f32,
    /// Angle snap increment for rotation in degrees.
    pub rotate_snap_deg: f32,
    /// Multiplier snap increment for scaling.
    pub scale_snap: f32,
    /// Enable vertical sync for viewport presentation.
    pub vsync: bool,
    /// Interval between automatic saves in seconds (`0` disables auto-save).
    pub auto_save_secs: u32,
    /// Show the world reference grid in the viewport.
    pub show_grid: bool,
    /// UI font scale factor (`1.0` = 100%).
    pub font_scale: f32,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            move_snap: 0.25,
            rotate_snap_deg: 15.0,
            scale_snap: 0.1,
            vsync: true,
            auto_save_secs: 300,
            show_grid: true,
            font_scale: 1.0,
        }
    }
}

impl EditorSettings {
    /// Create a new settings struct populated with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when automatic saving is enabled (`auto_save_secs > 0`).
    pub fn auto_save_enabled(&self) -> bool {
        self.auto_save_secs > 0
    }

    /// Returns `true` if any field differs from [`Default`].
    pub fn is_modified_from_default(&self) -> bool {
        *self != Self::default()
    }

    /// Restore all fields to [`Default`].
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }

    /// Clamp numeric values into valid ranges and replace non-finite floats
    /// with their default values.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.move_snap = sanitize_f32(
            self.move_snap,
            MIN_MOVE_SNAP,
            MAX_MOVE_SNAP,
            defaults.move_snap,
        );
        self.rotate_snap_deg = sanitize_f32(
            self.rotate_snap_deg,
            MIN_ROTATE_SNAP_DEG,
            MAX_ROTATE_SNAP_DEG,
            defaults.rotate_snap_deg,
        );
        self.scale_snap = sanitize_f32(
            self.scale_snap,
            MIN_SCALE_SNAP,
            MAX_SCALE_SNAP,
            defaults.scale_snap,
        );
        self.auto_save_secs = self.auto_save_secs.min(MAX_AUTO_SAVE_SECS);
        self.font_scale = sanitize_f32(
            self.font_scale,
            MIN_FONT_SCALE,
            MAX_FONT_SCALE,
            defaults.font_scale,
        );
    }

    /// Return a sanitized copy of these settings.
    pub fn clamped(mut self) -> Self {
        self.sanitize();
        self
    }
}

fn sanitize_f32(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

/// Format an auto-save interval in seconds as a compact human-readable label.
pub fn format_auto_save_interval(secs: u32) -> String {
    if secs == 0 {
        "Disabled".to_owned()
    } else if secs < 60 {
        format!("{secs}s")
    } else if secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

/// Render a Godot/Unity-style Project & Editor Settings panel.
///
/// Returns `true` if any field in `settings` was modified during this frame.
pub fn show_settings_panel(ui: &mut Ui, settings: &mut EditorSettings) -> bool {
    let mut changed = false;

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;

        // Top header bar.
        Frame::new()
            .fill(C_BG_INPUT)
            .stroke(Stroke::new(1.0, C_BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Project & Editor Settings")
                            .size(13.0)
                            .strong()
                            .color(C_TEXT),
                    );

                    let modified = settings.is_modified_from_default();
                    draw_status_pill(ui, if modified { "Modified" } else { "Default" }, modified);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let reset_btn = egui::Button::new(
                            RichText::new("Reset Defaults")
                                .size(11.0)
                                .color(if modified { C_TEXT } else { C_MUTED }),
                        )
                        .fill(if modified { C_BG_WIDGET } else { C_BG_INPUT })
                        .stroke(Stroke::new(
                            1.0,
                            if modified { C_SUB_BORDER } else { C_BORDER },
                        ))
                        .corner_radius(CornerRadius::same(3));

                        if ui.add_enabled(modified, reset_btn).clicked() {
                            settings.reset_defaults();
                            changed = true;
                        }
                    });
                });
            });

        // Scrollable settings sections.
        ScrollArea::vertical()
            .id_salt("cairn_settings_panel_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                // 1. Snapping & Transform
                draw_section_card(ui, "SNAPPING & TRANSFORM", "settings_grid_snap", |ui| {
                    ui.label(setting_label("Move Snap"));
                    ui.horizontal(|ui| {
                        changed_or(
                            &mut changed,
                            ui.add(
                                DragValue::new(&mut settings.move_snap)
                                    .range(MIN_MOVE_SNAP..=MAX_MOVE_SNAP)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            )
                            .changed(),
                        );
                        for &preset in MOVE_SNAP_PRESETS {
                            let active = (settings.move_snap - preset).abs() < 0.001;
                            if preset_chip(ui, &format!("{preset}"), active).clicked() && !active {
                                settings.move_snap = preset;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label(setting_label("Rotate Snap"));
                    ui.horizontal(|ui| {
                        changed_or(
                            &mut changed,
                            ui.add(
                                DragValue::new(&mut settings.rotate_snap_deg)
                                    .range(MIN_ROTATE_SNAP_DEG..=MAX_ROTATE_SNAP_DEG)
                                    .speed(0.5)
                                    .fixed_decimals(1)
                                    .suffix("°"),
                            )
                            .changed(),
                        );
                        for &preset in ROTATE_SNAP_PRESETS {
                            let active = (settings.rotate_snap_deg - preset).abs() < 0.01;
                            if preset_chip(ui, &format!("{preset:.0}°"), active).clicked()
                                && !active
                            {
                                settings.rotate_snap_deg = preset;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();

                    ui.label(setting_label("Scale Snap"));
                    ui.horizontal(|ui| {
                        changed_or(
                            &mut changed,
                            ui.add(
                                DragValue::new(&mut settings.scale_snap)
                                    .range(MIN_SCALE_SNAP..=MAX_SCALE_SNAP)
                                    .speed(0.02)
                                    .fixed_decimals(2)
                                    .suffix("×"),
                            )
                            .changed(),
                        );
                        for &preset in SCALE_SNAP_PRESETS {
                            let active = (settings.scale_snap - preset).abs() < 0.001;
                            if preset_chip(ui, &format!("{preset}"), active).clicked() && !active {
                                settings.scale_snap = preset;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                });

                // 2. Viewport & Rendering
                draw_section_card(ui, "VIEWPORT & RENDERING", "settings_grid_viewport", |ui| {
                    ui.label(setting_label("VSync"));
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(&mut settings.vsync, RichText::new("Enabled").color(C_TEXT))
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(
                            RichText::new("Sync presentation to monitor refresh rate")
                                .size(10.5)
                                .color(C_MUTED),
                        );
                    });
                    ui.end_row();

                    ui.label(setting_label("Show Grid"));
                    ui.horizontal(|ui| {
                        if ui
                            .checkbox(
                                &mut settings.show_grid,
                                RichText::new("Visible").color(C_TEXT),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(
                            RichText::new("Draw reference ground grid in 3D viewport")
                                .size(10.5)
                                .color(C_MUTED),
                        );
                    });
                    ui.end_row();
                });

                // 3. Workflow & Auto-Save
                draw_section_card(ui, "WORKFLOW & AUTO-SAVE", "settings_grid_workflow", |ui| {
                    ui.label(setting_label("Auto-Save Interval"));
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                DragValue::new(&mut settings.auto_save_secs)
                                    .range(0..=MAX_AUTO_SAVE_SECS)
                                    .speed(5.0)
                                    .suffix(" s"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        let label_color = if settings.auto_save_enabled() {
                            C_GREEN_OK
                        } else {
                            C_AMBER
                        };
                        ui.label(
                            RichText::new(format_auto_save_interval(settings.auto_save_secs))
                                .size(11.0)
                                .monospace()
                                .color(label_color),
                        );
                    });
                    ui.end_row();

                    ui.label(RichText::new("Quick Presets").size(11.0).color(C_MUTED));
                    ui.horizontal(|ui| {
                        for &preset in AUTO_SAVE_PRESETS {
                            let active = settings.auto_save_secs == preset;
                            let text = if preset == 0 {
                                "Off".to_owned()
                            } else {
                                format!("{preset}s")
                            };
                            if preset_chip(ui, &text, active).clicked() && !active {
                                settings.auto_save_secs = preset;
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                });

                // 4. Interface
                draw_section_card(ui, "INTERFACE", "settings_grid_interface", |ui| {
                    ui.label(setting_label("Font Scale"));
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                Slider::new(
                                    &mut settings.font_scale,
                                    MIN_FONT_SCALE..=MAX_FONT_SCALE,
                                )
                                .step_by(0.05)
                                .show_value(false),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.label(
                            RichText::new(format!("{:.0}%", settings.font_scale * 100.0))
                                .size(11.0)
                                .monospace()
                                .color(C_BLUE_BRIGHT),
                        );
                        let is_default_scale = (settings.font_scale - 1.0).abs() < 0.001;
                        if preset_chip(ui, "100%", is_default_scale).clicked() && !is_default_scale
                        {
                            settings.font_scale = 1.0;
                            changed = true;
                        }
                    });
                    ui.end_row();
                });
            });
    });

    if changed {
        settings.sanitize();
    }

    changed
}

fn changed_or(acc: &mut bool, value: bool) {
    if value {
        *acc = true;
    }
}

fn setting_label(text: &str) -> RichText {
    RichText::new(text).size(11.5).color(C_TEXT)
}

fn draw_status_pill(ui: &mut Ui, text: &str, modified: bool) {
    let (bg, border, fg) = if modified {
        (C_BG_WIDGET, C_AMBER, C_AMBER)
    } else {
        (C_GREEN_BG, C_GREEN_BORDER, C_GREEN_OK)
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(fg));
        });
}

fn preset_chip(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let (fill, border, text_color) = if active {
        (C_BLUE, C_BLUE_BRIGHT, C_TEXT)
    } else {
        (C_BG_WIDGET, C_SUB_BORDER, C_MUTED)
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(10.5).color(text_color))
            .fill(fill)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(3))
            .min_size(egui::vec2(34.0, 20.0)),
    )
}

fn draw_section_card(ui: &mut Ui, title: &str, grid_id: &str, add_rows: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(C_CARD_BG)
        .stroke(Stroke::new(1.0, C_BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(10.5).strong().color(C_MUTED));
            ui.add_space(4.0);
            Grid::new(grid_id)
                .num_columns(2)
                .spacing([14.0, 8.0])
                .min_col_width(120.0)
                .show(ui, |ui| {
                    add_rows(ui);
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values_are_valid() {
        let s = EditorSettings::default();
        assert_eq!(s.move_snap, 0.25);
        assert_eq!(s.rotate_snap_deg, 15.0);
        assert_eq!(s.scale_snap, 0.1);
        assert!(s.vsync);
        assert_eq!(s.auto_save_secs, 300);
        assert!(s.show_grid);
        assert_eq!(s.font_scale, 1.0);
        assert!(s.auto_save_enabled());
        assert!(!s.is_modified_from_default());
    }

    #[test]
    fn sanitize_clamps_and_replaces_non_finite_values() {
        let mut s = EditorSettings {
            move_snap: -5.0,
            rotate_snap_deg: f32::NAN,
            scale_snap: 999.0,
            vsync: false,
            auto_save_secs: 99_999,
            show_grid: false,
            font_scale: f32::INFINITY,
        };
        s.sanitize();
        assert_eq!(s.move_snap, MIN_MOVE_SNAP);
        assert_eq!(s.rotate_snap_deg, EditorSettings::default().rotate_snap_deg);
        assert_eq!(s.scale_snap, MAX_SCALE_SNAP);
        assert_eq!(s.auto_save_secs, MAX_AUTO_SAVE_SECS);
        assert_eq!(s.font_scale, EditorSettings::default().font_scale);
        assert!(!s.vsync);
        assert!(!s.show_grid);
    }

    #[test]
    fn reset_defaults_restores_all_fields() {
        let mut s = EditorSettings {
            move_snap: 1.0,
            rotate_snap_deg: 45.0,
            scale_snap: 0.5,
            vsync: false,
            auto_save_secs: 0,
            show_grid: false,
            font_scale: 1.5,
        };
        assert!(s.is_modified_from_default());
        assert!(!s.auto_save_enabled());
        s.reset_defaults();
        assert_eq!(s, EditorSettings::default());
    }

    #[test]
    fn format_auto_save_interval_formats_human_readable() {
        assert_eq!(format_auto_save_interval(0), "Disabled");
        assert_eq!(format_auto_save_interval(45), "45s");
        assert_eq!(format_auto_save_interval(60), "1m");
        assert_eq!(format_auto_save_interval(300), "5m");
        assert_eq!(format_auto_save_interval(95), "1m 35s");
    }

    #[test]
    fn show_settings_panel_renders_default_and_modified_states() {
        let ctx = egui::Context::default();
        let mut settings = EditorSettings::default();

        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let changed = show_settings_panel(ui, &mut settings);
                assert!(!changed);
            });
        });
        out.textures_delta.clear();

        settings.move_snap = 1.0;
        settings.vsync = false;
        settings.auto_save_secs = 0;
        settings.font_scale = 1.25;

        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let changed = show_settings_panel(ui, &mut settings);
                assert!(!changed);
            });
        });
        out.textures_delta.clear();
    }
}
