//! Unreal-style Landscape Editor panel with live grayscale heightfield preview and direct brush sculpting.

use cairn_procedural::Landscape;
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

// Cairn Graphite Dark Theme palette accents (matching cairn-editor)
const BG_PANEL: Color32 = Color32::from_rgb(28, 32, 41); // #1C2029
const BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const BG_WIDGET: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80); // #384050
const BLUE: Color32 = Color32::from_rgb(36, 98, 168); // #2462A8
const BLUE_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const TEXT_MUTED: Color32 = Color32::from_rgb(142, 152, 170);

/// Maximum cell resolution rendered directly in the heightfield preview painter loop.
const MAX_PREVIEW_RES: usize = 64;

/// Sculpting brush mode for the Landscape Editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrushMode {
    #[default]
    Raise,
    Lower,
    Smooth,
    Flatten,
}

impl BrushMode {
    /// All brush modes in toolbar display order.
    pub const ALL: [BrushMode; 4] = [
        BrushMode::Raise,
        BrushMode::Lower,
        BrushMode::Smooth,
        BrushMode::Flatten,
    ];

    /// Short display label for buttons and status readouts.
    pub fn label(self) -> &'static str {
        match self {
            BrushMode::Raise => "Raise",
            BrushMode::Lower => "Lower",
            BrushMode::Smooth => "Smooth",
            BrushMode::Flatten => "Flatten",
        }
    }

    /// Concise tooltip describing the brush behavior.
    pub fn tooltip(self) -> &'static str {
        match self {
            BrushMode::Raise => "Raise terrain height within the brush radius.",
            BrushMode::Lower => "Lower terrain height within the brush radius.",
            BrushMode::Smooth => "Blend neighboring height samples toward their local average.",
            BrushMode::Flatten => "Pull terrain toward the target elevation.",
        }
    }

    fn accent(self) -> Color32 {
        match self {
            BrushMode::Raise => Color32::from_rgb(76, 158, 245),
            BrushMode::Lower => Color32::from_rgb(235, 118, 92),
            BrushMode::Smooth => Color32::from_rgb(92, 198, 168),
            BrushMode::Flatten => Color32::from_rgb(235, 194, 88),
        }
    }
}

/// Persistent UI and brush state for the Landscape Editor panel.
#[derive(Debug, Clone)]
pub struct LandscapeEditorState {
    pub radius: f32,
    pub strength: f32,
    pub mode: BrushMode,
    pub flatten_target: f32,
    pub auto_flatten_sample: bool,
    pub show_grid: bool,
    pub hovered_uv: Option<(f32, f32)>,
}

impl Default for LandscapeEditorState {
    fn default() -> Self {
        Self {
            radius: 4.0,
            strength: 0.35,
            mode: BrushMode::Raise,
            flatten_target: 0.0,
            auto_flatten_sample: true,
            show_grid: false,
            hovered_uv: None,
        }
    }
}

/// Computes `(min, max)` elevation across the landscape heightfield.
pub fn height_range(landscape: &Landscape) -> (f32, f32) {
    let mut min_h = f32::INFINITY;
    let mut max_h = f32::NEG_INFINITY;
    for &h in &landscape.heights {
        if h < min_h {
            min_h = h;
        }
        if h > max_h {
            max_h = h;
        }
    }
    if !min_h.is_finite() || !max_h.is_finite() {
        (0.0, 0.0)
    } else {
        (min_h, max_h)
    }
}

/// World-space extent `(world_width, world_depth)` covered by the heightfield grid.
pub fn world_extent(landscape: &Landscape) -> (f32, f32) {
    let w = (landscape.width.saturating_sub(1)) as f32 * landscape.cell_size;
    let d = (landscape.depth.saturating_sub(1)) as f32 * landscape.cell_size;
    (w.max(landscape.cell_size), d.max(landscape.cell_size))
}

/// Smoothstep radial falloff in `[0.0, 1.0]` for distance `dist` inside `radius`.
fn brush_falloff(dist: f32, radius: f32) -> f32 {
    let r = radius.max(0.05);
    if dist >= r {
        return 0.0;
    }
    let t = 1.0 - dist / r;
    t * t * (3.0 - 2.0 * t)
}

/// Applies the active sculpting brush at world-space coordinates `(world_x, world_z)`.
pub fn apply_brush(
    landscape: &mut Landscape,
    state: &LandscapeEditorState,
    world_x: f32,
    world_z: f32,
) {
    let radius = state.radius.max(0.05);
    let strength = state.strength.clamp(0.0, 10.0);
    if strength <= 0.0 {
        return;
    }

    match state.mode {
        BrushMode::Raise => {
            landscape.sculpt_brush(world_x, world_z, radius, strength);
        }
        BrushMode::Lower => {
            landscape.sculpt_brush(world_x, world_z, radius, -strength);
        }
        BrushMode::Smooth => {
            let alpha = strength.clamp(0.0, 1.0);
            let snapshot = landscape.heights.clone();
            let w = landscape.width;
            let d = landscape.depth;
            let cs = landscape.cell_size;
            for z in 0..d {
                for x in 0..w {
                    let wx = x as f32 * cs;
                    let wz = z as f32 * cs;
                    let dist = ((wx - world_x).powi(2) + (wz - world_z).powi(2)).sqrt();
                    let falloff = brush_falloff(dist, radius);
                    if falloff <= 0.0 {
                        continue;
                    }
                    let mut sum = 0.0_f32;
                    let mut count = 0_u32;
                    let z0 = z.saturating_sub(1);
                    let z1 = (z + 1).min(d - 1);
                    let x0 = x.saturating_sub(1);
                    let x1 = (x + 1).min(w - 1);
                    for nz in z0..=z1 {
                        for nx in x0..=x1 {
                            sum += snapshot[nz * w + nx];
                            count += 1;
                        }
                    }
                    let avg = sum / count.max(1) as f32;
                    let idx = z * w + x;
                    let current = snapshot[idx];
                    landscape.heights[idx] = current + (avg - current) * (falloff * alpha);
                }
            }
        }
        BrushMode::Flatten => {
            let alpha = strength.clamp(0.0, 1.0);
            let target = state.flatten_target;
            let w = landscape.width;
            let d = landscape.depth;
            let cs = landscape.cell_size;
            for z in 0..d {
                for x in 0..w {
                    let wx = x as f32 * cs;
                    let wz = z as f32 * cs;
                    let dist = ((wx - world_x).powi(2) + (wz - world_z).powi(2)).sqrt();
                    let falloff = brush_falloff(dist, radius);
                    if falloff <= 0.0 {
                        continue;
                    }
                    let idx = z * w + x;
                    let current = landscape.heights[idx];
                    landscape.heights[idx] = current + (target - current) * (falloff * alpha);
                }
            }
        }
    }
}

/// Applies a single global smoothing pass across the entire landscape.
pub fn smooth_all(landscape: &mut Landscape, factor: f32) {
    let alpha = factor.clamp(0.0, 1.0);
    let snapshot = landscape.heights.clone();
    let w = landscape.width;
    let d = landscape.depth;
    for z in 0..d {
        for x in 0..w {
            let mut sum = 0.0_f32;
            let mut count = 0_u32;
            let z0 = z.saturating_sub(1);
            let z1 = (z + 1).min(d - 1);
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(w - 1);
            for nz in z0..=z1 {
                for nx in x0..=x1 {
                    sum += snapshot[nz * w + nx];
                    count += 1;
                }
            }
            let avg = sum / count.max(1) as f32;
            let idx = z * w + x;
            let current = snapshot[idx];
            landscape.heights[idx] = current + (avg - current) * alpha;
        }
    }
}

/// Maps normalized preview coordinates `(u, v)` in `[0, 1]^2` to landscape world `(x, z)`.
fn uv_to_world(landscape: &Landscape, u: f32, v: f32) -> (f32, f32) {
    let (ww, wd) = world_extent(landscape);
    (u.clamp(0.0, 1.0) * ww, v.clamp(0.0, 1.0) * wd)
}

/// Maps a height value into a grayscale luminance byte using `[min_h, max_h]`.
fn height_to_gray(height: f32, min_h: f32, max_h: f32) -> u8 {
    let span = max_h - min_h;
    if span <= 1e-5 {
        return 128;
    }
    let norm = ((height - min_h) / span).clamp(0.0, 1.0);
    (norm * 255.0).round() as u8
}

/// Renders the Unreal-style Landscape Editor panel with live grayscale heightfield preview
/// and direct click/drag sculpting.
pub fn show_landscape_editor(
    ui: &mut Ui,
    state: &mut LandscapeEditorState,
    landscape: &mut Landscape,
) {
    let (min_h, max_h) = height_range(landscape);
    let (world_w, world_d) = world_extent(landscape);
    let max_radius = (world_w.max(world_d) * 0.75).max(1.0);

    ui.vertical(|ui| {
        // Header bar
        ui.horizontal(|ui| {
            ui.label(RichText::new("LANDSCAPE").strong().color(Color32::WHITE));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{}×{}  ({:.1}m cell)",
                        landscape.width, landscape.depth, landscape.cell_size
                    ))
                    .small()
                    .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(4.0);

        // Brush mode selector strip
        egui::Frame::new()
            .fill(BG_PANEL)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.label(RichText::new("Sculpt Brush").small().color(TEXT_MUTED));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for mode in BrushMode::ALL {
                        let selected = state.mode == mode;
                        let fill = if selected { BLUE } else { BG_WIDGET };
                        let stroke = if selected {
                            Stroke::new(1.0, mode.accent())
                        } else {
                            Stroke::new(1.0, SUB_BORDER)
                        };
                        let text_col = if selected {
                            Color32::WHITE
                        } else {
                            Color32::from_rgb(208, 214, 224)
                        };
                        let btn = egui::Button::new(RichText::new(mode.label()).color(text_col))
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(3));
                        if ui.add(btn).on_hover_text(mode.tooltip()).clicked() {
                            state.mode = mode;
                        }
                    }
                });
            });

        ui.add_space(6.0);

        // Brush parameters card
        egui::Frame::new()
            .fill(BG_PANEL)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.label(RichText::new("Tool Settings").small().color(TEXT_MUTED));
                ui.add_space(4.0);

                egui::Grid::new("landscape_brush_settings_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Radius");
                        ui.add(
                            egui::Slider::new(&mut state.radius, 0.2..=max_radius)
                                .suffix(" m")
                                .fixed_decimals(1),
                        );
                        ui.end_row();

                        ui.label("Strength");
                        ui.add(
                            egui::Slider::new(&mut state.strength, 0.01..=2.0).fixed_decimals(2),
                        );
                        ui.end_row();

                        if state.mode == BrushMode::Flatten {
                            ui.label("Target Height");
                            ui.add(
                                egui::DragValue::new(&mut state.flatten_target)
                                    .speed(0.1)
                                    .suffix(" m"),
                            );
                            ui.end_row();
                        }
                    });

                if state.mode == BrushMode::Flatten {
                    ui.add_space(2.0);
                    ui.checkbox(
                        &mut state.auto_flatten_sample,
                        "Sample target height on click",
                    );
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.show_grid, "Grid Overlay");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Zero All").clicked() {
                            landscape.heights.fill(0.0);
                        }
                        if ui.button("Smooth All").clicked() {
                            smooth_all(landscape, 0.5);
                        }
                    });
                });
            });

        ui.add_space(6.0);

        // Live grayscale heightfield preview painted via egui::Painter
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Heightfield Preview (Click / Drag to Sculpt)")
                    .small()
                    .color(TEXT_MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{min_h:.2}..{max_h:.2} m"))
                        .small()
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(3.0);

        let avail_w = ui.available_width().max(120.0);
        let aspect = (world_w / world_d).clamp(0.4, 2.5);
        let preview_w = avail_w.min(360.0);
        let preview_h = (preview_w / aspect).clamp(120.0, 320.0);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(preview_w, preview_h), Sense::click_and_drag());

        // Handle pointer hover and click/drag sculpting
        if let Some(pointer_pos) = response.hover_pos() {
            let u = ((pointer_pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = ((pointer_pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            state.hovered_uv = Some((u, v));
        } else {
            state.hovered_uv = None;
        }

        if (response.clicked() || response.dragged())
            && let Some(pointer_pos) = response.interact_pointer_pos()
        {
            let u = ((pointer_pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = ((pointer_pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            let (wx, wz) = uv_to_world(landscape, u, v);
            if state.mode == BrushMode::Flatten
                && state.auto_flatten_sample
                && (response.drag_started() || response.clicked())
            {
                state.flatten_target = landscape.sample_height(wx, wz);
            }
            apply_brush(landscape, state, wx, wz);
        }

        // Recompute range after potential sculpting so the preview updates immediately
        let (cur_min, cur_max) = height_range(landscape);
        let painter = ui.painter_at(rect);

        // Background
        painter.rect_filled(rect, CornerRadius::same(2), BG_INPUT);

        // Grayscale heightfield cells
        let cols = landscape.width.clamp(1, MAX_PREVIEW_RES);
        let rows = landscape.depth.clamp(1, MAX_PREVIEW_RES);
        let cell_w = rect.width() / cols as f32;
        let cell_h = rect.height() / rows as f32;

        for rz in 0..rows {
            let v = if rows > 1 {
                (rz as f32 + 0.5) / rows as f32
            } else {
                0.5
            };
            let wz = v * world_d;
            let y0 = rect.top() + rz as f32 * cell_h;
            let y1 = y0 + cell_h + 0.5;
            for cx in 0..cols {
                let u = if cols > 1 {
                    (cx as f32 + 0.5) / cols as f32
                } else {
                    0.5
                };
                let wx = u * world_w;
                let h = landscape.sample_height(wx, wz);
                let g = height_to_gray(h, cur_min, cur_max);
                let x0 = rect.left() + cx as f32 * cell_w;
                let x1 = x0 + cell_w + 0.5;
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)),
                    CornerRadius::ZERO,
                    Color32::from_gray(g),
                );
            }
        }

        // Optional grid overlay
        if state.show_grid {
            let grid_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 140, 170, 55));
            let steps = 8usize;
            for i in 1..steps {
                let t = i as f32 / steps as f32;
                let x = rect.left() + rect.width() * t;
                let y = rect.top() + rect.height() * t;
                painter.line_segment(
                    [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                    grid_stroke,
                );
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    grid_stroke,
                );
            }
        }

        // Brush radius cursor overlay when hovering over the preview
        if let Some((u, v)) = state.hovered_uv {
            let center = Pos2::new(
                rect.left() + u * rect.width(),
                rect.top() + v * rect.height(),
            );
            let r_px = (state.radius / world_w) * rect.width();
            let accent = state.mode.accent();
            painter.circle_stroke(center, r_px.max(2.0), Stroke::new(1.5, accent));
            painter.circle_filled(center, 2.0, accent);
        }

        // Frame border
        let border_color = if response.hovered() || response.dragged() {
            BLUE_BRIGHT
        } else {
            SUB_BORDER
        };
        painter.rect_stroke(
            rect,
            CornerRadius::same(2),
            Stroke::new(1.0, border_color),
            StrokeKind::Inside,
        );

        ui.add_space(4.0);

        // Footer coordinate/elevation readout
        if let Some((u, v)) = state.hovered_uv {
            let (wx, wz) = uv_to_world(landscape, u, v);
            let elev = landscape.sample_height(wx, wz);
            ui.label(
                RichText::new(format!(
                    "Cursor: ({wx:.1}, {wz:.1}) m   Height: {elev:.2} m   Mode: {}",
                    state.mode.label()
                ))
                .small()
                .color(TEXT_MUTED),
            );
        } else {
            ui.label(
                RichText::new(format!(
                    "Bounds: {world_w:.1}×{world_d:.1} m   Span: {:.2} m   Mode: {}",
                    (cur_max - cur_min).max(0.0),
                    state.mode.label()
                ))
                .small()
                .color(TEXT_MUTED),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_mode_defaults_and_labels() {
        assert_eq!(BrushMode::default(), BrushMode::Raise);
        assert_eq!(BrushMode::ALL.len(), 4);
        assert_eq!(BrushMode::Raise.label(), "Raise");
        assert_eq!(BrushMode::Lower.label(), "Lower");
        assert_eq!(BrushMode::Smooth.label(), "Smooth");
        assert_eq!(BrushMode::Flatten.label(), "Flatten");
    }

    #[test]
    fn apply_brush_raise_and_lower_modify_center_height() {
        let mut landscape = Landscape::new(11, 11, 1.0);
        let mut state = LandscapeEditorState {
            radius: 3.0,
            strength: 1.0,
            mode: BrushMode::Raise,
            ..Default::default()
        };

        apply_brush(&mut landscape, &state, 5.0, 5.0);
        let raised = landscape.height_at_grid(5, 5);
        assert!((raised - 1.0).abs() < 1e-4, "expected ~1.0, got {raised}");
        assert_eq!(landscape.height_at_grid(0, 0), 0.0);

        state.mode = BrushMode::Lower;
        state.strength = 0.4;
        apply_brush(&mut landscape, &state, 5.0, 5.0);
        let lowered = landscape.height_at_grid(5, 5);
        assert!((lowered - 0.6).abs() < 1e-4, "expected ~0.6, got {lowered}");
    }

    #[test]
    fn apply_brush_smooth_reduces_spike() {
        let mut landscape = Landscape::new(9, 9, 1.0);
        landscape.set_height(4, 4, 10.0);

        let state = LandscapeEditorState {
            radius: 2.5,
            strength: 1.0,
            mode: BrushMode::Smooth,
            ..Default::default()
        };

        apply_brush(&mut landscape, &state, 4.0, 4.0);
        let peak_after = landscape.height_at_grid(4, 4);
        let neighbor_after = landscape.height_at_grid(4, 3);
        assert!(peak_after < 10.0, "peak should decrease after smoothing");
        assert!(
            neighbor_after > 0.0,
            "neighbor should rise toward the smoothed peak"
        );
    }

    #[test]
    fn apply_brush_flatten_moves_heights_toward_target() {
        let mut landscape = Landscape::new(9, 9, 1.0);
        landscape.heights.fill(5.0);

        let state = LandscapeEditorState {
            radius: 3.0,
            strength: 1.0,
            mode: BrushMode::Flatten,
            flatten_target: 2.0,
            ..Default::default()
        };

        apply_brush(&mut landscape, &state, 4.0, 4.0);
        assert!((landscape.height_at_grid(4, 4) - 2.0).abs() < 1e-4);
        assert!((landscape.height_at_grid(0, 0) - 5.0).abs() < 1e-4);
    }

    #[test]
    fn height_to_gray_handles_flat_and_ranged_terrains() {
        assert_eq!(height_to_gray(0.0, 0.0, 0.0), 128);
        assert_eq!(height_to_gray(0.0, 0.0, 10.0), 0);
        assert_eq!(height_to_gray(5.0, 0.0, 10.0), 128);
        assert_eq!(height_to_gray(10.0, 0.0, 10.0), 255);
    }

    #[test]
    fn show_landscape_editor_runs_in_headless_egui_context() {
        let ctx = egui::Context::default();
        let mut state = LandscapeEditorState::default();
        let mut landscape = Landscape::new(8, 8, 1.0);
        landscape.sculpt_brush(3.5, 3.5, 2.5, 1.5);

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show_landscape_editor(ui, &mut state, &mut landscape);
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
    }
}
