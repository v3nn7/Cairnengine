//! Pure-Rust visual scripting node graph editor view-model.
//!
//! Provides UI-agnostic state and operations for editing directed node graphs:
//! viewport pan/zoom transforms, marquee box-selection, typed pin wiring with
//! cycle detection, clipboard copy/paste (including JSON interchange), and
//! layout/topology statistics.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Unique identifier for a node in a [`GraphEditorModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GraphNodeId(pub u64);

/// Unique identifier for a pin belonging to a [`GraphNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GraphPinId(pub u64);

/// Unique identifier for a directed link between two pins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GraphLinkId(pub u64);

/// Direction of a pin on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinDirection {
    /// Receives incoming links.
    Input,
    /// Emits outgoing links.
    Output,
}

/// Value or control-flow type carried by a node pin.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinType {
    /// Execution control-flow pin. Only compatible with other [`PinType::Exec`] pins.
    Exec,
    /// Boolean scalar value.
    Bool,
    /// Signed integer scalar value.
    Int,
    /// Floating-point scalar value.
    Float,
    /// UTF-8 string value.
    String,
    /// 2D vector value.
    Vec2,
    /// 3D vector value.
    Vec3,
    /// Scene entity handle.
    Entity,
    /// Wildcard data pin compatible with any non-[`PinType::Exec`] type.
    Any,
    /// User-defined named type.
    Custom(String),
}

impl PinType {
    /// Returns whether this pin type can legally connect to `other`.
    ///
    /// [`PinType::Exec`] pins only connect to other `Exec` pins.
    /// [`PinType::Any`] matches any non-`Exec` type.
    #[must_use]
    pub fn is_compatible_with(&self, other: &Self) -> bool {
        if self == other {
            return true;
        }
        match (self, other) {
            (Self::Exec, _) | (_, Self::Exec) => false,
            (Self::Any, _) | (_, Self::Any) => true,
            _ => false,
        }
    }
}

impl fmt::Display for PinType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exec => f.write_str("Exec"),
            Self::Bool => f.write_str("Bool"),
            Self::Int => f.write_str("Int"),
            Self::Float => f.write_str("Float"),
            Self::String => f.write_str("String"),
            Self::Vec2 => f.write_str("Vec2"),
            Self::Vec3 => f.write_str("Vec3"),
            Self::Entity => f.write_str("Entity"),
            Self::Any => f.write_str("Any"),
            Self::Custom(name) => f.write_str(name),
        }
    }
}

/// Specification used to create a pin when inserting a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinSpec {
    /// Display label for the pin.
    pub name: String,
    /// Input or output direction.
    pub direction: PinDirection,
    /// Data or control-flow type.
    pub pin_type: PinType,
    /// Whether this pin accepts multiple simultaneous links.
    pub allow_multiple_links: bool,
}

impl PinSpec {
    /// Creates a new pin specification with default multiplicity rules:
    /// data inputs and exec outputs are single-link; data outputs and exec inputs allow multiple.
    #[must_use]
    pub fn new(name: impl Into<String>, direction: PinDirection, pin_type: PinType) -> Self {
        let allow_multiple_links =
            matches!(
                (direction, &pin_type),
                (PinDirection::Output, t) if *t != PinType::Exec
            ) || matches!((direction, &pin_type), (PinDirection::Input, PinType::Exec));
        Self {
            name: name.into(),
            direction,
            pin_type,
            allow_multiple_links,
        }
    }

    /// Overrides whether the pin accepts multiple simultaneous links.
    #[must_use]
    pub fn with_multi_link(mut self, allow: bool) -> Self {
        self.allow_multiple_links = allow;
        self
    }
}

/// A connection point attached to a [`GraphNode`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphPin {
    /// Unique identifier for this pin.
    pub id: GraphPinId,
    /// Display label for the pin.
    pub name: String,
    /// Input or output direction.
    pub direction: PinDirection,
    /// Data or control-flow type.
    pub pin_type: PinType,
    /// Whether this pin permits more than one link.
    pub allow_multiple_links: bool,
}

/// A node in the visual scripting graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    /// Unique identifier for this node.
    pub id: GraphNodeId,
    /// Display title shown in the node header.
    pub title: String,
    /// Optional grouping category (e.g. `"Math"`, `"Flow"`, `"Scene"`).
    pub category: String,
    /// Top-left position in canvas coordinates.
    pub position: Vec2,
    /// Bounding dimensions in canvas coordinates.
    pub size: Vec2,
    /// Pins owned by this node.
    pub pins: Vec<GraphPin>,
    /// Whether the node body is collapsed in the UI.
    pub collapsed: bool,
}

impl GraphNode {
    /// Default node size used when none is specified.
    pub const DEFAULT_SIZE: Vec2 = Vec2::new(180.0, 96.0);

    /// Returns the axis-aligned bounding box `(min, max)` of this node in canvas space.
    #[must_use]
    pub fn bounds(&self) -> (Vec2, Vec2) {
        (self.position, self.position + self.size)
    }

    /// Returns a reference to the pin with `pin_id`, if present on this node.
    #[must_use]
    pub fn pin(&self, pin_id: GraphPinId) -> Option<&GraphPin> {
        self.pins.iter().find(|p| p.id == pin_id)
    }

    /// Returns an iterator over this node's input pins.
    pub fn input_pins(&self) -> impl Iterator<Item = &GraphPin> {
        self.pins
            .iter()
            .filter(|p| p.direction == PinDirection::Input)
    }

    /// Returns an iterator over this node's output pins.
    pub fn output_pins(&self) -> impl Iterator<Item = &GraphPin> {
        self.pins
            .iter()
            .filter(|p| p.direction == PinDirection::Output)
    }
}

/// A directed edge connecting an output pin on one node to an input pin on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphLink {
    /// Unique identifier for this link.
    pub id: GraphLinkId,
    /// Source node ID (owns `from_pin`).
    pub from_node: GraphNodeId,
    /// Source output pin ID.
    pub from_pin: GraphPinId,
    /// Destination node ID (owns `to_pin`).
    pub to_node: GraphNodeId,
    /// Destination input pin ID.
    pub to_pin: GraphPinId,
}

/// Camera state mapping between screen space and graph canvas space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GraphViewport {
    /// Translation offset in screen pixels applied after scaling.
    pub pan: Vec2,
    /// Uniform scale factor (`1.0` = 100%).
    pub zoom: f32,
    /// Minimum allowed zoom factor.
    pub min_zoom: f32,
    /// Maximum allowed zoom factor.
    pub max_zoom: f32,
}

impl Default for GraphViewport {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.0,
            min_zoom: 0.1,
            max_zoom: 4.0,
        }
    }
}

impl GraphViewport {
    /// Converts a point in screen space to canvas space.
    #[must_use]
    pub fn screen_to_canvas(&self, screen_pos: Vec2) -> Vec2 {
        (screen_pos - self.pan) / self.zoom
    }

    /// Converts a point in canvas space to screen space.
    #[must_use]
    pub fn canvas_to_screen(&self, canvas_pos: Vec2) -> Vec2 {
        canvas_pos * self.zoom + self.pan
    }

    /// Pans the viewport by a delta measured in screen pixels.
    pub fn pan_by(&mut self, screen_delta: Vec2) {
        self.pan += screen_delta;
    }

    /// Multiplies the zoom by `factor`, keeping `screen_anchor` stationary in canvas space.
    ///
    /// Non-positive or non-finite factors are ignored.
    pub fn zoom_at(&mut self, factor: f32, screen_anchor: Vec2) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor_canvas = self.screen_to_canvas(screen_anchor);
        let new_zoom = (self.zoom * factor).clamp(self.min_zoom, self.max_zoom);
        self.zoom = new_zoom;
        self.pan = screen_anchor - anchor_canvas * self.zoom;
    }

    /// Fits the given canvas-space rectangle into `viewport_size` with symmetric `padding`.
    pub fn frame_bounds(&mut self, min: Vec2, max: Vec2, viewport_size: Vec2, padding: f32) {
        let content = (max - min).max(Vec2::splat(1.0));
        let available = (viewport_size - Vec2::splat(padding * 2.0)).max(Vec2::splat(1.0));
        let zoom_x = available.x / content.x;
        let zoom_y = available.y / content.y;
        self.zoom = zoom_x.min(zoom_y).clamp(self.min_zoom, self.max_zoom);
        let center = (min + max) * 0.5;
        self.pan = viewport_size * 0.5 - center * self.zoom;
    }

    /// Resets pan to origin and zoom to `1.0`.
    pub fn reset(&mut self) {
        self.pan = Vec2::ZERO;
        self.zoom = 1.0;
    }
}

/// Active marquee box-selection state in canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoxSelectState {
    /// Anchor corner where dragging started (canvas space).
    pub start_canvas: Vec2,
    /// Current corner of the marquee (canvas space).
    pub current_canvas: Vec2,
    /// If true, selection adds to the existing set rather than replacing it.
    pub additive: bool,
}

impl BoxSelectState {
    /// Returns the normalized `(min, max)` corners of the selection rectangle.
    #[must_use]
    pub fn bounds(&self) -> (Vec2, Vec2) {
        (
            self.start_canvas.min(self.current_canvas),
            self.start_canvas.max(self.current_canvas),
        )
    }

    /// Returns whether this marquee rectangle overlaps the axis-aligned box `(min, max)`.
    #[must_use]
    pub fn intersects_rect(&self, min: Vec2, max: Vec2) -> bool {
        let (bmin, bmax) = self.bounds();
        bmin.x <= max.x && bmax.x >= min.x && bmin.y <= max.y && bmax.y >= min.y
    }
}

/// Active drag-to-wire pin connection state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingConnection {
    /// Node owning the pin where the drag began.
    pub start_node: GraphNodeId,
    /// Pin where the drag began.
    pub start_pin: GraphPinId,
    /// Direction of the start pin.
    pub direction: PinDirection,
    /// Type of the start pin.
    pub pin_type: PinType,
    /// Current cursor position in canvas space.
    pub cursor_canvas: Vec2,
}

/// Serializable snapshot of copied nodes and their internal links.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphClipboard {
    /// Copied nodes with positions relative to the copied selection's origin (`min`).
    pub nodes: Vec<GraphNode>,
    /// Links whose endpoints both reside inside `nodes`.
    pub links: Vec<GraphLink>,
    /// Original top-left corner of the copied selection in canvas space.
    pub origin: Vec2,
}

impl GraphClipboard {
    /// Serializes this clipboard snapshot to a JSON string.
    pub fn to_json(&self) -> Result<String, GraphError> {
        serde_json::to_string(self).map_err(|e| GraphError::InvalidClipboard(e.to_string()))
    }

    /// Deserializes a clipboard snapshot from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, GraphError> {
        serde_json::from_str(json).map_err(|e| GraphError::InvalidClipboard(e.to_string()))
    }
}

/// Error returned by graph editing operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphError {
    /// A referenced node does not exist in the graph.
    NodeNotFound(GraphNodeId),
    /// A referenced pin does not exist on the given node.
    PinNotFound(GraphNodeId, GraphPinId),
    /// Attempted to connect a node to itself.
    SelfLoop(GraphNodeId),
    /// Attempted to connect two input pins or two output pins.
    SameDirection(PinDirection),
    /// The two pins have incompatible types.
    TypeMismatch {
        /// Type of the output pin.
        from: PinType,
        /// Type of the input pin.
        to: PinType,
    },
    /// Connecting the two pins would introduce a directed cycle.
    CycleDetected,
    /// An identical link between these pins already exists.
    DuplicateLink,
    /// A single-link pin already has a link attached.
    PinAlreadyLinked(GraphPinId),
    /// Clipboard JSON could not be serialized or parsed.
    InvalidClipboard(String),
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeNotFound(id) => write!(f, "node {} not found", id.0),
            Self::PinNotFound(nid, pid) => write!(f, "pin {} not found on node {}", pid.0, nid.0),
            Self::SelfLoop(id) => write!(f, "cannot link node {} to itself", id.0),
            Self::SameDirection(dir) => write!(f, "cannot link two {dir:?} pins"),
            Self::TypeMismatch { from, to } => write!(f, "incompatible pin types: {from} -> {to}"),
            Self::CycleDetected => f.write_str("link would introduce a cycle"),
            Self::DuplicateLink => f.write_str("link already exists"),
            Self::PinAlreadyLinked(pid) => write!(f, "pin {} already has a link", pid.0),
            Self::InvalidClipboard(msg) => write!(f, "invalid clipboard data: {msg}"),
        }
    }
}

impl std::error::Error for GraphError {}

/// Summary statistics describing graph topology and canvas layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphLayoutStats {
    /// Total number of nodes.
    pub node_count: usize,
    /// Total number of directed links.
    pub link_count: usize,
    /// Total number of pins across all nodes.
    pub pin_count: usize,
    /// Number of currently selected nodes.
    pub selected_node_count: usize,
    /// Number of currently selected links.
    pub selected_link_count: usize,
    /// Minimum corner of all node bounds, or `None` if the graph is empty.
    pub bounds_min: Option<Vec2>,
    /// Maximum corner of all node bounds, or `None` if the graph is empty.
    pub bounds_max: Option<Vec2>,
    /// Extent (`bounds_max - bounds_min`), or `Vec2::ZERO` if empty.
    pub bounds_size: Vec2,
    /// Number of nodes with no incoming links.
    pub root_count: usize,
    /// Number of nodes with no outgoing links.
    pub leaf_count: usize,
    /// Number of nodes with neither incoming nor outgoing links.
    pub isolated_count: usize,
    /// Mean total degree (in + out links) per node, or `0.0` if empty.
    pub average_degree: f32,
    /// Longest directed path length in edges (0 if empty or cyclic).
    pub max_depth: usize,
    /// Whether the graph contains a directed cycle.
    pub has_cycle: bool,
}

/// Pure-Rust editor view-model for a visual scripting node graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEditorModel {
    nodes: BTreeMap<GraphNodeId, GraphNode>,
    links: BTreeMap<GraphLinkId, GraphLink>,
    selected_nodes: BTreeSet<GraphNodeId>,
    selected_links: BTreeSet<GraphLinkId>,
    /// Viewport pan/zoom camera state.
    pub viewport: GraphViewport,
    /// Active marquee box-selection state, if dragging.
    pub box_select: Option<BoxSelectState>,
    /// Active drag-to-wire pin connection state, if dragging.
    pub pending_connection: Option<PendingConnection>,
    /// Most recent clipboard snapshot from copy/cut/import.
    pub clipboard: Option<GraphClipboard>,
    /// Optional grid cell size used when snapping moved nodes.
    pub snap_to_grid: Option<f32>,
    next_node_id: u64,
    next_pin_id: u64,
    next_link_id: u64,
}

impl Default for GraphEditorModel {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphEditorModel {
    /// Creates an empty graph editor model with default viewport settings.
    #[must_use]
    pub fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            links: BTreeMap::new(),
            selected_nodes: BTreeSet::new(),
            selected_links: BTreeSet::new(),
            viewport: GraphViewport::default(),
            box_select: None,
            pending_connection: None,
            clipboard: None,
            snap_to_grid: None,
            next_node_id: 1,
            next_pin_id: 1,
            next_link_id: 1,
        }
    }

    fn alloc_node_id(&mut self) -> GraphNodeId {
        let id = GraphNodeId(self.next_node_id);
        self.next_node_id += 1;
        id
    }

    fn alloc_pin_id(&mut self) -> GraphPinId {
        let id = GraphPinId(self.next_pin_id);
        self.next_pin_id += 1;
        id
    }

    fn alloc_link_id(&mut self) -> GraphLinkId {
        let id = GraphLinkId(self.next_link_id);
        self.next_link_id += 1;
        id
    }

    fn snap_position(&self, pos: Vec2) -> Vec2 {
        match self.snap_to_grid {
            Some(step) if step > 0.0 && step.is_finite() => (pos / step).round() * step,
            _ => pos,
        }
    }

    /// Returns a read-only map of all nodes in deterministic ID order.
    #[must_use]
    pub fn nodes(&self) -> &BTreeMap<GraphNodeId, GraphNode> {
        &self.nodes
    }

    /// Returns a read-only map of all links in deterministic ID order.
    #[must_use]
    pub fn links(&self) -> &BTreeMap<GraphLinkId, GraphLink> {
        &self.links
    }

    /// Returns the currently selected node IDs.
    #[must_use]
    pub fn selected_nodes(&self) -> &BTreeSet<GraphNodeId> {
        &self.selected_nodes
    }

    /// Returns the currently selected link IDs.
    #[must_use]
    pub fn selected_links(&self) -> &BTreeSet<GraphLinkId> {
        &self.selected_links
    }

    /// Looks up a node by ID.
    #[must_use]
    pub fn get_node(&self, id: GraphNodeId) -> Option<&GraphNode> {
        self.nodes.get(&id)
    }

    /// Looks up a node mutably by ID.
    pub fn get_node_mut(&mut self, id: GraphNodeId) -> Option<&mut GraphNode> {
        self.nodes.get_mut(&id)
    }

    /// Looks up a pin by its node and pin IDs.
    #[must_use]
    pub fn get_pin(&self, node_id: GraphNodeId, pin_id: GraphPinId) -> Option<&GraphPin> {
        self.nodes.get(&node_id).and_then(|n| n.pin(pin_id))
    }

    /// Inserts a new node with the given title, category, position, and pin specifications.
    pub fn add_node(
        &mut self,
        title: impl Into<String>,
        category: impl Into<String>,
        position: Vec2,
        pin_specs: impl IntoIterator<Item = PinSpec>,
    ) -> GraphNodeId {
        let id = self.alloc_node_id();
        let pins = pin_specs
            .into_iter()
            .map(|spec| {
                let pin_id = self.alloc_pin_id();
                GraphPin {
                    id: pin_id,
                    name: spec.name,
                    direction: spec.direction,
                    pin_type: spec.pin_type,
                    allow_multiple_links: spec.allow_multiple_links,
                }
            })
            .collect();
        let node = GraphNode {
            id,
            title: title.into(),
            category: category.into(),
            position: self.snap_position(position),
            size: GraphNode::DEFAULT_SIZE,
            pins,
            collapsed: false,
        };
        self.nodes.insert(id, node);
        id
    }

    /// Adds a pin to an existing node and returns its newly allocated [`GraphPinId`].
    pub fn add_pin_to_node(
        &mut self,
        node_id: GraphNodeId,
        spec: PinSpec,
    ) -> Result<GraphPinId, GraphError> {
        if !self.nodes.contains_key(&node_id) {
            return Err(GraphError::NodeNotFound(node_id));
        }
        let pin_id = self.alloc_pin_id();
        if let Some(node) = self.nodes.get_mut(&node_id) {
            node.pins.push(GraphPin {
                id: pin_id,
                name: spec.name,
                direction: spec.direction,
                pin_type: spec.pin_type,
                allow_multiple_links: spec.allow_multiple_links,
            });
        }
        Ok(pin_id)
    }

    /// Removes a node along with all links attached to it and clears it from selection.
    pub fn remove_node(&mut self, node_id: GraphNodeId) -> Option<GraphNode> {
        let removed = self.nodes.remove(&node_id)?;
        self.selected_nodes.remove(&node_id);
        let removed_links: Vec<GraphLinkId> = self
            .links
            .iter()
            .filter(|(_, link)| link.from_node == node_id || link.to_node == node_id)
            .map(|(&id, _)| id)
            .collect();
        for link_id in removed_links {
            self.links.remove(&link_id);
            self.selected_links.remove(&link_id);
        }
        if self
            .pending_connection
            .as_ref()
            .is_some_and(|p| p.start_node == node_id)
        {
            self.pending_connection = None;
        }
        Some(removed)
    }

    /// Sets a node's canvas position, applying `snap_to_grid` when configured.
    pub fn move_node(&mut self, node_id: GraphNodeId, new_position: Vec2) -> bool {
        let snapped = self.snap_position(new_position);
        if let Some(node) = self.nodes.get_mut(&node_id) {
            node.position = snapped;
            true
        } else {
            false
        }
    }

    /// Translates all currently selected nodes by `canvas_delta`.
    pub fn move_selected_nodes(&mut self, canvas_delta: Vec2) {
        let ids: Vec<GraphNodeId> = self.selected_nodes.iter().copied().collect();
        for id in ids {
            if let Some(current) = self.nodes.get(&id).map(|n| n.position) {
                let snapped = self.snap_position(current + canvas_delta);
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.position = snapped;
                }
            }
        }
    }

    /// Selects a node. When `additive` is false, existing selection is replaced.
    pub fn select_node(&mut self, node_id: GraphNodeId, additive: bool) -> bool {
        if !self.nodes.contains_key(&node_id) {
            return false;
        }
        if !additive {
            self.selected_nodes.clear();
            self.selected_links.clear();
        }
        self.selected_nodes.insert(node_id);
        true
    }

    /// Deselects a single node.
    pub fn deselect_node(&mut self, node_id: GraphNodeId) {
        self.selected_nodes.remove(&node_id);
    }

    /// Selects a link. When `additive` is false, existing selection is replaced.
    pub fn select_link(&mut self, link_id: GraphLinkId, additive: bool) -> bool {
        if !self.links.contains_key(&link_id) {
            return false;
        }
        if !additive {
            self.selected_nodes.clear();
            self.selected_links.clear();
        }
        self.selected_links.insert(link_id);
        true
    }

    /// Clears all node and link selections.
    pub fn clear_selection(&mut self) {
        self.selected_nodes.clear();
        self.selected_links.clear();
    }

    /// Selects every node in the graph.
    pub fn select_all(&mut self) {
        self.selected_nodes = self.nodes.keys().copied().collect();
    }

    /// Starts a marquee box-selection from a screen-space cursor position.
    pub fn begin_box_select(&mut self, screen_pos: Vec2, additive: bool) {
        let canvas_pos = self.viewport.screen_to_canvas(screen_pos);
        self.box_select = Some(BoxSelectState {
            start_canvas: canvas_pos,
            current_canvas: canvas_pos,
            additive,
        });
    }

    /// Updates the active marquee box-selection corner from a screen-space position.
    pub fn update_box_select(&mut self, screen_pos: Vec2) {
        let canvas_pos = self.viewport.screen_to_canvas(screen_pos);
        if let Some(state) = self.box_select.as_mut() {
            state.current_canvas = canvas_pos;
        }
    }

    /// Finalizes the active marquee box-selection and returns the number of newly matched nodes.
    pub fn finish_box_select(&mut self) -> usize {
        let Some(state) = self.box_select.take() else {
            return 0;
        };
        if !state.additive {
            self.selected_nodes.clear();
            self.selected_links.clear();
        }
        let mut matched = 0usize;
        for (&id, node) in &self.nodes {
            let (min, max) = node.bounds();
            if state.intersects_rect(min, max) {
                self.selected_nodes.insert(id);
                matched += 1;
            }
        }
        matched
    }

    /// Cancels any active marquee box-selection without modifying selection state.
    pub fn cancel_box_select(&mut self) {
        self.box_select = None;
    }

    /// Begins dragging a new wire from `(node_id, pin_id)`.
    pub fn begin_connection(
        &mut self,
        node_id: GraphNodeId,
        pin_id: GraphPinId,
        cursor_canvas: Vec2,
    ) -> Result<(), GraphError> {
        let node = self
            .nodes
            .get(&node_id)
            .ok_or(GraphError::NodeNotFound(node_id))?;
        let pin = node
            .pin(pin_id)
            .ok_or(GraphError::PinNotFound(node_id, pin_id))?;
        self.pending_connection = Some(PendingConnection {
            start_node: node_id,
            start_pin: pin_id,
            direction: pin.direction,
            pin_type: pin.pin_type.clone(),
            cursor_canvas,
        });
        Ok(())
    }

    /// Updates the free end of the active drag-to-wire preview.
    pub fn update_connection_cursor(&mut self, cursor_canvas: Vec2) {
        if let Some(pending) = self.pending_connection.as_mut() {
            pending.cursor_canvas = cursor_canvas;
        }
    }

    /// Cancels any active drag-to-wire interaction.
    pub fn cancel_connection(&mut self) {
        self.pending_connection = None;
    }

    /// Completes the active drag-to-wire interaction on `(target_node, target_pin)`.
    ///
    /// Clears [`Self::pending_connection`] whether wiring succeeds or fails.
    pub fn complete_connection(
        &mut self,
        target_node: GraphNodeId,
        target_pin: GraphPinId,
    ) -> Result<GraphLinkId, GraphError> {
        let pending = self
            .pending_connection
            .take()
            .ok_or(GraphError::PinNotFound(target_node, target_pin))?;
        self.connect(
            pending.start_node,
            pending.start_pin,
            target_node,
            target_pin,
        )
    }

    /// Normalizes a pair of pin endpoints so the first is always `Output` and the second `Input`.
    fn normalize_endpoints(
        &self,
        a_node: GraphNodeId,
        a_pin: GraphPinId,
        b_node: GraphNodeId,
        b_pin: GraphPinId,
    ) -> Result<(GraphNodeId, GraphPinId, GraphNodeId, GraphPinId), GraphError> {
        let node_a = self
            .nodes
            .get(&a_node)
            .ok_or(GraphError::NodeNotFound(a_node))?;
        let pin_a = node_a
            .pin(a_pin)
            .ok_or(GraphError::PinNotFound(a_node, a_pin))?;
        let node_b = self
            .nodes
            .get(&b_node)
            .ok_or(GraphError::NodeNotFound(b_node))?;
        let pin_b = node_b
            .pin(b_pin)
            .ok_or(GraphError::PinNotFound(b_node, b_pin))?;

        if a_node == b_node {
            return Err(GraphError::SelfLoop(a_node));
        }

        if pin_a.direction == pin_b.direction {
            return Err(GraphError::SameDirection(pin_a.direction));
        }

        let (from_node, from_pin, from_meta, to_node, to_pin, to_meta) =
            if pin_a.direction == PinDirection::Output {
                (a_node, a_pin, pin_a, b_node, b_pin, pin_b)
            } else {
                (b_node, b_pin, pin_b, a_node, a_pin, pin_a)
            };

        if !from_meta.pin_type.is_compatible_with(&to_meta.pin_type) {
            return Err(GraphError::TypeMismatch {
                from: from_meta.pin_type.clone(),
                to: to_meta.pin_type.clone(),
            });
        }

        if self.links.values().any(|l| {
            l.from_node == from_node
                && l.from_pin == from_pin
                && l.to_node == to_node
                && l.to_pin == to_pin
        }) {
            return Err(GraphError::DuplicateLink);
        }

        if !from_meta.allow_multiple_links && self.links.values().any(|l| l.from_pin == from_pin) {
            return Err(GraphError::PinAlreadyLinked(from_pin));
        }

        if !to_meta.allow_multiple_links && self.links.values().any(|l| l.to_pin == to_pin) {
            return Err(GraphError::PinAlreadyLinked(to_pin));
        }

        if self.would_create_cycle(from_node, to_node) {
            return Err(GraphError::CycleDetected);
        }

        Ok((from_node, from_pin, to_node, to_pin))
    }

    /// Validates whether two pins can be linked without mutating the graph.
    ///
    /// Endpoints may be supplied in either `(output, input)` or `(input, output)` order.
    pub fn can_connect(
        &self,
        a_node: GraphNodeId,
        a_pin: GraphPinId,
        b_node: GraphNodeId,
        b_pin: GraphPinId,
    ) -> Result<(), GraphError> {
        self.normalize_endpoints(a_node, a_pin, b_node, b_pin)
            .map(|_| ())
    }

    /// Creates a directed link between two compatible pins after checking multiplicity and cycles.
    ///
    /// Endpoints may be supplied in either `(output, input)` or `(input, output)` order.
    pub fn connect(
        &mut self,
        a_node: GraphNodeId,
        a_pin: GraphPinId,
        b_node: GraphNodeId,
        b_pin: GraphPinId,
    ) -> Result<GraphLinkId, GraphError> {
        let (from_node, from_pin, to_node, to_pin) =
            self.normalize_endpoints(a_node, a_pin, b_node, b_pin)?;
        let id = self.alloc_link_id();
        self.links.insert(
            id,
            GraphLink {
                id,
                from_node,
                from_pin,
                to_node,
                to_pin,
            },
        );
        Ok(id)
    }

    /// Removes a link by ID and returns it if it existed.
    pub fn disconnect(&mut self, link_id: GraphLinkId) -> Option<GraphLink> {
        self.selected_links.remove(&link_id);
        self.links.remove(&link_id)
    }

    /// Returns true if adding a directed edge `from_node -> to_node` would create a cycle.
    #[must_use]
    pub fn would_create_cycle(&self, from_node: GraphNodeId, to_node: GraphNodeId) -> bool {
        if from_node == to_node {
            return true;
        }
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        visited.insert(to_node);
        queue.push_back(to_node);

        while let Some(current) = queue.pop_front() {
            for link in self.links.values() {
                if link.from_node == current {
                    if link.to_node == from_node {
                        return true;
                    }
                    if visited.insert(link.to_node) {
                        queue.push_back(link.to_node);
                    }
                }
            }
        }
        false
    }

    /// Returns a deterministic topological ordering of all nodes, or [`GraphError::CycleDetected`].
    pub fn topological_order(&self) -> Result<Vec<GraphNodeId>, GraphError> {
        let mut in_degree: BTreeMap<GraphNodeId, usize> =
            self.nodes.keys().map(|&id| (id, 0)).collect();
        let mut outgoing: BTreeMap<GraphNodeId, Vec<GraphNodeId>> = BTreeMap::new();

        for link in self.links.values() {
            if let Some(deg) = in_degree.get_mut(&link.to_node) {
                *deg += 1;
            }
            outgoing
                .entry(link.from_node)
                .or_default()
                .push(link.to_node);
        }

        let mut ready: BTreeSet<GraphNodeId> = in_degree
            .iter()
            .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
            .collect();

        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(node_id) = ready.pop_first() {
            order.push(node_id);
            if let Some(neighbors) = outgoing.get(&node_id) {
                for &next in neighbors {
                    if let Some(deg) = in_degree.get_mut(&next) {
                        *deg -= 1;
                        if *deg == 0 {
                            ready.insert(next);
                        }
                    }
                }
            }
        }

        if order.len() == self.nodes.len() {
            Ok(order)
        } else {
            Err(GraphError::CycleDetected)
        }
    }

    /// Returns true if the graph currently contains a directed cycle.
    #[must_use]
    pub fn has_cycle(&self) -> bool {
        self.topological_order().is_err()
    }

    /// Copies all currently selected nodes and links strictly between them into the clipboard.
    ///
    /// Returns the number of copied nodes.
    pub fn copy_selected(&mut self) -> usize {
        if self.selected_nodes.is_empty() {
            return 0;
        }
        let mut min = Vec2::splat(f32::INFINITY);
        let mut copied_nodes = Vec::with_capacity(self.selected_nodes.len());
        for &id in &self.selected_nodes {
            if let Some(node) = self.nodes.get(&id) {
                min = min.min(node.position);
                copied_nodes.push(node.clone());
            }
        }
        if copied_nodes.is_empty() {
            return 0;
        }
        for node in &mut copied_nodes {
            node.position -= min;
        }
        let copied_links: Vec<GraphLink> = self
            .links
            .values()
            .filter(|l| {
                self.selected_nodes.contains(&l.from_node)
                    && self.selected_nodes.contains(&l.to_node)
            })
            .copied()
            .collect();
        let count = copied_nodes.len();
        self.clipboard = Some(GraphClipboard {
            nodes: copied_nodes,
            links: copied_links,
            origin: min,
        });
        count
    }

    /// Copies the currently selected nodes and then removes them from the graph.
    ///
    /// Returns the number of cut nodes.
    pub fn cut_selected(&mut self) -> usize {
        let count = self.copy_selected();
        let ids: Vec<GraphNodeId> = self.selected_nodes.iter().copied().collect();
        for id in ids {
            self.remove_node(id);
        }
        count
    }

    /// Pastes clipboard contents offset from their original origin, returning the new node IDs.
    ///
    /// Newly pasted nodes become the active selection.
    pub fn paste(&mut self, offset: Vec2) -> Vec<GraphNodeId> {
        let Some(clip) = self.clipboard.clone() else {
            return Vec::new();
        };

        let mut node_map: BTreeMap<GraphNodeId, GraphNodeId> = BTreeMap::new();
        let mut pin_map: BTreeMap<GraphPinId, GraphPinId> = BTreeMap::new();
        let mut pasted_ids = Vec::with_capacity(clip.nodes.len());

        self.clear_selection();

        for old_node in clip.nodes {
            let new_node_id = self.alloc_node_id();
            node_map.insert(old_node.id, new_node_id);

            let new_pins = old_node
                .pins
                .into_iter()
                .map(|old_pin| {
                    let new_pin_id = self.alloc_pin_id();
                    pin_map.insert(old_pin.id, new_pin_id);
                    GraphPin {
                        id: new_pin_id,
                        name: old_pin.name,
                        direction: old_pin.direction,
                        pin_type: old_pin.pin_type,
                        allow_multiple_links: old_pin.allow_multiple_links,
                    }
                })
                .collect();

            let pos = self.snap_position(clip.origin + old_node.position + offset);
            self.nodes.insert(
                new_node_id,
                GraphNode {
                    id: new_node_id,
                    title: old_node.title,
                    category: old_node.category,
                    position: pos,
                    size: old_node.size,
                    pins: new_pins,
                    collapsed: old_node.collapsed,
                },
            );
            self.selected_nodes.insert(new_node_id);
            pasted_ids.push(new_node_id);
        }

        for old_link in clip.links {
            if let (Some(&from_node), Some(&from_pin), Some(&to_node), Some(&to_pin)) = (
                node_map.get(&old_link.from_node),
                pin_map.get(&old_link.from_pin),
                node_map.get(&old_link.to_node),
                pin_map.get(&old_link.to_pin),
            ) {
                let new_link_id = self.alloc_link_id();
                self.links.insert(
                    new_link_id,
                    GraphLink {
                        id: new_link_id,
                        from_node,
                        from_pin,
                        to_node,
                        to_pin,
                    },
                );
            }
        }

        pasted_ids
    }

    /// Exports the current clipboard snapshot as JSON, or `Ok(None)` if empty.
    pub fn export_clipboard_json(&self) -> Result<Option<String>, GraphError> {
        match &self.clipboard {
            Some(clip) => clip.to_json().map(Some),
            None => Ok(None),
        }
    }

    /// Imports a clipboard snapshot from JSON and returns the number of nodes loaded.
    pub fn import_clipboard_json(&mut self, json: &str) -> Result<usize, GraphError> {
        let clip = GraphClipboard::from_json(json)?;
        let count = clip.nodes.len();
        self.clipboard = Some(clip);
        Ok(count)
    }

    /// Computes bounding box and topology statistics for the current graph.
    #[must_use]
    pub fn layout_stats(&self) -> GraphLayoutStats {
        let node_count = self.nodes.len();
        let link_count = self.links.len();
        let pin_count = self.nodes.values().map(|n| n.pins.len()).sum();

        let (bounds_min, bounds_max, bounds_size) = if node_count == 0 {
            (None, None, Vec2::ZERO)
        } else {
            let mut min = Vec2::splat(f32::INFINITY);
            let mut max = Vec2::splat(f32::NEG_INFINITY);
            for node in self.nodes.values() {
                let (nmin, nmax) = node.bounds();
                min = min.min(nmin);
                max = max.max(nmax);
            }
            (Some(min), Some(max), max - min)
        };

        let mut in_deg: BTreeMap<GraphNodeId, usize> =
            self.nodes.keys().map(|&id| (id, 0)).collect();
        let mut out_deg: BTreeMap<GraphNodeId, usize> =
            self.nodes.keys().map(|&id| (id, 0)).collect();
        let mut outgoing: BTreeMap<GraphNodeId, Vec<GraphNodeId>> = BTreeMap::new();

        for link in self.links.values() {
            if let Some(d) = in_deg.get_mut(&link.to_node) {
                *d += 1;
            }
            if let Some(d) = out_deg.get_mut(&link.from_node) {
                *d += 1;
            }
            outgoing
                .entry(link.from_node)
                .or_default()
                .push(link.to_node);
        }

        let mut root_count = 0usize;
        let mut leaf_count = 0usize;
        let mut isolated_count = 0usize;
        for &id in self.nodes.keys() {
            let i = in_deg.get(&id).copied().unwrap_or(0);
            let o = out_deg.get(&id).copied().unwrap_or(0);
            if i == 0 {
                root_count += 1;
            }
            if o == 0 {
                leaf_count += 1;
            }
            if i == 0 && o == 0 {
                isolated_count += 1;
            }
        }

        #[allow(clippy::cast_precision_loss)]
        let average_degree = if node_count == 0 {
            0.0
        } else {
            (link_count * 2) as f32 / node_count as f32
        };

        let (has_cycle, max_depth) = match self.topological_order() {
            Err(_) => (true, 0),
            Ok(order) => {
                let mut dist: BTreeMap<GraphNodeId, usize> =
                    order.iter().map(|&id| (id, 0)).collect();
                let mut best = 0usize;
                for u in order {
                    let du = dist.get(&u).copied().unwrap_or(0);
                    if let Some(neighbors) = outgoing.get(&u) {
                        for &v in neighbors {
                            if let Some(dv) = dist.get_mut(&v) {
                                if du + 1 > *dv {
                                    *dv = du + 1;
                                    if *dv > best {
                                        best = *dv;
                                    }
                                }
                            }
                        }
                    }
                }
                (false, best)
            }
        };

        GraphLayoutStats {
            node_count,
            link_count,
            pin_count,
            selected_node_count: self.selected_nodes.len(),
            selected_link_count: self.selected_links.len(),
            bounds_min,
            bounds_max,
            bounds_size,
            root_count,
            leaf_count,
            isolated_count,
            average_degree,
            max_depth,
            has_cycle,
        }
    }

    /// Frames all nodes inside `viewport_size`. Returns false if the graph is empty.
    pub fn frame_all(&mut self, viewport_size: Vec2, padding: f32) -> bool {
        let stats = self.layout_stats();
        if let (Some(min), Some(max)) = (stats.bounds_min, stats.bounds_max) {
            self.viewport.frame_bounds(min, max, viewport_size, padding);
            true
        } else {
            false
        }
    }

    /// Frames only the selected nodes inside `viewport_size`. Returns false if none are selected.
    pub fn frame_selected(&mut self, viewport_size: Vec2, padding: f32) -> bool {
        if self.selected_nodes.is_empty() {
            return false;
        }
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        let mut any = false;
        for &id in &self.selected_nodes {
            if let Some(node) = self.nodes.get(&id) {
                let (nmin, nmax) = node.bounds();
                min = min.min(nmin);
                max = max.max(nmax);
                any = true;
            }
        }
        if any {
            self.viewport.frame_bounds(min, max, viewport_size, padding);
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_float_node(
        model: &mut GraphEditorModel,
        title: &str,
        pos: Vec2,
    ) -> (GraphNodeId, GraphPinId, GraphPinId) {
        let id = model.add_node(
            title,
            "Math",
            pos,
            [
                PinSpec::new("in", PinDirection::Input, PinType::Float),
                PinSpec::new("out", PinDirection::Output, PinType::Float),
            ],
        );
        let node = model.get_node(id).expect("node should exist");
        (id, node.pins[0].id, node.pins[1].id)
    }

    #[test]
    fn viewport_pan_and_zoom_preserves_anchor() {
        let mut vp = GraphViewport::default();
        vp.pan_by(Vec2::new(100.0, -40.0));
        let anchor = Vec2::new(400.0, 300.0);
        let before = vp.screen_to_canvas(anchor);

        vp.zoom_at(2.0, anchor);
        let after = vp.screen_to_canvas(anchor);
        assert!((before - after).length() < 1e-4);
        assert!((vp.zoom - 2.0).abs() < 1e-5);

        // Clamp bounds check.
        vp.zoom_at(100.0, anchor);
        assert!((vp.zoom - vp.max_zoom).abs() < 1e-5);
        vp.zoom_at(0.0001, anchor);
        assert!((vp.zoom - vp.min_zoom).abs() < 1e-5);

        // Invalid factors are ignored.
        let z = vp.zoom;
        vp.zoom_at(-1.0, anchor);
        vp.zoom_at(f32::NAN, anchor);
        assert!((vp.zoom - z).abs() < 1e-5);
    }

    #[test]
    fn box_select_respects_replace_and_additive() {
        let mut model = GraphEditorModel::new();
        let (a, _, _) = make_float_node(&mut model, "A", Vec2::new(0.0, 0.0));
        let (b, _, _) = make_float_node(&mut model, "B", Vec2::new(300.0, 0.0));
        let (c, _, _) = make_float_node(&mut model, "C", Vec2::new(800.0, 800.0));

        // Select A via box-select (dragged bottom-right to top-left to test normalization).
        model.begin_box_select(Vec2::new(190.0, 110.0), false);
        model.update_box_select(Vec2::new(-10.0, -10.0));
        assert_eq!(model.finish_box_select(), 1);
        assert!(model.selected_nodes().contains(&a));
        assert!(!model.selected_nodes().contains(&b));

        // Additive box-select covering B.
        model.begin_box_select(Vec2::new(290.0, -10.0), true);
        model.update_box_select(Vec2::new(500.0, 120.0));
        assert_eq!(model.finish_box_select(), 1);
        assert!(model.selected_nodes().contains(&a));
        assert!(model.selected_nodes().contains(&b));
        assert!(!model.selected_nodes().contains(&c));

        // Replace box-select covering nothing clears selection.
        model.begin_box_select(Vec2::new(600.0, 600.0), false);
        model.update_box_select(Vec2::new(650.0, 650.0));
        assert_eq!(model.finish_box_select(), 0);
        assert!(model.selected_nodes().is_empty());
    }

    #[test]
    fn pin_wiring_type_check_and_direction_normalization() {
        let mut model = GraphEditorModel::new();
        let (a, _, a_out) = make_float_node(&mut model, "A", Vec2::ZERO);
        let (b, b_in, _) = make_float_node(&mut model, "B", Vec2::new(240.0, 0.0));
        let c = model.add_node(
            "C",
            "Logic",
            Vec2::new(240.0, 160.0),
            [
                PinSpec::new("cond", PinDirection::Input, PinType::Bool),
                PinSpec::new("exec_in", PinDirection::Input, PinType::Exec),
                PinSpec::new("any_in", PinDirection::Input, PinType::Any),
            ],
        );
        let c_bool = model.get_node(c).expect("node").pins[0].id;
        let c_exec = model.get_node(c).expect("node").pins[1].id;
        let c_any = model.get_node(c).expect("node").pins[2].id;

        // Incompatible types rejected.
        assert!(matches!(
            model.connect(a, a_out, c, c_bool),
            Err(GraphError::TypeMismatch { .. })
        ));
        assert!(matches!(
            model.connect(a, a_out, c, c_exec),
            Err(GraphError::TypeMismatch { .. })
        ));

        // Any accepts non-Exec data pins.
        let any_link = model
            .connect(a, a_out, c, c_any)
            .expect("any pin accepts float");
        assert!(model.links().contains_key(&any_link));

        // Connecting Input -> Output normalizes to Output -> Input.
        let norm_link = model
            .connect(b, b_in, a, a_out)
            .expect("reversed order should normalize");
        let link = model.links().get(&norm_link).expect("link exists");
        assert_eq!(link.from_node, a);
        assert_eq!(link.to_node, b);

        // Single-link data input rejects a second link.
        let (d, _, d_out) = make_float_node(&mut model, "D", Vec2::new(0.0, 200.0));
        assert_eq!(
            model.connect(d, d_out, b, b_in),
            Err(GraphError::PinAlreadyLinked(b_in))
        );
    }

    #[test]
    fn cycle_detection_blocks_cycles_and_self_loops() {
        let mut model = GraphEditorModel::new();
        let (a, a_in, a_out) = make_float_node(&mut model, "A", Vec2::ZERO);
        let (b, b_in, b_out) = make_float_node(&mut model, "B", Vec2::new(200.0, 0.0));
        let (c, c_in, c_out) = make_float_node(&mut model, "C", Vec2::new(400.0, 0.0));

        assert_eq!(
            model.connect(a, a_out, a, a_in),
            Err(GraphError::SelfLoop(a))
        );

        model.connect(a, a_out, b, b_in).expect("a->b");
        model.connect(b, b_out, c, c_in).expect("b->c");
        assert!(model.would_create_cycle(c, a));
        assert_eq!(
            model.connect(c, c_out, a, a_in),
            Err(GraphError::CycleDetected)
        );
        assert!(!model.has_cycle());
        assert_eq!(model.topological_order().expect("dag"), vec![a, b, c]);
    }

    #[test]
    fn copy_paste_remaps_ids_and_preserves_internal_links() {
        let mut model = GraphEditorModel::new();
        let (a, _, a_out) = make_float_node(&mut model, "A", Vec2::new(10.0, 20.0));
        let (b, b_in, _) = make_float_node(&mut model, "B", Vec2::new(250.0, 20.0));
        model.connect(a, a_out, b, b_in).expect("a->b");

        model.select_all();
        assert_eq!(model.copy_selected(), 2);

        let json = model
            .export_clipboard_json()
            .expect("serialize")
            .expect("clipboard present");

        let mut other = GraphEditorModel::new();
        assert_eq!(other.import_clipboard_json(&json).expect("deserialize"), 2);
        let pasted = other.paste(Vec2::new(50.0, 60.0));
        assert_eq!(pasted.len(), 2);
        assert_eq!(other.links().len(), 1);
        assert_eq!(other.selected_nodes().len(), 2);

        let pasted_link = other.links().values().next().expect("internal link");
        assert!(pasted.contains(&pasted_link.from_node));
        assert!(pasted.contains(&pasted_link.to_node));
        assert_eq!(
            other.get_node(pasted[0]).expect("node").position,
            Vec2::new(60.0, 80.0)
        );
    }

    #[test]
    fn layout_stats_reports_bounds_and_depth() {
        let mut model = GraphEditorModel::new();
        let empty = model.layout_stats();
        assert_eq!(empty.node_count, 0);
        assert_eq!(empty.bounds_min, None);
        assert_eq!(empty.max_depth, 0);

        let (a, _, a_out) = make_float_node(&mut model, "A", Vec2::new(0.0, 0.0));
        let (b, b_in, b_out) = make_float_node(&mut model, "B", Vec2::new(200.0, 0.0));
        let (c, c_in, _) = make_float_node(&mut model, "C", Vec2::new(400.0, 100.0));
        let _iso = make_float_node(&mut model, "Iso", Vec2::new(0.0, 300.0));

        model.connect(a, a_out, b, b_in).expect("a->b");
        model.connect(b, b_out, c, c_in).expect("b->c");
        model.select_node(a, false);

        let stats = model.layout_stats();
        assert_eq!(stats.node_count, 4);
        assert_eq!(stats.link_count, 2);
        assert_eq!(stats.pin_count, 8);
        assert_eq!(stats.selected_node_count, 1);
        assert_eq!(stats.root_count, 2); // A, Iso
        assert_eq!(stats.leaf_count, 2); // C, Iso
        assert_eq!(stats.isolated_count, 1); // Iso
        assert_eq!(stats.max_depth, 2); // A -> B -> C
        assert!(!stats.has_cycle);
        assert!((stats.average_degree - 1.0).abs() < 1e-5);
        assert_eq!(stats.bounds_min, Some(Vec2::new(0.0, 0.0)));
        assert_eq!(
            stats.bounds_max,
            Some(Vec2::new(400.0, 300.0) + GraphNode::DEFAULT_SIZE)
        );
    }
}
