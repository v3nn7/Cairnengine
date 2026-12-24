//! Dirty-flag hierarchical scene graph evaluator with cached topological ordering,
//! lazy cached TRS decomposition, and cycle detection.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::fmt;

use glam::{Mat3, Mat4, Quat, Vec3};

#[path = "scene_frame_cache.rs"]
mod frame_cache;
pub use frame_cache::SceneFrameCache;
use serde::{Deserialize, Serialize};

/// Unique identifier for a node in a [`SceneGraphEvaluator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId(pub u64);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Node({})", self.0)
    }
}

/// Decomposed local or world transform expressed as translation, rotation, and scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Position offset.
    pub translation: Vec3,
    /// Orientation quaternion.
    pub rotation: Quat,
    /// Axis-aligned scale factors.
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// Identity transform with zero translation, unit rotation, and unit scale.
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    /// Creates a transform from translation, rotation, and scale components.
    #[must_use]
    pub const fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        Self {
            translation,
            rotation,
            scale,
        }
    }

    /// Creates a translation-only transform.
    #[must_use]
    pub const fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    /// Creates a rotation-only transform.
    #[must_use]
    pub const fn from_rotation(rotation: Quat) -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation,
            scale: Vec3::ONE,
        }
    }

    /// Creates a scale-only transform.
    #[must_use]
    pub const fn from_scale(scale: Vec3) -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale,
        }
    }

    /// Converts this TRS transform into a column-major 4x4 affine matrix.
    ///
    /// A near-zero quaternion falls back to [`Quat::IDENTITY`] to avoid NaNs.
    #[must_use]
    pub fn to_matrix(&self) -> Mat4 {
        let rot = if self.rotation.length_squared() > 1e-12 {
            self.rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        Mat4::from_scale_rotation_translation(self.scale, rot, self.translation)
    }

    /// Safely decomposes an affine 4x4 matrix into TRS components.
    ///
    /// Unlike `Mat4::to_scale_rotation_translation`, this handles zero-scale or
    /// degenerate matrices without panicking in debug builds. Negative-determinant
    /// matrices flip the X scale sign so the extracted basis remains right-handed.
    #[must_use]
    pub fn from_matrix(matrix: Mat4) -> Self {
        let translation = matrix.w_axis.truncate();
        let mut x = matrix.x_axis.truncate();
        let mut y = matrix.y_axis.truncate();
        let mut z = matrix.z_axis.truncate();

        let mut sx = x.length();
        let sy = y.length();
        let sz = z.length();

        let eps = 1e-6;
        if sx < eps || sy < eps || sz < eps {
            return Self {
                translation,
                rotation: Quat::IDENTITY,
                scale: Vec3::new(sx, sy, sz),
            };
        }

        let det = Mat3::from_cols(x, y, z).determinant();
        if det < 0.0 {
            sx = -sx;
            x = -x;
        }

        x /= sx;
        y /= sy;
        z /= sz;

        let rotation = Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize();
        Self {
            translation,
            rotation: if rotation.is_finite() {
                rotation
            } else {
                Quat::IDENTITY
            },
            scale: Vec3::new(sx, sy, sz),
        }
    }
}

/// Errors produced by [`SceneGraphEvaluator`] operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SceneGraphError {
    /// The referenced node does not exist in the graph.
    NodeNotFound(NodeId),
    /// The referenced parent node does not exist in the graph.
    ParentNotFound(NodeId),
    /// Attempted to assign a node as its own parent.
    SelfParent(NodeId),
    /// A parent-child cycle was detected.
    CycleDetected {
        /// Ordered list of node IDs participating in the cycle.
        nodes: Vec<NodeId>,
    },
}

impl fmt::Display for SceneGraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeNotFound(id) => write!(f, "node not found: {id}"),
            Self::ParentNotFound(id) => write!(f, "parent node not found: {id}"),
            Self::SelfParent(id) => write!(f, "node cannot be its own parent: {id}"),
            Self::CycleDetected { nodes } => {
                write!(f, "cycle detected in scene graph: ")?;
                for (i, id) in nodes.iter().enumerate() {
                    if i > 0 {
                        write!(f, " -> ")?;
                    }
                    write!(f, "{id}")?;
                }
                Ok(())
            }
        }
    }
}

impl Error for SceneGraphError {}

/// Telemetry returned by [`SceneGraphEvaluator::evaluate`] and
/// [`SceneGraphEvaluator::evaluate_with_trs`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalStats {
    /// Total number of nodes currently in the graph.
    pub nodes_total: usize,
    /// Whether the topological order was rebuilt during this evaluation.
    pub topo_rebuilt: bool,
    /// Number of node world matrices recomputed during this evaluation.
    pub matrices_recomputed: usize,
    /// Number of cached world TRS decompositions recomputed during this evaluation.
    pub decompositions_computed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SceneNode {
    id: NodeId,
    name: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    local_transform: Transform,
    local_matrix: Mat4,
    world_matrix: Mat4,
    world_trs: Transform,
    local_dirty: bool,
    world_dirty: bool,
    world_trs_dirty: bool,
    version: u64,
}

impl SceneNode {
    fn new(id: NodeId, name: String, parent: Option<NodeId>, local_transform: Transform) -> Self {
        let local_matrix = local_transform.to_matrix();
        Self {
            id,
            name,
            parent,
            children: Vec::new(),
            local_transform,
            local_matrix,
            world_matrix: local_matrix,
            world_trs: local_transform,
            local_dirty: false,
            world_dirty: true,
            world_trs_dirty: true,
            version: 0,
        }
    }
}

/// Dirty-flag hierarchical scene graph world-matrix evaluator.
///
/// Maintains a deterministic topological order (rebuilt only when hierarchy edges change),
/// propagates dirty flags down modified subtrees, lazily caches decomposed world TRS
/// transforms, and prevents or reports cycles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneGraphEvaluator {
    next_id: u64,
    nodes: BTreeMap<u64, SceneNode>,
    topo_order: Vec<NodeId>,
    topo_dirty: bool,
}

impl Default for SceneGraphEvaluator {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneGraphEvaluator {
    /// Creates an empty scene graph evaluator.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: 1,
            nodes: BTreeMap::new(),
            topo_order: Vec::new(),
            topo_dirty: false,
        }
    }

    /// Returns the number of nodes in the graph.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` if the graph contains no nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Returns `true` if `id` exists in the graph.
    #[must_use]
    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id.0)
    }

    /// Returns `true` if the cached topological order needs to be rebuilt.
    #[must_use]
    pub const fn is_topo_dirty(&self) -> bool {
        self.topo_dirty
    }

    /// Returns the currently cached topological ordering (parents before children).
    #[must_use]
    pub fn topo_order(&self) -> &[NodeId] {
        &self.topo_order
    }

    /// Adds a root node with no parent and returns its assigned [`NodeId`].
    pub fn add_root(&mut self, name: impl Into<String>, local_transform: Transform) -> NodeId {
        let id = self.alloc_id();
        let node = SceneNode::new(id, name.into(), None, local_transform);
        self.nodes.insert(id.0, node);
        self.topo_dirty = true;
        id
    }

    /// Adds a node optionally attached under `parent`.
    pub fn add_node(
        &mut self,
        name: impl Into<String>,
        parent: Option<NodeId>,
        local_transform: Transform,
    ) -> Result<NodeId, SceneGraphError> {
        if let Some(pid) = parent
            && !self.nodes.contains_key(&pid.0)
        {
            return Err(SceneGraphError::ParentNotFound(pid));
        }

        let id = self.alloc_id();
        let node = SceneNode::new(id, name.into(), parent, local_transform);
        self.nodes.insert(id.0, node);

        if let Some(pid) = parent
            && let Some(parent_node) = self.nodes.get_mut(&pid.0)
        {
            parent_node.children.push(id);
        }

        self.topo_dirty = true;
        Ok(id)
    }

    /// Removes `id` and its entire descendant subtree, returning how many nodes were removed.
    pub fn remove_node(&mut self, id: NodeId) -> Result<usize, SceneGraphError> {
        let parent_id = self
            .nodes
            .get(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?
            .parent;

        if let Some(pid) = parent_id
            && let Some(parent_node) = self.nodes.get_mut(&pid.0)
        {
            parent_node.children.retain(|&c| c != id);
        }

        let mut stack = vec![id];
        let mut removed = 0usize;
        while let Some(current) = stack.pop() {
            if let Some(node) = self.nodes.remove(&current.0) {
                removed += 1;
                stack.extend(node.children);
            }
        }

        self.topo_dirty = true;
        Ok(removed)
    }

    /// Removes `id` while reparenting its direct children to `id`'s former parent.
    pub fn remove_node_reparent_children(&mut self, id: NodeId) -> Result<(), SceneGraphError> {
        let node = self
            .nodes
            .remove(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;

        if let Some(pid) = node.parent
            && let Some(parent_node) = self.nodes.get_mut(&pid.0)
        {
            parent_node.children.retain(|&c| c != id);
            parent_node.children.extend(node.children.iter().copied());
        }

        for child_id in node.children {
            if let Some(child_node) = self.nodes.get_mut(&child_id.0) {
                child_node.parent = node.parent;
            }
            self.mark_subtree_world_dirty(child_id);
        }

        self.topo_dirty = true;
        Ok(())
    }

    /// Reparents `id` under `new_parent`, rejecting self-parenting and cycles.
    pub fn set_parent(
        &mut self,
        id: NodeId,
        new_parent: Option<NodeId>,
    ) -> Result<(), SceneGraphError> {
        if !self.nodes.contains_key(&id.0) {
            return Err(SceneGraphError::NodeNotFound(id));
        }

        if let Some(pid) = new_parent {
            if pid == id {
                return Err(SceneGraphError::SelfParent(id));
            }
            if !self.nodes.contains_key(&pid.0) {
                return Err(SceneGraphError::ParentNotFound(pid));
            }
            if let Some(cycle) = self.detect_ancestor_cycle(id, pid) {
                return Err(SceneGraphError::CycleDetected { nodes: cycle });
            }
        }

        let old_parent = self.nodes.get(&id.0).and_then(|n| n.parent);
        if old_parent == new_parent {
            return Ok(());
        }

        if let Some(old_pid) = old_parent
            && let Some(old_parent_node) = self.nodes.get_mut(&old_pid.0)
        {
            old_parent_node.children.retain(|&c| c != id);
        }

        if let Some(new_pid) = new_parent
            && let Some(new_parent_node) = self.nodes.get_mut(&new_pid.0)
        {
            new_parent_node.children.push(id);
        }

        if let Some(node) = self.nodes.get_mut(&id.0) {
            node.parent = new_parent;
        }

        self.topo_dirty = true;
        self.mark_subtree_world_dirty(id);
        Ok(())
    }

    /// Sets the node's local transform and marks its subtree dirty.
    pub fn set_local_transform(
        &mut self,
        id: NodeId,
        transform: Transform,
    ) -> Result<(), SceneGraphError> {
        let node = self
            .nodes
            .get_mut(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;
        node.local_transform = transform;
        node.local_dirty = true;
        self.mark_subtree_world_dirty(id);
        Ok(())
    }

    /// Sets the node's local translation and marks its subtree dirty.
    pub fn set_local_translation(
        &mut self,
        id: NodeId,
        translation: Vec3,
    ) -> Result<(), SceneGraphError> {
        let node = self
            .nodes
            .get_mut(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;
        node.local_transform.translation = translation;
        node.local_dirty = true;
        self.mark_subtree_world_dirty(id);
        Ok(())
    }

    /// Sets the node's local rotation and marks its subtree dirty.
    pub fn set_local_rotation(
        &mut self,
        id: NodeId,
        rotation: Quat,
    ) -> Result<(), SceneGraphError> {
        let node = self
            .nodes
            .get_mut(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;
        node.local_transform.rotation = rotation;
        node.local_dirty = true;
        self.mark_subtree_world_dirty(id);
        Ok(())
    }

    /// Sets the node's local scale and marks its subtree dirty.
    pub fn set_local_scale(&mut self, id: NodeId, scale: Vec3) -> Result<(), SceneGraphError> {
        let node = self
            .nodes
            .get_mut(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;
        node.local_transform.scale = scale;
        node.local_dirty = true;
        self.mark_subtree_world_dirty(id);
        Ok(())
    }

    /// Updates a node's display name.
    pub fn set_name(&mut self, id: NodeId, name: impl Into<String>) -> Result<(), SceneGraphError> {
        let node = self
            .nodes
            .get_mut(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;
        node.name = name.into();
        Ok(())
    }

    /// Marks every node's world matrix and cached TRS decomposition as dirty.
    pub fn mark_all_dirty(&mut self) {
        for node in self.nodes.values_mut() {
            node.local_dirty = true;
            node.world_dirty = true;
            node.world_trs_dirty = true;
        }
    }

    /// Rebuilds the cached topological order using Kahn's algorithm.
    ///
    /// Returns [`SceneGraphError::CycleDetected`] if any cycle exists.
    pub fn rebuild_topology(&mut self) -> Result<(), SceneGraphError> {
        let mut in_degree: BTreeMap<NodeId, usize> = BTreeMap::new();
        let mut children_map: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();

        for node in self.nodes.values() {
            in_degree.entry(node.id).or_insert(0);
            children_map.entry(node.id).or_default();

            if let Some(pid) = node.parent {
                if !self.nodes.contains_key(&pid.0) {
                    return Err(SceneGraphError::ParentNotFound(pid));
                }
                *in_degree.entry(node.id).or_insert(0) += 1;
                children_map.entry(pid).or_default().push(node.id);
            }
        }

        for kids in children_map.values_mut() {
            kids.sort_unstable();
        }

        let mut queue: VecDeque<NodeId> = in_degree
            .iter()
            .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
            .collect();

        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(id) = queue.pop_front() {
            order.push(id);
            if let Some(kids) = children_map.get(&id) {
                for &child in kids {
                    if let Some(deg) = in_degree.get_mut(&child) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(child);
                        }
                    }
                }
            }
        }

        if order.len() != self.nodes.len() {
            let cycle = self.extract_cycle_from_remaining(&in_degree);
            return Err(SceneGraphError::CycleDetected { nodes: cycle });
        }

        self.topo_order = order;
        self.topo_dirty = false;
        Ok(())
    }

    /// Evaluates dirty local and world matrices in topological order.
    ///
    /// World TRS decompositions remain lazily cached until queried via
    /// [`Self::world_trs`] or forced via [`Self::evaluate_with_trs`].
    pub fn evaluate(&mut self) -> Result<EvalStats, SceneGraphError> {
        let mut stats = EvalStats {
            nodes_total: self.nodes.len(),
            topo_rebuilt: false,
            matrices_recomputed: 0,
            decompositions_computed: 0,
        };

        if self.topo_dirty {
            self.rebuild_topology()?;
            stats.topo_rebuilt = true;
        }

        for &id in &self.topo_order {
            let Some(node) = self.nodes.get(&id.0) else {
                continue;
            };
            let local_dirty = node.local_dirty;
            let world_dirty = node.world_dirty;
            let parent_id = node.parent;
            let local_transform = node.local_transform;

            if !local_dirty && !world_dirty {
                continue;
            }

            let local_matrix = if local_dirty {
                local_transform.to_matrix()
            } else {
                node.local_matrix
            };

            let parent_world = parent_id
                .and_then(|pid| self.nodes.get(&pid.0))
                .map_or(Mat4::IDENTITY, |p| p.world_matrix);

            let new_world = parent_world * local_matrix;
            if let Some(node_mut) = self.nodes.get_mut(&id.0) {
                node_mut.local_matrix = local_matrix;
                node_mut.local_dirty = false;
                node_mut.world_matrix = new_world;
                node_mut.world_dirty = false;
                node_mut.world_trs_dirty = true;
                node_mut.version = node_mut.version.wrapping_add(1);
            }
            stats.matrices_recomputed += 1;
        }

        Ok(stats)
    }

    /// Evaluates dirty world matrices and eagerly updates all dirty cached TRS decompositions.
    pub fn evaluate_with_trs(&mut self) -> Result<EvalStats, SceneGraphError> {
        let mut stats = self.evaluate()?;
        for node in self.nodes.values_mut() {
            if node.world_trs_dirty {
                node.world_trs = Transform::from_matrix(node.world_matrix);
                node.world_trs_dirty = false;
                stats.decompositions_computed += 1;
            }
        }
        Ok(stats)
    }

    /// Returns the up-to-date decomposed world TRS for `id`, evaluating and caching it if dirty.
    pub fn world_trs(&mut self, id: NodeId) -> Result<Transform, SceneGraphError> {
        let node = self
            .nodes
            .get(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;
        let needs_eval = self.topo_dirty || node.local_dirty || node.world_dirty;
        if needs_eval {
            self.evaluate()?;
        }

        let node_mut = self
            .nodes
            .get_mut(&id.0)
            .ok_or(SceneGraphError::NodeNotFound(id))?;
        if node_mut.world_trs_dirty {
            node_mut.world_trs = Transform::from_matrix(node_mut.world_matrix);
            node_mut.world_trs_dirty = false;
        }
        Ok(node_mut.world_trs)
    }

    /// Returns the cached world TRS without mutating state, or `None` if missing or dirty.
    #[must_use]
    pub fn world_trs_cached(&self, id: NodeId) -> Option<Transform> {
        let node = self.nodes.get(&id.0)?;
        if self.topo_dirty || node.local_dirty || node.world_dirty || node.world_trs_dirty {
            return None;
        }
        Some(node.world_trs)
    }

    /// Returns the cached world matrix for `id`.
    #[must_use]
    pub fn world_matrix(&self, id: NodeId) -> Option<Mat4> {
        self.nodes.get(&id.0).map(|n| n.world_matrix)
    }

    /// Returns the cached local matrix for `id`.
    #[must_use]
    pub fn local_matrix(&self, id: NodeId) -> Option<Mat4> {
        self.nodes.get(&id.0).map(|n| n.local_matrix)
    }

    /// Returns the local TRS transform for `id`.
    #[must_use]
    pub fn local_transform(&self, id: NodeId) -> Option<Transform> {
        self.nodes.get(&id.0).map(|n| n.local_transform)
    }

    /// Returns the parent node ID for `id`, if any.
    #[must_use]
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(&id.0).and_then(|n| n.parent)
    }

    /// Returns the direct children of `id`.
    #[must_use]
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.nodes.get(&id.0).map_or(&[], |n| n.children.as_slice())
    }

    /// Returns the display name of `id`.
    #[must_use]
    pub fn node_name(&self, id: NodeId) -> Option<&str> {
        self.nodes.get(&id.0).map(|n| n.name.as_str())
    }

    /// Returns the monotonic evaluation version of `id`'s world matrix.
    #[must_use]
    pub fn node_version(&self, id: NodeId) -> Option<u64> {
        self.nodes.get(&id.0).map(|n| n.version)
    }

    /// Returns `true` if `id`'s local or world matrix is currently dirty.
    #[must_use]
    pub fn is_dirty(&self, id: NodeId) -> bool {
        self.nodes
            .get(&id.0)
            .is_some_and(|n| n.local_dirty || n.world_dirty)
    }

    /// Returns `true` if `id`'s cached world TRS decomposition is currently dirty.
    #[must_use]
    pub fn is_world_trs_dirty(&self, id: NodeId) -> bool {
        self.nodes.get(&id.0).is_some_and(|n| n.world_trs_dirty)
    }

    /// Returns all root node IDs in deterministic ascending order.
    #[must_use]
    pub fn roots(&self) -> Vec<NodeId> {
        self.nodes
            .values()
            .filter_map(|n| n.parent.is_none().then_some(n.id))
            .collect()
    }

    /// Returns all ancestors of `id`, ordered from immediate parent to root.
    #[must_use]
    pub fn ancestors(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut visited = BTreeSet::new();
        visited.insert(id);
        let mut current = self.parent(id);
        while let Some(pid) = current {
            if !visited.insert(pid) {
                break;
            }
            out.push(pid);
            current = self.parent(pid);
        }
        out
    }

    /// Returns all descendants of `id` in depth-first pre-order.
    #[must_use]
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let Some(node) = self.nodes.get(&id.0) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut visited = BTreeSet::new();
        visited.insert(id);
        let mut stack: Vec<NodeId> = node.children.iter().rev().copied().collect();
        while let Some(cur) = stack.pop() {
            if !visited.insert(cur) {
                continue;
            }
            out.push(cur);
            if let Some(child_node) = self.nodes.get(&cur.0) {
                for &grandchild in child_node.children.iter().rev() {
                    stack.push(grandchild);
                }
            }
        }
        out
    }

    /// Returns the depth of `id` (0 for roots), or `None` if `id` does not exist.
    #[must_use]
    pub fn depth(&self, id: NodeId) -> Option<usize> {
        if !self.nodes.contains_key(&id.0) {
            return None;
        }
        Some(self.ancestors(id).len())
    }

    fn alloc_id(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        id
    }

    fn mark_subtree_world_dirty(&mut self, root: NodeId) {
        let mut stack = vec![root];
        let mut visited = BTreeSet::new();
        while let Some(cur) = stack.pop() {
            if !visited.insert(cur) {
                continue;
            }
            if let Some(node) = self.nodes.get_mut(&cur.0) {
                node.world_dirty = true;
                node.world_trs_dirty = true;
                stack.extend(node.children.iter().copied());
            }
        }
    }

    fn detect_ancestor_cycle(&self, node_id: NodeId, new_parent: NodeId) -> Option<Vec<NodeId>> {
        let mut path = vec![new_parent];
        let mut current = self.parent(new_parent);
        let mut visited = BTreeSet::new();
        visited.insert(new_parent);

        while let Some(pid) = current {
            path.push(pid);
            if pid == node_id {
                path.reverse();
                path.push(node_id);
                return Some(path);
            }
            if !visited.insert(pid) {
                break;
            }
            current = self.parent(pid);
        }
        None
    }

    fn extract_cycle_from_remaining(&self, in_degree: &BTreeMap<NodeId, usize>) -> Vec<NodeId> {
        let remaining: BTreeSet<NodeId> = in_degree
            .iter()
            .filter_map(|(&id, &deg)| (deg > 0).then_some(id))
            .collect();

        let Some(&start) = remaining.iter().next() else {
            return Vec::new();
        };

        let mut order = Vec::new();
        let mut index_by_node: BTreeMap<NodeId, usize> = BTreeMap::new();
        let mut current = Some(start);

        while let Some(id) = current {
            if let Some(&pos) = index_by_node.get(&id) {
                let mut cycle: Vec<NodeId> = order[pos..].to_vec();
                cycle.reverse();
                cycle.push(id);
                return cycle;
            }
            index_by_node.insert(id, order.len());
            order.push(id);
            current = self
                .nodes
                .get(&id.0)
                .and_then(|n| n.parent)
                .filter(|p| remaining.contains(p));
        }

        remaining.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn assert_vec3_approx(a: Vec3, b: Vec3, eps: f32) {
        assert!(
            (a - b).length() <= eps,
            "expected {a:?} ≈ {b:?} (diff={})",
            (a - b).length()
        );
    }

    fn assert_quat_approx(a: Quat, b: Quat, eps: f32) {
        let dot = a.normalize().dot(b.normalize()).abs();
        assert!((1.0 - dot) <= eps, "expected {a:?} ≈ {b:?} (dot={dot})");
    }

    #[test]
    fn hierarchical_world_matrix_composition() {
        let mut graph = SceneGraphEvaluator::new();
        let root = graph.add_root(
            "root",
            Transform::from_translation(Vec3::new(1.0, 2.0, 3.0)),
        );
        let child = graph
            .add_node(
                "child",
                Some(root),
                Transform::from_trs(
                    Vec3::new(4.0, 0.0, 0.0),
                    Quat::from_rotation_y(FRAC_PI_2),
                    Vec3::splat(2.0),
                ),
            )
            .unwrap();
        let leaf = graph
            .add_node(
                "leaf",
                Some(child),
                Transform::from_translation(Vec3::new(0.0, 0.0, 1.0)),
            )
            .unwrap();

        let stats = graph.evaluate().unwrap();
        assert_eq!(stats.nodes_total, 3);
        assert!(stats.topo_rebuilt);
        assert_eq!(stats.matrices_recomputed, 3);

        let leaf_world = graph.world_matrix(leaf).unwrap();
        let expected_pos = Vec3::new(1.0 + 4.0 + 2.0, 2.0, 3.0);
        assert_vec3_approx(leaf_world.w_axis.truncate(), expected_pos, 1e-4);

        // Second evaluate with no edits should be a no-op.
        let stats2 = graph.evaluate().unwrap();
        assert!(!stats2.topo_rebuilt);
        assert_eq!(stats2.matrices_recomputed, 0);
    }

    #[test]
    fn dirty_flag_propagates_only_to_modified_subtree() {
        let mut graph = SceneGraphEvaluator::new();
        let root = graph.add_root("root", Transform::IDENTITY);
        let branch_a = graph
            .add_node("branch_a", Some(root), Transform::from_translation(Vec3::X))
            .unwrap();
        let leaf_a = graph
            .add_node(
                "leaf_a",
                Some(branch_a),
                Transform::from_translation(Vec3::Y),
            )
            .unwrap();
        let branch_b = graph
            .add_node("branch_b", Some(root), Transform::from_translation(Vec3::Z))
            .unwrap();

        let _ = graph.evaluate().unwrap();
        let b_ver_before = graph.node_version(branch_b).unwrap();

        graph
            .set_local_translation(branch_a, Vec3::new(10.0, 0.0, 0.0))
            .unwrap();
        assert!(graph.is_dirty(branch_a));
        assert!(graph.is_dirty(leaf_a));
        assert!(!graph.is_dirty(branch_b));

        let stats = graph.evaluate().unwrap();
        assert!(!stats.topo_rebuilt);
        assert_eq!(stats.matrices_recomputed, 2);
        assert_eq!(graph.node_version(branch_b).unwrap(), b_ver_before);

        assert_vec3_approx(
            graph.world_matrix(leaf_a).unwrap().w_axis.truncate(),
            Vec3::new(10.0, 1.0, 0.0),
            1e-5,
        );
    }

    #[test]
    fn cached_trs_decomposition_is_lazy_and_accurate() {
        let mut graph = SceneGraphEvaluator::new();
        let root = graph.add_root(
            "root",
            Transform::from_trs(
                Vec3::new(2.0, -3.0, 5.0),
                Quat::from_rotation_z(FRAC_PI_2),
                Vec3::new(2.0, 2.0, 2.0),
            ),
        );
        let child = graph
            .add_node(
                "child",
                Some(root),
                Transform::from_trs(
                    Vec3::new(1.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    Vec3::new(0.5, 1.5, 1.0),
                ),
            )
            .unwrap();

        let _ = graph.evaluate().unwrap();
        assert!(graph.is_world_trs_dirty(child));
        assert!(graph.world_trs_cached(child).is_none());

        let trs = graph.world_trs(child).unwrap();
        assert!(!graph.is_world_trs_dirty(child));
        assert!(graph.world_trs_cached(child).is_some());
        assert_vec3_approx(trs.translation, Vec3::new(2.0, -1.0, 5.0), 1e-4);
        assert_quat_approx(trs.rotation, Quat::from_rotation_z(FRAC_PI_2), 1e-4);
        assert_vec3_approx(trs.scale, Vec3::new(1.0, 3.0, 2.0), 1e-4);

        // Changing transform invalidates cached TRS again.
        graph.set_local_scale(child, Vec3::splat(3.0)).unwrap();
        assert!(graph.is_world_trs_dirty(child));
        assert!(graph.world_trs_cached(child).is_none());

        let stats = graph.evaluate_with_trs().unwrap();
        assert_eq!(stats.decompositions_computed, 2);
        assert!(!graph.is_world_trs_dirty(child));
    }

    #[test]
    fn decompose_handles_zero_scale_and_negative_scale() {
        let zero_mat = Transform::from_trs(
            Vec3::new(1.0, 2.0, 3.0),
            Quat::from_rotation_x(0.5),
            Vec3::new(0.0, 2.0, 2.0),
        )
        .to_matrix();
        let zero_trs = Transform::from_matrix(zero_mat);
        assert_vec3_approx(zero_trs.translation, Vec3::new(1.0, 2.0, 3.0), 1e-5);
        assert_vec3_approx(zero_trs.scale, Vec3::new(0.0, 2.0, 2.0), 1e-5);

        let neg_mat = Transform::from_trs(
            Vec3::new(-4.0, 1.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(-2.0, 3.0, 4.0),
        )
        .to_matrix();
        let neg_trs = Transform::from_matrix(neg_mat);
        assert_vec3_approx(neg_trs.translation, Vec3::new(-4.0, 1.0, 0.0), 1e-5);
        assert_vec3_approx(neg_trs.scale, Vec3::new(-2.0, 3.0, 4.0), 1e-5);
        assert!(neg_trs.rotation.is_normalized());
    }

    #[test]
    fn set_parent_rejects_self_parent_and_cycles() {
        let mut graph = SceneGraphEvaluator::new();
        let a = graph.add_root("a", Transform::IDENTITY);
        let b = graph.add_node("b", Some(a), Transform::IDENTITY).unwrap();
        let c = graph.add_node("c", Some(b), Transform::IDENTITY).unwrap();

        assert_eq!(
            graph.set_parent(a, Some(a)),
            Err(SceneGraphError::SelfParent(a))
        );

        let err = graph.set_parent(a, Some(c)).unwrap_err();
        match err {
            SceneGraphError::CycleDetected { nodes } => {
                assert_eq!(nodes.first(), Some(&a));
                assert_eq!(nodes.last(), Some(&a));
                assert!(nodes.contains(&b));
                assert!(nodes.contains(&c));
            }
            other => panic!("expected CycleDetected, got {other:?}"),
        }

        // Topology remains valid after rejected reparent.
        assert!(graph.evaluate().is_ok());
    }

    #[test]
    fn rebuild_topology_detects_corrupted_cycle() {
        let mut graph = SceneGraphEvaluator::new();
        let a = graph.add_root("a", Transform::IDENTITY);
        let b = graph.add_node("b", Some(a), Transform::IDENTITY).unwrap();
        let c = graph.add_node("c", Some(b), Transform::IDENTITY).unwrap();

        // Simulate corrupted external state.
        graph.nodes.get_mut(&a.0).unwrap().parent = Some(c);
        graph.topo_dirty = true;

        let err = graph.evaluate().unwrap_err();
        match err {
            SceneGraphError::CycleDetected { nodes } => {
                assert!(nodes.contains(&a));
                assert!(nodes.contains(&b));
                assert!(nodes.contains(&c));
            }
            other => panic!("expected CycleDetected, got {other:?}"),
        }
    }

    #[test]
    fn reparent_and_remove_update_hierarchy_and_topo_order() {
        let mut graph = SceneGraphEvaluator::new();
        let r1 = graph.add_root("r1", Transform::from_translation(Vec3::new(10.0, 0.0, 0.0)));
        let r2 = graph.add_root("r2", Transform::from_translation(Vec3::new(0.0, 5.0, 0.0)));
        let mid = graph
            .add_node(
                "mid",
                Some(r1),
                Transform::from_translation(Vec3::new(1.0, 0.0, 0.0)),
            )
            .unwrap();
        let leaf = graph
            .add_node(
                "leaf",
                Some(mid),
                Transform::from_translation(Vec3::new(0.0, 0.0, 2.0)),
            )
            .unwrap();

        let _ = graph.evaluate().unwrap();
        assert_eq!(graph.depth(leaf), Some(2));
        assert_eq!(graph.ancestors(leaf), vec![mid, r1]);
        assert_eq!(graph.descendants(r1), vec![mid, leaf]);

        // Move mid under r2.
        graph.set_parent(mid, Some(r2)).unwrap();
        let stats = graph.evaluate().unwrap();
        assert!(stats.topo_rebuilt);
        assert_vec3_approx(
            graph.world_matrix(leaf).unwrap().w_axis.truncate(),
            Vec3::new(1.0, 5.0, 2.0),
            1e-5,
        );

        // Remove mid while reparenting leaf to r2.
        graph.remove_node_reparent_children(mid).unwrap();
        assert!(!graph.contains(mid));
        assert_eq!(graph.parent(leaf), Some(r2));
        let _ = graph.evaluate().unwrap();
        assert_vec3_approx(
            graph.world_matrix(leaf).unwrap().w_axis.truncate(),
            Vec3::new(0.0, 5.0, 2.0),
            1e-5,
        );

        // Remove r2 subtree entirely.
        let removed = graph.remove_node(r2).unwrap();
        assert_eq!(removed, 2);
        assert_eq!(graph.len(), 1);
        assert_eq!(graph.roots(), vec![r1]);
    }

    #[test]
    fn serde_json_round_trip_preserves_state() {
        let mut graph = SceneGraphEvaluator::new();
        let root = graph.add_root(
            "root",
            Transform::from_translation(Vec3::new(3.0, 4.0, 5.0)),
        );
        let child = graph
            .add_node(
                "child",
                Some(root),
                Transform::from_trs(
                    Vec3::new(1.0, 2.0, 3.0),
                    Quat::from_rotation_y(0.75),
                    Vec3::new(2.0, 2.0, 2.0),
                ),
            )
            .unwrap();
        let _ = graph.evaluate_with_trs().unwrap();

        let json = serde_json::to_string(&graph).unwrap();
        let mut restored: SceneGraphEvaluator = serde_json::from_str(&json).unwrap();

        assert_eq!(restored.len(), 2);
        assert_eq!(restored.node_name(child), Some("child"));
        assert_eq!(restored.world_matrix(child), graph.world_matrix(child));
        assert_eq!(
            restored.world_trs_cached(child),
            graph.world_trs_cached(child)
        );

        // Ensure restored graph continues allocating unique IDs.
        let extra = restored
            .add_node("extra", Some(child), Transform::IDENTITY)
            .unwrap();
        assert_ne!(extra, root);
        assert_ne!(extra, child);
        assert!(restored.evaluate().is_ok());
    }
}
