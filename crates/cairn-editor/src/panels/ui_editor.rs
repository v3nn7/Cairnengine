//! Unity UI Builder / Unreal UMG style Game UI Editor panel wrapping `cairn_core::game_ui`.
//!
//! Provides:
//! - Document selector & creation bar for managing a [`GameUi`] collection
//! - Widget hierarchy tree list with visibility toggles and kind badges
//! - Live canvas preview painted with [`egui::Painter`] supporting click-to-select hit-testing
//!   and click-drag repositioning
//! - Palette toolbar with Add Label / Add Button / Add Panel / Delete buttons
//! - Selected widget property inspector for rect, visibility, and kind-specific fields

use cairn_core::game_ui::{GameUi, UiColor, UiDocument, UiNode, UiNodeKind, UiRect};
use egui::{
    Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, Vec2,
};

// Cairn Graphite Dark Theme palette (matching cairn-editor)
const BG_DEEP: Color32 = Color32::from_rgb(17, 20, 25); // #111419
const BG_PANEL: Color32 = Color32::from_rgb(28, 32, 41); // #1C2029
const BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const BG_WIDGET: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80); // #384050
const BLUE: Color32 = Color32::from_rgb(36, 98, 168); // #2462A8
const BLUE_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const SEL_ROW: Color32 = Color32::from_rgb(36, 59, 86); // #243B56
const TEXT_PRIMARY: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const TEXT_MUTED: Color32 = Color32::from_rgb(142, 152, 170);

const BADGE_PANEL: Color32 = Color32::from_rgb(92, 158, 235);
const BADGE_LABEL: Color32 = Color32::from_rgb(154, 208, 128);
const BADGE_BUTTON: Color32 = Color32::from_rgb(235, 184, 88);
const BADGE_SLIDER: Color32 = Color32::from_rgb(168, 138, 232);
const BADGE_TOGGLE: Color32 = Color32::from_rgb(96, 204, 186);

/// Persistent UI state for the Game UI Editor panel.
#[derive(Debug, Clone)]
pub struct UiEditorState {
    pub selected_id: Option<String>,
    pub hovered_id: Option<String>,
    pub canvas_size: [f32; 2],
    pub show_grid: bool,
    pub show_labels: bool,
    pub snap_to_grid: bool,
    pub grid_size: f32,
    pub next_widget_index: usize,
    pub new_doc_name: String,
    dragging: bool,
    drag_offset: [f32; 2],
}

impl Default for UiEditorState {
    fn default() -> Self {
        Self {
            selected_id: None,
            hovered_id: None,
            canvas_size: [1280.0, 720.0],
            show_grid: true,
            show_labels: true,
            snap_to_grid: false,
            grid_size: 16.0,
            next_widget_index: 1,
            new_doc_name: String::new(),
            dragging: false,
            drag_offset: [0.0, 0.0],
        }
    }
}

impl UiEditorState {
    /// Generates a widget ID that does not collide with any existing node in `doc`.
    pub fn ensure_unique_id(&mut self, doc: &UiDocument, prefix: &str) -> String {
        loop {
            let candidate = format!("{prefix}_{}", self.next_widget_index);
            self.next_widget_index += 1;
            if doc.find_by_id(&candidate).is_none() {
                return candidate;
            }
        }
    }
}

/// Ensures `game_ui` has an active document, creating a default `"HUD"` document if needed.
pub fn ensure_default_document(game_ui: &mut GameUi) -> String {
    if let Some(doc) = game_ui.active_document() {
        return doc.name.clone();
    }
    if let Some(first) = game_ui.document_names().first().map(|s| (*s).to_string()) {
        game_ui.set_active(Some(first.clone()));
        return first;
    }
    let root = UiNode::panel(
        "root",
        UiRect::new(0.0, 0.0, 1280.0, 720.0),
        UiColor::rgba(0.08, 0.09, 0.12, 0.85),
    );
    let doc = UiDocument::new("HUD", root);
    let name = doc.name.clone();
    game_ui.insert_document(doc);
    name
}

/// Inserts `node` as a child of `parent_id` if present in `doc`, otherwise under `doc.root`.
pub fn add_widget(doc: &mut UiDocument, parent_id: Option<&str>, node: UiNode) -> String {
    let inserted_id = node.id.clone();
    if let Some(pid) = parent_id
        && let Some(parent) = doc.find_by_id_mut(pid)
    {
        parent.add_child(node);
        return inserted_id;
    }
    doc.root.add_child(node);
    inserted_id
}

/// Computes a staggered default placement for a newly added widget inside `parent_rect`.
fn next_spawn_origin(
    doc: &UiDocument,
    state: &UiEditorState,
    parent_id: Option<&str>,
) -> (f32, f32) {
    let parent_rect = parent_id
        .and_then(|pid| doc.find_by_id(pid))
        .map(|n| n.rect)
        .unwrap_or(doc.root.rect);
    let step = ((state.next_widget_index.saturating_sub(1)) % 8) as f32;
    let x = snap_value(
        parent_rect.x + 24.0 + step * 18.0,
        state.grid_size,
        state.snap_to_grid,
    );
    let y = snap_value(
        parent_rect.y + 24.0 + step * 26.0,
        state.grid_size,
        state.snap_to_grid,
    );
    (x, y)
}

/// Adds a new Label widget to `doc`, selects it, and returns its ID.
pub fn add_label(
    doc: &mut UiDocument,
    state: &mut UiEditorState,
    parent_id: Option<&str>,
) -> String {
    let id = state.ensure_unique_id(doc, "label");
    let (x, y) = next_spawn_origin(doc, state, parent_id);
    let node = UiNode::label(id.clone(), UiRect::new(x, y, 180.0, 28.0), "New Label");
    let inserted = add_widget(doc, parent_id, node);
    state.selected_id = Some(inserted.clone());
    inserted
}

/// Adds a new Button widget to `doc`, selects it, and returns its ID.
pub fn add_button(
    doc: &mut UiDocument,
    state: &mut UiEditorState,
    parent_id: Option<&str>,
) -> String {
    let id = state.ensure_unique_id(doc, "button");
    let (x, y) = next_spawn_origin(doc, state, parent_id);
    let node = UiNode::button(id.clone(), UiRect::new(x, y, 160.0, 38.0), "Button");
    let inserted = add_widget(doc, parent_id, node);
    state.selected_id = Some(inserted.clone());
    inserted
}

/// Adds a new Panel widget to `doc`, selects it, and returns its ID.
pub fn add_panel(
    doc: &mut UiDocument,
    state: &mut UiEditorState,
    parent_id: Option<&str>,
) -> String {
    let id = state.ensure_unique_id(doc, "panel");
    let (x, y) = next_spawn_origin(doc, state, parent_id);
    let node = UiNode::panel(
        id.clone(),
        UiRect::new(x, y, 280.0, 180.0),
        UiColor::rgba(0.14, 0.17, 0.22, 0.92),
    );
    let inserted = add_widget(doc, parent_id, node);
    state.selected_id = Some(inserted.clone());
    inserted
}

/// Removes a non-root node with matching `id` from `doc`, returning the removed node if found.
pub fn remove_node_by_id(doc: &mut UiDocument, id: &str) -> Option<UiNode> {
    if doc.root.id == id {
        return None;
    }
    remove_child_recursive(&mut doc.root, id)
}

fn remove_child_recursive(parent: &mut UiNode, id: &str) -> Option<UiNode> {
    if let Some(pos) = parent.children.iter().position(|c| c.id == id) {
        return Some(parent.children.remove(pos));
    }
    for child in &mut parent.children {
        if let Some(removed) = remove_child_recursive(child, id) {
            return Some(removed);
        }
    }
    None
}

/// Counts total nodes in the widget subtree rooted at `node`.
pub fn count_nodes(node: &UiNode) -> usize {
    1 + node.children.iter().map(count_nodes).sum::<usize>()
}

/// Flattens a widget tree in pre-order as `(depth, node)` entries for tree list rendering.
pub fn flatten_tree(root: &UiNode) -> Vec<(usize, &UiNode)> {
    let mut out = Vec::new();
    flatten_tree_into(root, 0, &mut out);
    out
}

fn flatten_tree_into<'a>(node: &'a UiNode, depth: usize, out: &mut Vec<(usize, &'a UiNode)>) {
    out.push((depth, node));
    for child in &node.children {
        flatten_tree_into(child, depth + 1, out);
    }
}

/// Short widget kind tag for tree badges and inspector headers.
pub fn node_kind_tag(kind: &UiNodeKind) -> &'static str {
    match kind {
        UiNodeKind::Panel { .. } => "PNL",
        UiNodeKind::Label { .. } => "LBL",
        UiNodeKind::Button { .. } => "BTN",
        UiNodeKind::Slider { .. } => "SLD",
        UiNodeKind::Toggle { .. } => "TGL",
    }
}

fn node_kind_color(kind: &UiNodeKind) -> Color32 {
    match kind {
        UiNodeKind::Panel { .. } => BADGE_PANEL,
        UiNodeKind::Label { .. } => BADGE_LABEL,
        UiNodeKind::Button { .. } => BADGE_BUTTON,
        UiNodeKind::Slider { .. } => BADGE_SLIDER,
        UiNodeKind::Toggle { .. } => BADGE_TOGGLE,
    }
}

/// Concise human-readable label for a widget row in the hierarchy tree.
pub fn node_display_name(node: &UiNode) -> String {
    match &node.kind {
        UiNodeKind::Panel { .. } => node.id.clone(),
        UiNodeKind::Label { text, .. } => format!("{} \"{}\"", node.id, text),
        UiNodeKind::Button { text, .. } => format!("{} \"{}\"", node.id, text),
        UiNodeKind::Slider { label, .. } => format!("{} \"{}\"", node.id, label),
        UiNodeKind::Toggle { label, .. } => format!("{} \"{}\"", node.id, label),
    }
}

/// Converts a `UiColor` (`0.0..=1.0`) to an `egui::Color32`.
pub fn ui_color_to_color32(color: UiColor) -> Color32 {
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(
        to_u8(color.r),
        to_u8(color.g),
        to_u8(color.b),
        to_u8(color.a),
    )
}

/// Converts an `egui::Color32` back to a `UiColor` (`0.0..=1.0`).
pub fn color32_to_ui_color(color: Color32) -> UiColor {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    UiColor::rgba(
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        f32::from(a) / 255.0,
    )
}

/// Fits a logical canvas of size `logical_size` inside `outer` preserving aspect ratio.
///
/// Returns `(fitted_screen_rect, pixels_per_logical_unit)`.
pub fn compute_canvas_transform(outer: Rect, logical_size: [f32; 2]) -> (Rect, f32) {
    let lw = logical_size[0].max(1.0);
    let lh = logical_size[1].max(1.0);
    let pad = 12.0;
    let avail_w = (outer.width() - pad * 2.0).max(1.0);
    let avail_h = (outer.height() - pad * 2.0).max(1.0);
    let scale = (avail_w / lw).min(avail_h / lh).max(0.01);
    let w = lw * scale;
    let h = lh * scale;
    let min = Pos2::new(outer.center().x - w * 0.5, outer.center().y - h * 0.5);
    (Rect::from_min_size(min, Vec2::new(w, h)), scale)
}

/// Converts logical UI coordinates to screen coordinates within the preview canvas.
pub fn logical_to_screen(pt: (f32, f32), origin: Pos2, scale: f32) -> Pos2 {
    Pos2::new(origin.x + pt.0 * scale, origin.y + pt.1 * scale)
}

/// Converts screen coordinates within the preview canvas to logical UI coordinates.
pub fn screen_to_logical(pos: Pos2, origin: Pos2, scale: f32) -> (f32, f32) {
    let inv = if scale > 1e-6 { 1.0 / scale } else { 1.0 };
    ((pos.x - origin.x) * inv, (pos.y - origin.y) * inv)
}

/// Snaps `value` to the nearest multiple of `grid` when `enabled` is true.
pub fn snap_value(value: f32, grid: f32, enabled: bool) -> f32 {
    if !enabled || grid <= 1e-4 {
        return value;
    }
    (value / grid).round() * grid
}

/// Determines the preferred parent node ID when adding a new widget.
///
/// If the selected node is a `Panel`, new widgets are nested inside it; otherwise they are
/// attached to the document root.
fn preferred_parent_id(doc: &UiDocument, selected_id: Option<&str>) -> Option<String> {
    let id = selected_id?;
    let node = doc.find_by_id(id)?;
    if matches!(node.kind, UiNodeKind::Panel { .. }) {
        Some(node.id.clone())
    } else {
        None
    }
}

/// Top-level Game UI Editor panel wrapping a [`GameUi`] document collection.
pub fn show_ui_editor_panel(ui: &mut Ui, game_ui: &mut GameUi, state: &mut UiEditorState) {
    ui.vertical(|ui| {
        let active_name = ensure_default_document(game_ui);
        let doc_names: Vec<String> = game_ui
            .document_names()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();

        // Header / document bar
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Game UI Editor").color(TEXT_PRIMARY));
            ui.add_space(8.0);
            ui.label(RichText::new("Document:").small().color(TEXT_MUTED));

            let mut selected_doc = active_name.clone();
            egui::ComboBox::from_id_salt("ui_editor_doc_combo")
                .selected_text(&selected_doc)
                .show_ui(ui, |ui| {
                    for name in &doc_names {
                        if ui
                            .selectable_value(&mut selected_doc, name.clone(), name)
                            .clicked()
                        {
                            state.selected_id = None;
                            state.hovered_id = None;
                        }
                    }
                });
            if selected_doc != active_name {
                game_ui.set_active(Some(selected_doc));
            }

            ui.separator();

            ui.add(
                egui::TextEdit::singleline(&mut state.new_doc_name)
                    .hint_text("New document name")
                    .desired_width(130.0),
            );
            if ui.button("+ Doc").clicked() {
                let trimmed = state.new_doc_name.trim();
                let name = if trimmed.is_empty() {
                    format!("Screen_{}", game_ui.len() + 1)
                } else {
                    trimmed.to_string()
                };
                if game_ui.get_document(&name).is_none() {
                    let root = UiNode::panel(
                        "root",
                        UiRect::new(0.0, 0.0, state.canvas_size[0], state.canvas_size[1]),
                        UiColor::rgba(0.08, 0.09, 0.12, 0.85),
                    );
                    game_ui.insert_document(UiDocument::new(name.clone(), root));
                    game_ui.set_active(Some(name));
                    state.selected_id = Some("root".to_string());
                    state.new_doc_name.clear();
                }
            }
        });

        ui.add_space(4.0);

        if let Some(doc) = game_ui.active_document_mut() {
            show_document_editor(ui, doc, state);
        }
    });
}

/// Renders the hierarchy tree, Add Widget palette, live canvas preview, and inspector for `doc`.
pub fn show_document_editor(ui: &mut Ui, doc: &mut UiDocument, state: &mut UiEditorState) {
    // Keep canvas size synced to root bounds when reasonable.
    if doc.root.rect.width > 16.0 && doc.root.rect.height > 16.0 {
        state.canvas_size = [doc.root.rect.width, doc.root.rect.height];
    }

    // Palette toolbar strip
    egui::Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                let parent_id = preferred_parent_id(doc, state.selected_id.as_deref());

                if styled_toolbar_button(ui, "+ Label", BADGE_LABEL).clicked() {
                    add_label(doc, state, parent_id.as_deref());
                }
                if styled_toolbar_button(ui, "+ Button", BADGE_BUTTON).clicked() {
                    add_button(doc, state, parent_id.as_deref());
                }
                if styled_toolbar_button(ui, "+ Panel", BADGE_PANEL).clicked() {
                    add_panel(doc, state, parent_id.as_deref());
                }

                ui.separator();

                let can_delete = state
                    .selected_id
                    .as_deref()
                    .is_some_and(|id| id != doc.root.id);
                if ui
                    .add_enabled(can_delete, egui::Button::new("Delete"))
                    .on_hover_text("Delete the selected widget")
                    .clicked()
                    && let Some(id) = state.selected_id.clone()
                {
                    remove_node_by_id(doc, &id);
                    state.selected_id = Some(doc.root.id.clone());
                }

                ui.separator();

                ui.checkbox(&mut state.show_grid, "Grid");
                ui.checkbox(&mut state.show_labels, "Labels");
                ui.checkbox(&mut state.snap_to_grid, "Snap");

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} widgets  •  {:.0}×{:.0}",
                            count_nodes(&doc.root),
                            state.canvas_size[0],
                            state.canvas_size[1]
                        ))
                        .small()
                        .color(TEXT_MUTED),
                    );
                });
            });
        });

    ui.add_space(6.0);

    // Three-column layout: Hierarchy | Live Canvas Preview | Inspector
    let total_w = ui.available_width().max(480.0);
    let tree_w = (total_w * 0.24).clamp(150.0, 240.0);
    let insp_w = (total_w * 0.24).clamp(170.0, 260.0);
    let canvas_w = (total_w - tree_w - insp_w - 16.0).max(200.0);
    let pane_h = ui.available_height().clamp(260.0, 560.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);

        // 1. Widget Tree List
        ui.allocate_ui_with_layout(
            Vec2::new(tree_w, pane_h),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                show_hierarchy_pane(ui, doc, state, pane_h);
            },
        );

        // 2. Live Canvas Preview
        ui.allocate_ui_with_layout(
            Vec2::new(canvas_w, pane_h),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                show_canvas_preview(ui, doc, state, Vec2::new(canvas_w, pane_h));
            },
        );

        // 3. Selected Widget Inspector
        ui.allocate_ui_with_layout(
            Vec2::new(insp_w, pane_h),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                show_inspector_pane(ui, doc, state, pane_h);
            },
        );
    });
}

fn styled_toolbar_button(ui: &mut Ui, label: &str, accent: Color32) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).color(TEXT_PRIMARY))
        .fill(BG_WIDGET)
        .stroke(Stroke::new(1.0, accent.gamma_multiply(0.75)))
        .corner_radius(CornerRadius::same(3));
    ui.add(btn)
}

fn show_hierarchy_pane(ui: &mut Ui, doc: &mut UiDocument, state: &mut UiEditorState, height: f32) {
    egui::Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.set_min_height((height - 12.0).max(120.0));
            ui.label(RichText::new("Hierarchy").strong().color(TEXT_PRIMARY));
            ui.separator();

            let mut toggle_visibility: Option<String> = None;
            let entries: Vec<(usize, String, String, &'static str, Color32, bool)> =
                flatten_tree(&doc.root)
                    .into_iter()
                    .map(|(depth, node)| {
                        (
                            depth,
                            node.id.clone(),
                            node_display_name(node),
                            node_kind_tag(&node.kind),
                            node_kind_color(&node.kind),
                            node.visible,
                        )
                    })
                    .collect();

            egui::ScrollArea::vertical()
                .id_salt("ui_editor_hierarchy_scroll")
                .max_height((height - 46.0).max(100.0))
                .show(ui, |ui| {
                    for (depth, id, display, tag, badge_color, visible) in entries {
                        let selected = state.selected_id.as_deref() == Some(id.as_str());
                        let row_bg = if selected {
                            SEL_ROW
                        } else {
                            Color32::TRANSPARENT
                        };

                        egui::Frame::new()
                            .fill(row_bg)
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(Margin::symmetric(4, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_space(depth as f32 * 10.0);

                                    let mut vis = visible;
                                    if ui
                                        .checkbox(&mut vis, "")
                                        .on_hover_text("Toggle visibility")
                                        .changed()
                                    {
                                        toggle_visibility = Some(id.clone());
                                    }

                                    ui.label(
                                        RichText::new(tag).monospace().small().color(badge_color),
                                    );

                                    let label_color =
                                        if visible { TEXT_PRIMARY } else { TEXT_MUTED };
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(display).small().color(label_color),
                                            )
                                            .selectable(false)
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        state.selected_id = Some(id);
                                    }
                                });
                            });
                    }
                });

            if let Some(id) = toggle_visibility
                && let Some(node) = doc.find_by_id_mut(&id)
            {
                node.visible = !node.visible;
            }
        });
}

fn show_canvas_preview(ui: &mut Ui, doc: &mut UiDocument, state: &mut UiEditorState, size: Vec2) {
    let (outer_rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let (canvas_rect, scale) = compute_canvas_transform(outer_rect, state.canvas_size);
    let origin = canvas_rect.min;

    // Hover hit-test
    if let Some(pointer) = response.hover_pos() {
        let (lx, ly) = screen_to_logical(pointer, origin, scale);
        state.hovered_id = doc.hit_test_id(lx, ly).map(ToOwned::to_owned);
    } else {
        state.hovered_id = None;
    }

    // Click to select
    if response.clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let (lx, ly) = screen_to_logical(pointer, origin, scale);
        state.selected_id = doc.hit_test_id(lx, ly).map(ToOwned::to_owned);
    }

    // Drag selected non-root widget
    if response.drag_started()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let (lx, ly) = screen_to_logical(pointer, origin, scale);
        if let Some(hit_id) = doc.hit_test_id(lx, ly).map(ToOwned::to_owned) {
            state.selected_id = Some(hit_id.clone());
            if hit_id != doc.root.id
                && let Some(node) = doc.find_by_id(&hit_id)
            {
                state.dragging = true;
                state.drag_offset = [lx - node.rect.x, ly - node.rect.y];
            }
        }
    }

    if response.dragged()
        && state.dragging
        && let Some(pointer) = response.interact_pointer_pos()
        && let Some(sel_id) = state.selected_id.as_deref()
        && let Some(node) = doc.find_by_id_mut(sel_id)
    {
        let (lx, ly) = screen_to_logical(pointer, origin, scale);
        node.rect.x = snap_value(
            lx - state.drag_offset[0],
            state.grid_size,
            state.snap_to_grid,
        );
        node.rect.y = snap_value(
            ly - state.drag_offset[1],
            state.grid_size,
            state.snap_to_grid,
        );
    }

    if response.drag_stopped() {
        state.dragging = false;
    }

    // Paint canvas backdrop
    let painter = ui.painter_at(outer_rect);
    painter.rect_filled(outer_rect, CornerRadius::same(4), BG_DEEP);
    painter.rect_stroke(
        outer_rect,
        CornerRadius::same(4),
        Stroke::new(1.0, BORDER),
        StrokeKind::Inside,
    );

    // Paint logical document frame
    painter.rect_filled(
        canvas_rect,
        CornerRadius::ZERO,
        Color32::from_rgb(24, 28, 36),
    );
    if state.show_grid {
        draw_canvas_grid(&painter, canvas_rect, scale, state.grid_size);
    }

    // Paint widget tree recursively
    paint_node(
        &painter,
        &doc.root,
        origin,
        scale,
        state.selected_id.as_deref(),
        state.hovered_id.as_deref(),
        state.show_labels,
    );

    // Crisp outer border around the logical canvas rect
    painter.rect_stroke(
        canvas_rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, SUB_BORDER),
        StrokeKind::Outside,
    );
}

fn draw_canvas_grid(painter: &egui::Painter, canvas_rect: Rect, scale: f32, grid_size: f32) {
    let step = (grid_size.max(4.0) * scale).max(8.0);
    let line_color = Color32::from_rgba_unmultiplied(120, 134, 158, 28);
    let stroke = Stroke::new(1.0, line_color);

    let mut x = canvas_rect.left() + step;
    while x < canvas_rect.right() {
        painter.line_segment(
            [
                Pos2::new(x, canvas_rect.top()),
                Pos2::new(x, canvas_rect.bottom()),
            ],
            stroke,
        );
        x += step;
    }

    let mut y = canvas_rect.top() + step;
    while y < canvas_rect.bottom() {
        painter.line_segment(
            [
                Pos2::new(canvas_rect.left(), y),
                Pos2::new(canvas_rect.right(), y),
            ],
            stroke,
        );
        y += step;
    }
}

fn paint_node(
    painter: &egui::Painter,
    node: &UiNode,
    origin: Pos2,
    scale: f32,
    selected_id: Option<&str>,
    hovered_id: Option<&str>,
    show_labels: bool,
) {
    if !node.visible {
        return;
    }

    let min = logical_to_screen((node.rect.x, node.rect.y), origin, scale);
    let size = Vec2::new(
        (node.rect.width * scale).max(1.0),
        (node.rect.height * scale).max(1.0),
    );
    let rect = Rect::from_min_size(min, size);

    match &node.kind {
        UiNodeKind::Panel { background } => {
            painter.rect_filled(
                rect,
                CornerRadius::same(2),
                ui_color_to_color32(*background),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(2),
                Stroke::new(1.0, SUB_BORDER),
                StrokeKind::Inside,
            );
        }
        UiNodeKind::Label {
            text,
            color,
            font_size,
        } => {
            let scaled_font = (font_size * scale).clamp(8.0, 48.0);
            painter.text(
                Pos2::new(rect.left() + 2.0, rect.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(scaled_font),
                ui_color_to_color32(*color),
            );
        }
        UiNodeKind::Button { text, enabled } => {
            let fill = if *enabled {
                BLUE
            } else {
                Color32::from_rgb(50, 56, 68)
            };
            let text_col = if *enabled { Color32::WHITE } else { TEXT_MUTED };
            painter.rect_filled(rect, CornerRadius::same(4), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.0, BLUE_BRIGHT.gamma_multiply(0.6)),
                StrokeKind::Inside,
            );
            let scaled_font = (14.0 * scale).clamp(8.0, 28.0);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(scaled_font),
                text_col,
            );
        }
        UiNodeKind::Slider {
            label,
            value,
            min: s_min,
            max: s_max,
        } => {
            let track_h = (6.0 * scale).max(3.0);
            let track_rect = Rect::from_min_size(
                Pos2::new(rect.left(), rect.center().y - track_h * 0.5),
                Vec2::new(rect.width(), track_h),
            );
            painter.rect_filled(track_rect, CornerRadius::same(3), BG_INPUT);
            let t = if *s_max > *s_min {
                ((*value - *s_min) / (*s_max - *s_min)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let fill_rect =
                Rect::from_min_size(track_rect.min, Vec2::new(track_rect.width() * t, track_h));
            painter.rect_filled(fill_rect, CornerRadius::same(3), BADGE_SLIDER);
            let handle_x = track_rect.left() + track_rect.width() * t;
            painter.circle_filled(
                Pos2::new(handle_x, track_rect.center().y),
                (6.0 * scale).max(3.5),
                Color32::WHITE,
            );
            let scaled_font = (11.0 * scale).clamp(7.0, 20.0);
            painter.text(
                Pos2::new(rect.left(), rect.top() - 2.0),
                Align2::LEFT_BOTTOM,
                label,
                FontId::proportional(scaled_font),
                TEXT_PRIMARY,
            );
        }
        UiNodeKind::Toggle { label, checked } => {
            let box_sz = rect.height().min(18.0 * scale).max(8.0);
            let box_rect = Rect::from_min_size(
                Pos2::new(rect.left(), rect.center().y - box_sz * 0.5),
                Vec2::splat(box_sz),
            );
            let fill = if *checked { BADGE_TOGGLE } else { BG_INPUT };
            painter.rect_filled(box_rect, CornerRadius::same(2), fill);
            painter.rect_stroke(
                box_rect,
                CornerRadius::same(2),
                Stroke::new(1.0, SUB_BORDER),
                StrokeKind::Inside,
            );
            if *checked {
                painter.line_segment(
                    [
                        Pos2::new(box_rect.left() + box_sz * 0.2, box_rect.center().y),
                        Pos2::new(box_rect.center().x, box_rect.bottom() - box_sz * 0.2),
                    ],
                    Stroke::new(1.5, BG_DEEP),
                );
                painter.line_segment(
                    [
                        Pos2::new(box_rect.center().x, box_rect.bottom() - box_sz * 0.2),
                        Pos2::new(
                            box_rect.right() - box_sz * 0.18,
                            box_rect.top() + box_sz * 0.22,
                        ),
                    ],
                    Stroke::new(1.5, BG_DEEP),
                );
            }
            let scaled_font = (12.0 * scale).clamp(8.0, 22.0);
            painter.text(
                Pos2::new(box_rect.right() + 5.0, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(scaled_font),
                TEXT_PRIMARY,
            );
        }
    }

    // Hover / selection outlines
    let is_selected = selected_id == Some(node.id.as_str());
    let is_hovered = hovered_id == Some(node.id.as_str());

    if is_selected {
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.5, BLUE_BRIGHT),
            StrokeKind::Outside,
        );
        for corner in [
            rect.left_top(),
            rect.right_top(),
            rect.left_bottom(),
            rect.right_bottom(),
        ] {
            let handle = Rect::from_center_size(corner, Vec2::splat(6.0));
            painter.rect_filled(handle, CornerRadius::ZERO, BLUE_BRIGHT);
        }
    } else if is_hovered {
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(180, 206, 240, 140)),
            StrokeKind::Outside,
        );
    }

    if show_labels && (is_selected || is_hovered) {
        painter.text(
            Pos2::new(rect.left(), rect.top() - 2.0),
            Align2::LEFT_BOTTOM,
            &node.id,
            FontId::monospace(10.0),
            if is_selected { BLUE_BRIGHT } else { TEXT_MUTED },
        );
    }

    for child in &node.children {
        paint_node(
            painter,
            child,
            origin,
            scale,
            selected_id,
            hovered_id,
            show_labels,
        );
    }
}

fn show_inspector_pane(ui: &mut Ui, doc: &mut UiDocument, state: &mut UiEditorState, height: f32) {
    egui::Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.set_min_height((height - 12.0).max(120.0));
            ui.label(RichText::new("Inspector").strong().color(TEXT_PRIMARY));
            ui.separator();

            let Some(sel_id) = state.selected_id.clone() else {
                ui.label(
                    RichText::new(
                        "Select a widget in the hierarchy or canvas to edit its properties.",
                    )
                    .small()
                    .color(TEXT_MUTED),
                );
                return;
            };

            let Some(node) = doc.find_by_id_mut(&sel_id) else {
                ui.label(
                    RichText::new("Selection no longer exists.")
                        .small()
                        .color(TEXT_MUTED),
                );
                return;
            };

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(node_kind_tag(&node.kind))
                        .monospace()
                        .small()
                        .color(node_kind_color(&node.kind)),
                );
                ui.label(RichText::new(&node.id).strong().color(TEXT_PRIMARY));
            });

            ui.checkbox(&mut node.visible, "Visible");
            ui.add_space(4.0);

            ui.label(RichText::new("Layout Rect").small().color(TEXT_MUTED));
            egui::Grid::new("ui_editor_rect_grid")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label("X");
                    ui.add(egui::DragValue::new(&mut node.rect.x).speed(1.0));
                    ui.end_row();

                    ui.label("Y");
                    ui.add(egui::DragValue::new(&mut node.rect.y).speed(1.0));
                    ui.end_row();

                    ui.label("W");
                    ui.add(
                        egui::DragValue::new(&mut node.rect.width)
                            .speed(1.0)
                            .range(1.0..=4096.0),
                    );
                    ui.end_row();

                    ui.label("H");
                    ui.add(
                        egui::DragValue::new(&mut node.rect.height)
                            .speed(1.0)
                            .range(1.0..=4096.0),
                    );
                    ui.end_row();
                });

            ui.add_space(6.0);
            ui.separator();
            ui.label(RichText::new("Widget Properties").small().color(TEXT_MUTED));
            ui.add_space(2.0);

            match &mut node.kind {
                UiNodeKind::Panel { background } => {
                    let mut c = ui_color_to_color32(*background);
                    ui.horizontal(|ui| {
                        ui.label("Background");
                        if ui.color_edit_button_srgba(&mut c).changed() {
                            *background = color32_to_ui_color(c);
                        }
                    });
                }
                UiNodeKind::Label {
                    text,
                    color,
                    font_size,
                } => {
                    ui.label("Text");
                    ui.text_edit_singleline(text);
                    ui.horizontal(|ui| {
                        ui.label("Font Size");
                        ui.add(egui::DragValue::new(font_size).speed(0.5).range(6.0..=96.0));
                    });
                    let mut c = ui_color_to_color32(*color);
                    ui.horizontal(|ui| {
                        ui.label("Color");
                        if ui.color_edit_button_srgba(&mut c).changed() {
                            *color = color32_to_ui_color(c);
                        }
                    });
                }
                UiNodeKind::Button { text, enabled } => {
                    ui.label("Text");
                    ui.text_edit_singleline(text);
                    ui.checkbox(enabled, "Enabled");
                }
                UiNodeKind::Slider {
                    label,
                    value,
                    min,
                    max,
                } => {
                    ui.label("Label");
                    ui.text_edit_singleline(label);
                    ui.horizontal(|ui| {
                        ui.label("Min");
                        ui.add(egui::DragValue::new(min).speed(0.1));
                        ui.label("Max");
                        ui.add(egui::DragValue::new(max).speed(0.1));
                    });
                    if *min <= *max {
                        ui.add(egui::Slider::new(value, *min..=*max).text("Value"));
                    }
                }
                UiNodeKind::Toggle { label, checked } => {
                    ui.label("Label");
                    ui.text_edit_singleline(label);
                    ui.checkbox(checked, "Checked");
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_default_document_creates_hud_once() {
        let mut game_ui = GameUi::new();
        assert!(game_ui.is_empty());

        let name = ensure_default_document(&mut game_ui);
        assert_eq!(name, "HUD");
        assert_eq!(game_ui.len(), 1);
        assert!(game_ui.active_document().is_some());

        // Calling again keeps the existing document intact.
        let name_again = ensure_default_document(&mut game_ui);
        assert_eq!(name_again, "HUD");
        assert_eq!(game_ui.len(), 1);
    }

    #[test]
    fn add_label_button_panel_create_unique_widgets_and_nest_under_panel() {
        let root = UiNode::panel("root", UiRect::new(0.0, 0.0, 1280.0, 720.0), UiColor::BLACK);
        let mut doc = UiDocument::new("HUD", root);
        let mut state = UiEditorState::default();

        let panel_id = add_panel(&mut doc, &mut state, None);
        assert_eq!(state.selected_id.as_deref(), Some(panel_id.as_str()));

        let label_id = add_label(&mut doc, &mut state, Some(&panel_id));
        let button_id = add_button(&mut doc, &mut state, Some(&panel_id));

        assert_ne!(panel_id, label_id);
        assert_ne!(label_id, button_id);
        assert_eq!(count_nodes(&doc.root), 4);

        let panel = doc.find_by_id(&panel_id).unwrap();
        assert_eq!(panel.children.len(), 2);
        assert!(matches!(
            doc.find_by_id(&label_id).unwrap().kind,
            UiNodeKind::Label { .. }
        ));
        assert!(matches!(
            doc.find_by_id(&button_id).unwrap().kind,
            UiNodeKind::Button { .. }
        ));
    }

    #[test]
    fn remove_node_by_id_protects_root_and_removes_nested_children() {
        let root = UiNode::panel("root", UiRect::new(0.0, 0.0, 800.0, 600.0), UiColor::BLACK)
            .with_child(
                UiNode::panel(
                    "menu",
                    UiRect::new(20.0, 20.0, 200.0, 300.0),
                    UiColor::BLACK,
                )
                .with_child(UiNode::button(
                    "play_btn",
                    UiRect::new(30.0, 40.0, 120.0, 36.0),
                    "Play",
                )),
            );
        let mut doc = UiDocument::new("Menu", root);

        assert!(remove_node_by_id(&mut doc, "root").is_none());
        let removed = remove_node_by_id(&mut doc, "play_btn");
        assert!(removed.is_some());
        assert_eq!(removed.unwrap().id, "play_btn");
        assert!(doc.find_by_id("play_btn").is_none());
        assert_eq!(count_nodes(&doc.root), 2);
    }

    #[test]
    fn flatten_tree_preserves_preorder_and_depths() {
        let root = UiNode::panel("root", UiRect::new(0.0, 0.0, 800.0, 600.0), UiColor::BLACK)
            .with_child(
                UiNode::panel("box", UiRect::new(10.0, 10.0, 200.0, 200.0), UiColor::BLACK)
                    .with_child(UiNode::label(
                        "lbl",
                        UiRect::new(20.0, 20.0, 100.0, 24.0),
                        "Hello",
                    )),
            )
            .with_child(UiNode::button(
                "btn",
                UiRect::new(20.0, 240.0, 100.0, 32.0),
                "OK",
            ));

        let flat: Vec<(usize, &str)> = flatten_tree(&root)
            .into_iter()
            .map(|(d, n)| (d, n.id.as_str()))
            .collect();
        assert_eq!(flat, vec![(0, "root"), (1, "box"), (2, "lbl"), (1, "btn")]);
    }

    #[test]
    fn canvas_transform_and_coordinate_round_trip() {
        let outer = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(640.0, 400.0));
        let (canvas, scale) = compute_canvas_transform(outer, [1280.0, 720.0]);
        assert!(scale > 0.0);
        assert!(canvas.width() <= outer.width());
        assert!(canvas.height() <= outer.height());

        let pt = (320.0, 180.0);
        let screen = logical_to_screen(pt, canvas.min, scale);
        let back = screen_to_logical(screen, canvas.min, scale);
        assert!((back.0 - pt.0).abs() < 1e-3);
        assert!((back.1 - pt.1).abs() < 1e-3);
    }

    #[test]
    fn snap_and_color_conversion_helpers() {
        assert_eq!(snap_value(31.0, 16.0, false), 31.0);
        assert_eq!(snap_value(31.0, 16.0, true), 32.0);
        assert_eq!(snap_value(7.0, 16.0, true), 0.0);

        let src = UiColor::rgba(0.5, 0.25, 1.0, 0.8);
        let c32 = ui_color_to_color32(src);
        let round_tripped = color32_to_ui_color(c32);
        assert!((round_tripped.r - src.r).abs() < 0.01);
        assert!((round_tripped.g - src.g).abs() < 0.01);
        assert!((round_tripped.b - src.b).abs() < 0.01);
        assert!((round_tripped.a - src.a).abs() < 0.01);
    }

    #[test]
    fn show_ui_editor_panel_runs_in_headless_egui_context() {
        let ctx = egui::Context::default();
        let mut game_ui = GameUi::new();
        let mut state = UiEditorState::default();

        ensure_default_document(&mut game_ui);
        if let Some(doc) = game_ui.active_document_mut() {
            add_label(doc, &mut state, None);
            add_button(doc, &mut state, None);
            add_panel(doc, &mut state, None);
        }

        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            show_ui_editor_panel(ui, &mut game_ui, &mut state);
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
    }
}
