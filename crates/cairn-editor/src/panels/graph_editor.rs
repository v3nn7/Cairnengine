//! Unreal Blueprints / Unity Shader Graph style node canvas for `egui` 0.38.
//!
//! Renders a dark dot-grid canvas, draggable headered node cards, input/output
//! pin circles, and smooth cubic Bezier links between connected pins.

use egui::epaint::CubicBezierShape;
use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};

// Cairn graphite palette (aligned with the editor's dark theme).
const CANVAS_BG: Color32 = Color32::from_rgb(17, 20, 25); // #111419
const CANVAS_BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const GRID_DOT_MINOR: Color32 = Color32::from_rgb(34, 40, 51);
const GRID_DOT_MAJOR: Color32 = Color32::from_rgb(50, 58, 74);

const NODE_BODY_BG: Color32 = Color32::from_rgb(28, 32, 41); // #1C2029
const NODE_SHADOW: Color32 = Color32::from_black_alpha(110);
const NODE_BORDER: Color32 = Color32::from_rgb(56, 64, 80); // #384050
const NODE_BORDER_SELECTED: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const NODE_TITLE_FG: Color32 = Color32::from_rgb(242, 245, 250);
const NODE_PIN_LABEL_FG: Color32 = Color32::from_rgb(198, 206, 220);

const LINK_SHADOW: Color32 = Color32::from_black_alpha(95);
const LINK_DEFAULT_COLOR: Color32 = Color32::from_rgb(138, 178, 232);
const LINK_PREVIEW_COLOR: Color32 = Color32::from_rgb(245, 196, 86);

/// Grid spacing in logical pixels.
pub const GRID_SPACING: f32 = 24.0;
const MAJOR_GRID_EVERY: i32 = 4;

/// Default node geometry metrics in logical pixels.
pub const NODE_WIDTH: f32 = 188.0;
pub const NODE_HEADER_HEIGHT: f32 = 26.0;
pub const NODE_BODY_PADDING_Y: f32 = 8.0;
pub const NODE_PIN_ROW_HEIGHT: f32 = 22.0;
pub const NODE_PIN_RADIUS: f32 = 5.5;
const NODE_PIN_HIT_RADIUS: f32 = 10.0;
const NODE_CORNER_RADIUS: u8 = 6;
const LINK_MIN_TANGENT: f32 = 48.0;

/// A single node card on the visual graph canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualGraphNode {
    pub id: u64,
    pub title: String,
    pub pos: Pos2,
    pub color: Color32,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

impl VisualGraphNode {
    /// Creates a new node with explicit id, title, canvas position, header accent color, and pins.
    pub fn new(
        id: u64,
        title: impl Into<String>,
        pos: Pos2,
        color: Color32,
        inputs: Vec<String>,
        outputs: Vec<String>,
    ) -> Self {
        Self {
            id,
            title: title.into(),
            pos,
            color,
            inputs,
            outputs,
        }
    }

    /// Computes the full card size in canvas units.
    pub fn size(&self) -> Vec2 {
        let pin_rows = self.inputs.len().max(self.outputs.len()).max(1);
        let body_height = NODE_BODY_PADDING_Y * 2.0 + pin_rows as f32 * NODE_PIN_ROW_HEIGHT;
        vec2(NODE_WIDTH, NODE_HEADER_HEIGHT + body_height)
    }

    /// Computes the card bounding rectangle in screen space given the canvas origin.
    pub fn rect(&self, origin: Pos2) -> Rect {
        Rect::from_min_size(origin + self.pos.to_vec2(), self.size())
    }

    /// Computes the header bar rectangle in screen space given the canvas origin.
    pub fn header_rect(&self, origin: Pos2) -> Rect {
        let rect = self.rect(origin);
        Rect::from_min_size(rect.min, vec2(rect.width(), NODE_HEADER_HEIGHT))
    }

    /// Computes the center position of an input pin on the node's left edge.
    pub fn input_pin_pos(&self, pin_index: usize, origin: Pos2) -> Pos2 {
        let rect = self.rect(origin);
        let y = rect.top()
            + NODE_HEADER_HEIGHT
            + NODE_BODY_PADDING_Y
            + (pin_index as f32 + 0.5) * NODE_PIN_ROW_HEIGHT;
        pos2(rect.left(), y)
    }

    /// Computes the center position of an output pin on the node's right edge.
    pub fn output_pin_pos(&self, pin_index: usize, origin: Pos2) -> Pos2 {
        let rect = self.rect(origin);
        let y = rect.top()
            + NODE_HEADER_HEIGHT
            + NODE_BODY_PADDING_Y
            + (pin_index as f32 + 0.5) * NODE_PIN_ROW_HEIGHT;
        pos2(rect.right(), y)
    }
}

/// A directed Bezier link from an output pin to an input pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VisualGraphLink {
    pub from_node: u64,
    pub from_pin: usize,
    pub to_node: u64,
    pub to_pin: usize,
}

impl VisualGraphLink {
    /// Creates a new directed link between two pins.
    pub const fn new(from_node: u64, from_pin: usize, to_node: u64, to_pin: usize) -> Self {
        Self {
            from_node,
            from_pin,
            to_node,
            to_pin,
        }
    }
}

/// Mutable state for the visual node graph editor canvas.
#[derive(Debug, Clone, Default)]
pub struct GraphEditorState {
    pub nodes: Vec<VisualGraphNode>,
    pub links: Vec<VisualGraphLink>,
    pub dragging_node: Option<u64>,
    pub selected_node: Option<u64>,
    pub pan_offset: Vec2,
    pub pending_link: Option<(u64, usize)>,
}

impl GraphEditorState {
    /// Creates an empty graph editor state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a small sample Shader-Graph-style network useful for previews and tests.
    pub fn with_sample_graph() -> Self {
        let mut state = Self::new();
        state.add_node(VisualGraphNode::new(
            1,
            "Base Color",
            pos2(48.0, 64.0),
            Color32::from_rgb(56, 128, 92),
            vec![],
            vec!["RGBA".to_owned()],
        ));
        state.add_node(VisualGraphNode::new(
            2,
            "Multiply",
            pos2(290.0, 110.0),
            Color32::from_rgb(66, 108, 178),
            vec!["A".to_owned(), "B".to_owned()],
            vec!["Out".to_owned()],
        ));
        state.add_node(VisualGraphNode::new(
            3,
            "Material Output",
            pos2(540.0, 84.0),
            Color32::from_rgb(156, 68, 72),
            vec!["Albedo".to_owned(), "Roughness".to_owned()],
            vec![],
        ));
        state.add_link(VisualGraphLink::new(1, 0, 2, 0));
        state.add_link(VisualGraphLink::new(2, 0, 3, 0));
        state
    }

    /// Inserts a node into the canvas, replacing any existing node with the same id.
    pub fn add_node(&mut self, node: VisualGraphNode) {
        if let Some(existing) = self.nodes.iter_mut().find(|n| n.id == node.id) {
            *existing = node;
        } else {
            self.nodes.push(node);
        }
    }

    /// Removes a node and any links connected to it.
    pub fn remove_node(&mut self, id: u64) -> Option<VisualGraphNode> {
        let idx = self.nodes.iter().position(|n| n.id == id)?;
        let removed = self.nodes.remove(idx);
        self.links.retain(|l| l.from_node != id && l.to_node != id);
        if self.dragging_node == Some(id) {
            self.dragging_node = None;
        }
        if self.selected_node == Some(id) {
            self.selected_node = None;
        }
        if matches!(self.pending_link, Some((n, _)) if n == id) {
            self.pending_link = None;
        }
        Some(removed)
    }

    /// Adds a link if both endpoint nodes/pins exist, it is not a self-link, and not duplicated.
    pub fn add_link(&mut self, link: VisualGraphLink) -> bool {
        if link.from_node == link.to_node {
            return false;
        }
        let Some(from_node) = self.node(link.from_node) else {
            return false;
        };
        let Some(to_node) = self.node(link.to_node) else {
            return false;
        };
        if link.from_pin >= from_node.outputs.len() || link.to_pin >= to_node.inputs.len() {
            return false;
        }
        if self.links.contains(&link) {
            return false;
        }
        self.links.push(link);
        true
    }

    /// Looks up a node by id.
    pub fn node(&self, id: u64) -> Option<&VisualGraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Looks up a mutable node by id.
    pub fn node_mut(&mut self, id: u64) -> Option<&mut VisualGraphNode> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Moves a node to the end of the draw list so it renders on top of siblings.
    pub fn bring_to_front(&mut self, id: u64) {
        if let Some(idx) = self.nodes.iter().position(|n| n.id == id) {
            let last = self.nodes.len() - 1;
            if idx != last {
                let node = self.nodes.remove(idx);
                self.nodes.push(node);
            }
        }
    }

    /// Returns whether an input pin currently has any incoming link.
    pub fn is_input_connected(&self, node_id: u64, pin_index: usize) -> bool {
        self.links
            .iter()
            .any(|l| l.to_node == node_id && l.to_pin == pin_index)
    }

    /// Returns whether an output pin currently has any outgoing link.
    pub fn is_output_connected(&self, node_id: u64, pin_index: usize) -> bool {
        self.links
            .iter()
            .any(|l| l.from_node == node_id && l.from_pin == pin_index)
    }
}

/// Computes smooth horizontal cubic Bezier control points for a wire from `from` to `to`.
pub fn link_bezier_points(from: Pos2, to: Pos2) -> [Pos2; 4] {
    let dx = (to.x - from.x).abs();
    let tangent = (dx * 0.5).max(LINK_MIN_TANGENT);
    [
        from,
        pos2(from.x + tangent, from.y),
        pos2(to.x - tangent, to.y),
        to,
    ]
}

fn draw_dot_grid(painter: &egui::Painter, canvas_rect: Rect, pan_offset: Vec2) {
    let step = GRID_SPACING;
    let first_col = ((canvas_rect.left() - pan_offset.x) / step).floor() as i32;
    let last_col = ((canvas_rect.right() - pan_offset.x) / step).ceil() as i32;
    let first_row = ((canvas_rect.top() - pan_offset.y) / step).floor() as i32;
    let last_row = ((canvas_rect.bottom() - pan_offset.y) / step).ceil() as i32;

    for col in first_col..=last_col {
        let x = pan_offset.x + col as f32 * step;
        let major_x = col.rem_euclid(MAJOR_GRID_EVERY) == 0;
        for row in first_row..=last_row {
            let y = pan_offset.y + row as f32 * step;
            let p = pos2(x, y);
            if !canvas_rect.contains(p) {
                continue;
            }
            let is_major = major_x && row.rem_euclid(MAJOR_GRID_EVERY) == 0;
            let (radius, color) = if is_major {
                (1.7, GRID_DOT_MAJOR)
            } else {
                (1.0, GRID_DOT_MINOR)
            };
            painter.circle_filled(p, radius, color);
        }
    }
}

fn draw_link_curve(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32, width: f32) {
    let pts = link_bezier_points(from, to);
    let shadow_pts = pts.map(|p| p + vec2(0.0, 2.0));
    painter.add(CubicBezierShape::from_points_stroke(
        shadow_pts,
        false,
        Color32::TRANSPARENT,
        Stroke::new(width + 2.0, LINK_SHADOW),
    ));
    painter.add(CubicBezierShape::from_points_stroke(
        pts,
        false,
        Color32::TRANSPARENT,
        Stroke::new(width, color),
    ));
}

fn darken(color: Color32, factor: f32) -> Color32 {
    let f = factor.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (color.r() as f32 * f) as u8,
        (color.g() as f32 * f) as u8,
        (color.b() as f32 * f) as u8,
        color.a(),
    )
}

/// Renders an interactive Unreal Blueprints / Unity Shader Graph style node canvas.
pub fn show_graph_editor(ui: &mut Ui, state: &mut GraphEditorState) {
    let available = ui.available_size();
    let desired = vec2(available.x.max(200.0), available.y.max(160.0));
    let (canvas_rect, canvas_resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());

    let painter = ui.painter_at(canvas_rect);

    // Background + border + dot grid.
    painter.rect_filled(canvas_rect, CornerRadius::same(4), CANVAS_BG);
    draw_dot_grid(
        &painter,
        canvas_rect,
        canvas_rect.min.to_vec2() + state.pan_offset,
    );
    painter.rect_stroke(
        canvas_rect,
        CornerRadius::same(4),
        Stroke::new(1.0, CANVAS_BORDER),
        StrokeKind::Inside,
    );

    let origin = canvas_rect.min + state.pan_offset;
    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let primary_released = ui.input(|i| i.pointer.primary_released());

    // Handle node dragging continuation / release before painting so motion feels immediate.
    if let Some(drag_id) = state.dragging_node {
        if primary_down {
            let delta = ui.input(|i| i.pointer.delta());
            if let Some(node) = state.node_mut(drag_id) {
                node.pos += delta;
            }
        } else {
            state.dragging_node = None;
        }
    }

    // Track pin interactions across nodes.
    let mut hovered_input: Option<(u64, usize)> = None;
    let mut started_output: Option<(u64, usize)> = None;
    let mut clicked_node: Option<u64> = None;

    // Hit-test pins and headers top-to-bottom (reverse draw order).
    let base_id = ui.scope_id().with("cairn_graph_editor");
    let mut node_header_ids: Vec<(u64, Id)> = Vec::with_capacity(state.nodes.len());
    for node in &state.nodes {
        node_header_ids.push((node.id, base_id.with(("node_header", node.id))));
    }

    if let Some(ptr) = pointer_pos {
        for node in state.nodes.iter().rev() {
            for (pin_idx, _) in node.inputs.iter().enumerate() {
                let pin_pos = node.input_pin_pos(pin_idx, origin);
                if pin_pos.distance(ptr) <= NODE_PIN_HIT_RADIUS {
                    hovered_input = Some((node.id, pin_idx));
                    break;
                }
            }
            if hovered_input.is_some() {
                break;
            }
        }
    }

    // Draw links behind nodes so node cards remain crisp and legible.
    for link in &state.links {
        let Some(from_node) = state.node(link.from_node) else {
            continue;
        };
        let Some(to_node) = state.node(link.to_node) else {
            continue;
        };
        if link.from_pin >= from_node.outputs.len() || link.to_pin >= to_node.inputs.len() {
            continue;
        }
        let from_pos = from_node.output_pin_pos(link.from_pin, origin);
        let to_pos = to_node.input_pin_pos(link.to_pin, origin);
        let color = from_node.color.lerp_to_gamma(LINK_DEFAULT_COLOR, 0.35);
        draw_link_curve(&painter, from_pos, to_pos, color, 2.5);
    }

    // Draw in-progress preview wire while dragging from an output pin.
    if let (Some((from_id, from_pin)), Some(ptr)) = (state.pending_link, pointer_pos)
        && let Some(from_node) = state.node(from_id)
        && from_pin < from_node.outputs.len()
    {
        let start = from_node.output_pin_pos(from_pin, origin);
        let target = hovered_input
            .and_then(|(to_id, to_pin)| {
                state
                    .node(to_id)
                    .filter(|n| to_pin < n.inputs.len())
                    .map(|n| n.input_pin_pos(to_pin, origin))
            })
            .unwrap_or(ptr);
        draw_link_curve(&painter, start, target, LINK_PREVIEW_COLOR, 2.5);
    }

    // Render each node card and collect header drag/click interactions.
    let mut node_to_front: Option<u64> = None;
    let body_rounding = CornerRadius::same(NODE_CORNER_RADIUS);
    let header_rounding = CornerRadius {
        nw: NODE_CORNER_RADIUS,
        ne: NODE_CORNER_RADIUS,
        sw: 0,
        se: 0,
    };

    for (idx, node) in state.nodes.iter().enumerate() {
        let rect = node.rect(origin);
        let header_rect = node.header_rect(origin);
        let is_selected = state.selected_node == Some(node.id);
        let is_dragging = state.dragging_node == Some(node.id);

        // Soft drop shadow.
        painter.rect_filled(rect.translate(vec2(0.0, 3.0)), body_rounding, NODE_SHADOW);

        // Card body.
        painter.rect_filled(rect, body_rounding, NODE_BODY_BG);

        // Header bar (tinted gradient-like two-band header).
        painter.rect_filled(header_rect, header_rounding, darken(node.color, 0.88));
        let accent_line = Rect::from_min_size(
            pos2(header_rect.left(), header_rect.bottom() - 1.5),
            vec2(header_rect.width(), 1.5),
        );
        painter.rect_filled(accent_line, CornerRadius::ZERO, node.color);

        // Header title.
        painter.text(
            pos2(header_rect.left() + 10.0, header_rect.center().y),
            Align2::LEFT_CENTER,
            &node.title,
            FontId::proportional(12.5),
            NODE_TITLE_FG,
        );

        // Card border.
        let border_color = if is_selected || is_dragging {
            NODE_BORDER_SELECTED
        } else {
            NODE_BORDER
        };
        let border_width = if is_selected || is_dragging { 1.5 } else { 1.0 };
        painter.rect_stroke(
            rect,
            body_rounding,
            Stroke::new(border_width, border_color),
            StrokeKind::Inside,
        );

        // Input pins (left edge).
        for (pin_idx, label) in node.inputs.iter().enumerate() {
            let p = node.input_pin_pos(pin_idx, origin);
            let connected = state.is_input_connected(node.id, pin_idx);
            let is_hovered = hovered_input == Some((node.id, pin_idx));
            let radius = if is_hovered {
                NODE_PIN_RADIUS + 1.5
            } else {
                NODE_PIN_RADIUS
            };
            let fill = if connected || is_hovered {
                node.color
            } else {
                CANVAS_BG
            };
            let stroke_color = if is_hovered {
                Color32::WHITE
            } else {
                node.color
            };
            painter.circle_filled(p, radius, fill);
            painter.circle_stroke(p, radius, Stroke::new(1.5, stroke_color));
            painter.text(
                pos2(p.x + NODE_PIN_RADIUS + 7.0, p.y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(11.0),
                NODE_PIN_LABEL_FG,
            );
        }

        // Output pins (right edge).
        for (pin_idx, label) in node.outputs.iter().enumerate() {
            let p = node.output_pin_pos(pin_idx, origin);
            let connected = state.is_output_connected(node.id, pin_idx);
            let pin_hit_rect = Rect::from_center_size(p, Vec2::splat(NODE_PIN_HIT_RADIUS * 2.0));
            let pin_resp = ui.interact(
                pin_hit_rect,
                base_id.with(("out_pin", node.id, pin_idx)),
                Sense::drag(),
            );
            let is_hovered = pin_resp.hovered() || state.pending_link == Some((node.id, pin_idx));
            let radius = if is_hovered {
                NODE_PIN_RADIUS + 1.5
            } else {
                NODE_PIN_RADIUS
            };
            let fill = if connected || is_hovered {
                node.color
            } else {
                CANVAS_BG
            };
            let stroke_color = if is_hovered {
                Color32::WHITE
            } else {
                node.color
            };
            painter.circle_filled(p, radius, fill);
            painter.circle_stroke(p, radius, Stroke::new(1.5, stroke_color));
            painter.text(
                pos2(p.x - NODE_PIN_RADIUS - 7.0, p.y),
                Align2::RIGHT_CENTER,
                label,
                FontId::proportional(11.0),
                NODE_PIN_LABEL_FG,
            );
            if pin_resp.drag_started() {
                started_output = Some((node.id, pin_idx));
            }
        }

        // Header drag interaction for moving nodes.
        let header_resp = ui.interact(header_rect, node_header_ids[idx].1, Sense::click_and_drag());
        if header_resp.drag_started() && state.pending_link.is_none() && started_output.is_none() {
            state.dragging_node = Some(node.id);
            state.selected_node = Some(node.id);
            node_to_front = Some(node.id);
        } else if header_resp.clicked() {
            clicked_node = Some(node.id);
        }
    }

    if let Some((from_id, from_pin)) = started_output {
        state.pending_link = Some((from_id, from_pin));
        state.dragging_node = None;
    }

    if let Some(id) = clicked_node {
        state.selected_node = Some(id);
        node_to_front = Some(id);
    }

    if let Some(id) = node_to_front {
        state.bring_to_front(id);
    }

    // Complete or cancel pending link on mouse release.
    if primary_released
        && let Some((from_id, from_pin)) = state.pending_link.take()
        && let Some((to_id, to_pin)) = hovered_input
    {
        state.add_link(VisualGraphLink::new(from_id, from_pin, to_id, to_pin));
    }

    // Canvas panning (middle mouse anywhere or primary drag on empty background).
    let pan_with_middle = canvas_resp.dragged_by(egui::PointerButton::Middle);
    let pan_with_empty_primary = canvas_resp.dragged_by(egui::PointerButton::Primary)
        && state.dragging_node.is_none()
        && state.pending_link.is_none();
    if pan_with_middle || pan_with_empty_primary {
        state.pan_offset += canvas_resp.drag_delta();
    }

    // Clear selection when clicking empty canvas background.
    if canvas_resp.clicked() && clicked_node.is_none() && state.dragging_node.is_none() {
        state.selected_node = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_graph_has_expected_nodes_and_links() {
        let state = GraphEditorState::with_sample_graph();
        assert_eq!(state.nodes.len(), 3);
        assert_eq!(state.links.len(), 2);
        assert!(state.is_output_connected(1, 0));
        assert!(state.is_input_connected(2, 0));
        assert!(!state.is_input_connected(2, 1));
        assert!(state.is_input_connected(3, 0));
    }

    #[test]
    fn add_link_validates_endpoints_self_links_and_duplicates() {
        let mut state = GraphEditorState::new();
        state.add_node(VisualGraphNode::new(
            1,
            "A",
            pos2(0.0, 0.0),
            Color32::RED,
            vec!["in".to_owned()],
            vec!["out".to_owned()],
        ));
        state.add_node(VisualGraphNode::new(
            2,
            "B",
            pos2(200.0, 0.0),
            Color32::BLUE,
            vec!["in".to_owned()],
            vec![],
        ));

        // Self-link rejected.
        assert!(!state.add_link(VisualGraphLink::new(1, 0, 1, 0)));
        // Missing node / out-of-range pin rejected.
        assert!(!state.add_link(VisualGraphLink::new(1, 0, 99, 0)));
        assert!(!state.add_link(VisualGraphLink::new(1, 2, 2, 0)));
        assert!(!state.add_link(VisualGraphLink::new(1, 0, 2, 1)));

        // Valid link succeeds once, duplicate rejected.
        assert!(state.add_link(VisualGraphLink::new(1, 0, 2, 0)));
        assert!(!state.add_link(VisualGraphLink::new(1, 0, 2, 0)));
        assert_eq!(state.links.len(), 1);
    }

    #[test]
    fn remove_node_cleans_links_and_active_state() {
        let mut state = GraphEditorState::with_sample_graph();
        state.dragging_node = Some(2);
        state.selected_node = Some(2);
        state.pending_link = Some((2, 0));

        let removed = state.remove_node(2);
        assert!(removed.is_some());
        assert_eq!(state.nodes.len(), 2);
        assert!(state.links.is_empty());
        assert_eq!(state.dragging_node, None);
        assert_eq!(state.selected_node, None);
        assert_eq!(state.pending_link, None);
    }

    #[test]
    fn bring_to_front_moves_node_to_end() {
        let mut state = GraphEditorState::with_sample_graph();
        assert_eq!(state.nodes.last().map(|n| n.id), Some(3));
        state.bring_to_front(1);
        assert_eq!(state.nodes.last().map(|n| n.id), Some(1));
    }

    #[test]
    fn pin_positions_sit_on_left_and_right_edges() {
        let node = VisualGraphNode::new(
            10,
            "Test",
            pos2(100.0, 50.0),
            Color32::GREEN,
            vec!["A".to_owned(), "B".to_owned()],
            vec!["Out".to_owned()],
        );
        let origin = pos2(20.0, 10.0);
        let rect = node.rect(origin);
        let in0 = node.input_pin_pos(0, origin);
        let in1 = node.input_pin_pos(1, origin);
        let out0 = node.output_pin_pos(0, origin);

        assert!((in0.x - rect.left()).abs() < f32::EPSILON);
        assert!((out0.x - rect.right()).abs() < f32::EPSILON);
        assert!(in1.y > in0.y);
        assert!((in0.y - out0.y).abs() < f32::EPSILON);
    }

    #[test]
    fn bezier_control_points_preserve_endpoints_and_horizontal_tangents() {
        let from = pos2(10.0, 20.0);
        let to = pos2(210.0, 120.0);
        let pts = link_bezier_points(from, to);

        assert_eq!(pts[0], from);
        assert_eq!(pts[3], to);
        assert!(pts[1].x > pts[0].x);
        assert!(pts[2].x < pts[3].x);
        assert_eq!(pts[1].y, from.y);
        assert_eq!(pts[2].y, to.y);
    }

    #[test]
    fn show_graph_editor_renders_without_panicking() {
        let ctx = egui::Context::default();
        let mut state = GraphEditorState::with_sample_graph();
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0))),
            ..Default::default()
        };

        let mut output = ctx.run_ui(raw_input, |ui| {
            show_graph_editor(ui, &mut state);
        });
        output.textures_delta.clear();

        assert!(!output.shapes.is_empty());
    }
}
