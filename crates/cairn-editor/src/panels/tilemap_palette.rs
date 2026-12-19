//! Godot/Unity-style Tilemap Palette panel with clickable colored tile swatches
//! and a paintable preview grid.

use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

// Cairn Graphite Dark Theme palette accents (matching cairn-editor)
const BG_PANEL: Color32 = Color32::from_rgb(28, 32, 41); // #1C2029
const BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const BG_WIDGET: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const CHECKER_A: Color32 = Color32::from_rgb(24, 28, 36);
const CHECKER_B: Color32 = Color32::from_rgb(32, 37, 47);
const BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80); // #384050
const BLUE: Color32 = Color32::from_rgb(36, 98, 168); // #2462A8
const BLUE_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const TEXT_PRIMARY: Color32 = Color32::from_rgb(226, 232, 240);
const TEXT_MUTED: Color32 = Color32::from_rgb(142, 152, 170);

const MAX_BRUSH_SIZE: usize = 5;
const DEFAULT_GRID_WIDTH: usize = 16;
const DEFAULT_GRID_HEIGHT: usize = 12;

/// A single tile definition displayed as a clickable swatch in the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileEntry {
    pub id: u16,
    pub name: String,
    pub color: Color32,
}

impl TileEntry {
    /// Creates a new palette tile entry.
    pub fn new(id: u16, name: impl Into<String>, color: Color32) -> Self {
        Self {
            id,
            name: name.into(),
            color,
        }
    }
}

/// Persistent state for the Tilemap Palette panel.
#[derive(Debug, Clone)]
pub struct TilemapPaletteState {
    pub palette: Vec<TileEntry>,
    /// Active tile ID to paint; `None` represents the eraser tool.
    pub selected_tile: Option<u16>,
    /// Square brush width/height in grid cells (`1..=5`).
    pub brush_size: usize,
    pub grid_width: usize,
    pub grid_height: usize,
    /// Row-major cell contents (`y * grid_width + x`), storing tile IDs.
    pub grid_tiles: Vec<Option<u16>>,
    pub show_grid_lines: bool,
    pub hovered_cell: Option<(usize, usize)>,
}

impl Default for TilemapPaletteState {
    fn default() -> Self {
        Self::new(DEFAULT_GRID_WIDTH, DEFAULT_GRID_HEIGHT)
    }
}

impl TilemapPaletteState {
    /// Creates a tilemap palette state with the default swatch set and an empty grid.
    pub fn new(grid_width: usize, grid_height: usize) -> Self {
        let w = grid_width.max(1);
        let h = grid_height.max(1);
        Self {
            palette: default_palette(),
            selected_tile: Some(1),
            brush_size: 1,
            grid_width: w,
            grid_height: h,
            grid_tiles: vec![None; w * h],
            show_grid_lines: true,
            hovered_cell: None,
        }
    }

    /// Converts `(x, y)` grid coordinates to a flat index in `grid_tiles`.
    pub fn cell_index(&self, x: usize, y: usize) -> Option<usize> {
        if x < self.grid_width && y < self.grid_height {
            Some(y * self.grid_width + x)
        } else {
            None
        }
    }

    /// Returns the tile ID stored at `(x, y)`, if in bounds.
    pub fn get_tile(&self, x: usize, y: usize) -> Option<u16> {
        self.cell_index(x, y)
            .and_then(|idx| self.grid_tiles.get(idx).copied().flatten())
    }

    /// Sets the tile at `(x, y)`. Returns `true` if the coordinates were in bounds.
    pub fn set_tile(&mut self, x: usize, y: usize, tile: Option<u16>) -> bool {
        if let Some(idx) = self.cell_index(x, y)
            && idx < self.grid_tiles.len()
        {
            self.grid_tiles[idx] = tile;
            return true;
        }
        false
    }

    /// Computes the clamped `(x_range, y_range)` covered by the current brush centered on `(cx, cy)`.
    pub fn brush_bounds(
        &self,
        cx: usize,
        cy: usize,
    ) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let size = self.brush_size.clamp(1, MAX_BRUSH_SIZE);
        let half_lo = (size - 1) / 2;
        let half_hi = size - half_lo;

        let x0 = cx.saturating_sub(half_lo);
        let x1 = (cx + half_hi).min(self.grid_width);
        let y0 = cy.saturating_sub(half_lo);
        let y1 = (cy + half_hi).min(self.grid_height);
        (x0..x1, y0..y1)
    }

    /// Paints `tile` across the square brush footprint centered on `(cx, cy)`.
    pub fn paint_at(&mut self, cx: usize, cy: usize, tile: Option<u16>) {
        if cx >= self.grid_width || cy >= self.grid_height {
            return;
        }
        let (xs, ys) = self.brush_bounds(cx, cy);
        for y in ys {
            for x in xs.clone() {
                self.set_tile(x, y, tile);
            }
        }
    }

    /// Fills every cell in the grid with `tile`.
    pub fn fill_all(&mut self, tile: Option<u16>) {
        self.grid_tiles.fill(tile);
    }

    /// Clears every cell in the grid to empty (`None`).
    pub fn clear_grid(&mut self) {
        self.fill_all(None);
    }

    /// Looks up a palette entry by its tile ID.
    pub fn tile_entry(&self, id: u16) -> Option<&TileEntry> {
        self.palette.iter().find(|entry| entry.id == id)
    }

    /// Returns the currently selected palette entry, or `None` when erasing.
    pub fn selected_entry(&self) -> Option<&TileEntry> {
        self.selected_tile.and_then(|id| self.tile_entry(id))
    }

    /// Returns the number of non-empty cells currently painted on the grid.
    pub fn filled_cell_count(&self) -> usize {
        self.grid_tiles.iter().filter(|t| t.is_some()).count()
    }
}

fn default_palette() -> Vec<TileEntry> {
    vec![
        TileEntry::new(1, "Grass", Color32::from_rgb(84, 158, 76)),
        TileEntry::new(2, "Dirt", Color32::from_rgb(138, 96, 62)),
        TileEntry::new(3, "Stone", Color32::from_rgb(122, 128, 138)),
        TileEntry::new(4, "Water", Color32::from_rgb(56, 132, 204)),
        TileEntry::new(5, "Sand", Color32::from_rgb(218, 194, 122)),
        TileEntry::new(6, "Wood", Color32::from_rgb(164, 118, 72)),
        TileEntry::new(7, "Brick", Color32::from_rgb(168, 76, 68)),
        TileEntry::new(8, "Snow", Color32::from_rgb(220, 228, 238)),
    ]
}

fn pointer_to_cell(
    pos: Pos2,
    rect: Rect,
    grid_width: usize,
    grid_height: usize,
) -> Option<(usize, usize)> {
    if !rect.contains(pos) || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let u = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 0.999_999);
    let v = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 0.999_999);
    let cx = (u * grid_width as f32) as usize;
    let cy = (v * grid_height as f32) as usize;
    Some((cx.min(grid_width - 1), cy.min(grid_height - 1)))
}

/// Renders the Godot/Unity-style Tilemap Palette panel with clickable colored tile swatches
/// and a paintable preview grid.
pub fn show_tilemap_palette(ui: &mut Ui, state: &mut TilemapPaletteState) {
    ui.vertical(|ui| {
        // Header bar
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("TILEMAP PALETTE")
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{}×{}", state.grid_width, state.grid_height))
                        .small()
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(4.0);

        // Tool settings strip
        egui::Frame::new()
            .fill(BG_PANEL)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let erasing = state.selected_tile.is_none();
                    let erase_btn = egui::Button::new(RichText::new("Eraser").color(if erasing {
                        Color32::WHITE
                    } else {
                        TEXT_PRIMARY
                    }))
                    .fill(if erasing { BLUE } else { BG_WIDGET })
                    .stroke(Stroke::new(
                        1.0,
                        if erasing { BLUE_BRIGHT } else { SUB_BORDER },
                    ))
                    .corner_radius(CornerRadius::same(3));
                    if ui
                        .add(erase_btn)
                        .on_hover_text("Erase painted tiles (or right-click on grid)")
                        .clicked()
                    {
                        state.selected_tile = None;
                    }

                    ui.separator();
                    ui.label(RichText::new("Brush").small().color(TEXT_MUTED));
                    ui.add(
                        egui::Slider::new(&mut state.brush_size, 1..=MAX_BRUSH_SIZE)
                            .suffix("×")
                            .clamping(egui::SliderClamping::Always),
                    );
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.show_grid_lines, "Grid");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Clear")
                            .on_hover_text("Erase all tiles")
                            .clicked()
                        {
                            state.clear_grid();
                        }
                        if ui
                            .button("Fill")
                            .on_hover_text("Fill the entire grid with the active tile")
                            .clicked()
                        {
                            let tile = state.selected_tile;
                            state.fill_all(tile);
                        }
                    });
                });
            });

        ui.add_space(6.0);

        // Clickable colored tile swatches
        egui::Frame::new()
            .fill(BG_PANEL)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Swatches").small().color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let active_label = match state.selected_entry() {
                            Some(entry) => format!("{} (#{})", entry.name, entry.id),
                            None => "Eraser".to_owned(),
                        };
                        ui.label(RichText::new(active_label).small().color(BLUE_BRIGHT));
                    });
                });
                ui.add_space(4.0);

                let mut clicked_id: Option<u16> = None;
                let swatch_size = Vec2::splat(30.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                    for entry in &state.palette {
                        let is_selected = state.selected_tile == Some(entry.id);
                        let (rect, response) = ui.allocate_exact_size(swatch_size, Sense::click());
                        let painter = ui.painter_at(rect);

                        painter.rect_filled(rect, CornerRadius::same(4), entry.color);

                        // Subtle top highlight for depth
                        let highlight =
                            Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + 5.0));
                        painter.rect_filled(
                            highlight,
                            CornerRadius::same(4),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                        );

                        let border = if is_selected {
                            Stroke::new(2.0, BLUE_BRIGHT)
                        } else if response.hovered() {
                            Stroke::new(1.5, TEXT_PRIMARY)
                        } else {
                            Stroke::new(1.0, SUB_BORDER)
                        };
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(4),
                            border,
                            StrokeKind::Inside,
                        );

                        if response
                            .on_hover_text(format!("{} (ID {})", entry.name, entry.id))
                            .clicked()
                        {
                            clicked_id = Some(entry.id);
                        }
                    }
                });

                if let Some(id) = clicked_id {
                    state.selected_tile = Some(id);
                }
            });

        ui.add_space(6.0);

        // Paintable preview grid
        ui.label(
            RichText::new("Preview Grid (Left-click: Paint, Right-click: Erase)")
                .small()
                .color(TEXT_MUTED),
        );
        ui.add_space(3.0);

        let avail_w = ui.available_width().max(120.0);
        let grid_w = state.grid_width.max(1);
        let grid_h = state.grid_height.max(1);
        let aspect = grid_w as f32 / grid_h as f32;
        let preview_w = avail_w.min(420.0);
        let preview_h = (preview_w / aspect).clamp(120.0, 320.0);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(preview_w, preview_h), Sense::click_and_drag());

        state.hovered_cell = response
            .hover_pos()
            .and_then(|pos| pointer_to_cell(pos, rect, grid_w, grid_h));

        let primary_down = response.clicked() || response.dragged_by(egui::PointerButton::Primary);
        let secondary_down =
            response.secondary_clicked() || response.dragged_by(egui::PointerButton::Secondary);

        if let Some(pointer_pos) = response.interact_pointer_pos()
            && let Some((cx, cy)) = pointer_to_cell(pointer_pos, rect, grid_w, grid_h)
        {
            if secondary_down {
                state.paint_at(cx, cy, None);
            } else if primary_down {
                let tile = state.selected_tile;
                state.paint_at(cx, cy, tile);
            }
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(2), BG_INPUT);

        let cell_w = rect.width() / grid_w as f32;
        let cell_h = rect.height() / grid_h as f32;

        for y in 0..grid_h {
            let y0 = rect.top() + y as f32 * cell_h;
            let y1 = y0 + cell_h + 0.5;
            for x in 0..grid_w {
                let x0 = rect.left() + x as f32 * cell_w;
                let x1 = x0 + cell_w + 0.5;
                let cell_rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));

                let color = match state.get_tile(x, y).and_then(|id| state.tile_entry(id)) {
                    Some(entry) => entry.color,
                    None => {
                        if (x + y) % 2 == 0 {
                            CHECKER_A
                        } else {
                            CHECKER_B
                        }
                    }
                };
                painter.rect_filled(cell_rect, CornerRadius::ZERO, color);
            }
        }

        if state.show_grid_lines {
            let grid_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(15, 18, 24, 90));
            for x in 1..grid_w {
                let px = rect.left() + x as f32 * cell_w;
                painter.line_segment(
                    [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
                    grid_stroke,
                );
            }
            for y in 1..grid_h {
                let py = rect.top() + y as f32 * cell_h;
                painter.line_segment(
                    [Pos2::new(rect.left(), py), Pos2::new(rect.right(), py)],
                    grid_stroke,
                );
            }
        }

        // Hover brush footprint preview
        if let Some((cx, cy)) = state.hovered_cell {
            let (xs, ys) = state.brush_bounds(cx, cy);
            let brush_rect = Rect::from_min_max(
                Pos2::new(
                    rect.left() + xs.start as f32 * cell_w,
                    rect.top() + ys.start as f32 * cell_h,
                ),
                Pos2::new(
                    rect.left() + xs.end as f32 * cell_w,
                    rect.top() + ys.end as f32 * cell_h,
                ),
            );
            let preview_color = match state.selected_entry() {
                Some(entry) => entry.color,
                None => Color32::from_rgb(235, 118, 92),
            };
            painter.rect_stroke(
                brush_rect,
                CornerRadius::ZERO,
                Stroke::new(2.0, preview_color),
                StrokeKind::Inside,
            );
        }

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

        // Footer readout
        let filled = state.filled_cell_count();
        let total = grid_w * grid_h;
        if let Some((cx, cy)) = state.hovered_cell {
            let cell_label = match state.get_tile(cx, cy).and_then(|id| state.tile_entry(id)) {
                Some(entry) => entry.name.as_str(),
                None => "Empty",
            };
            ui.label(
                RichText::new(format!(
                    "Cell: ({cx}, {cy})   Tile: {cell_label}   Painted: {filled}/{total}"
                ))
                .small()
                .color(TEXT_MUTED),
            );
        } else {
            ui.label(
                RichText::new(format!(
                    "Brush: {}×{}   Swatches: {}   Painted: {filled}/{total}",
                    state.brush_size,
                    state.brush_size,
                    state.palette.len()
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
    fn default_state_has_palette_and_empty_grid() {
        let state = TilemapPaletteState::default();
        assert!(!state.palette.is_empty());
        assert_eq!(state.selected_tile, Some(1));
        assert_eq!(state.brush_size, 1);
        assert_eq!(state.grid_tiles.len(), state.grid_width * state.grid_height);
        assert_eq!(state.filled_cell_count(), 0);
    }

    #[test]
    fn set_and_get_tile_respect_bounds() {
        let mut state = TilemapPaletteState::new(4, 3);
        assert!(state.set_tile(2, 1, Some(3)));
        assert_eq!(state.get_tile(2, 1), Some(3));
        assert_eq!(state.filled_cell_count(), 1);

        assert!(!state.set_tile(4, 0, Some(1)));
        assert!(!state.set_tile(0, 3, Some(1)));
        assert_eq!(state.get_tile(4, 0), None);
        assert_eq!(state.get_tile(0, 3), None);
    }

    #[test]
    fn paint_at_applies_brush_size_and_clamps_to_edges() {
        let mut state = TilemapPaletteState::new(6, 6);
        state.brush_size = 3;
        state.paint_at(3, 3, Some(2));
        assert_eq!(state.filled_cell_count(), 9);
        assert_eq!(state.get_tile(2, 2), Some(2));
        assert_eq!(state.get_tile(4, 4), Some(2));
        assert_eq!(state.get_tile(1, 3), None);

        // Corner brush clamps cleanly inside grid bounds
        state.paint_at(0, 0, Some(5));
        assert_eq!(state.get_tile(0, 0), Some(5));
        assert_eq!(state.get_tile(1, 1), Some(5));
        assert_eq!(state.get_tile(2, 2), Some(2));
    }

    #[test]
    fn fill_and_clear_update_all_cells() {
        let mut state = TilemapPaletteState::new(5, 4);
        state.fill_all(Some(4));
        assert_eq!(state.filled_cell_count(), 20);
        assert_eq!(state.get_tile(4, 3), Some(4));

        state.clear_grid();
        assert_eq!(state.filled_cell_count(), 0);
        assert_eq!(state.get_tile(0, 0), None);
    }

    #[test]
    fn tile_entry_lookup_and_selected_entry() {
        let mut state = TilemapPaletteState::default();
        assert_eq!(
            state.selected_entry().map(|e| e.name.as_str()),
            Some("Grass")
        );
        assert_eq!(state.tile_entry(4).map(|e| e.name.as_str()), Some("Water"));
        assert!(state.tile_entry(999).is_none());

        state.selected_tile = None;
        assert!(state.selected_entry().is_none());
    }

    #[test]
    fn show_tilemap_palette_renders_in_headless_egui_context() {
        let ctx = egui::Context::default();
        let mut state = TilemapPaletteState::default();
        state.paint_at(2, 2, Some(1));
        state.paint_at(4, 3, Some(4));

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show_tilemap_palette(ui, &mut state);
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
    }
}
