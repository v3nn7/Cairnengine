//! Hierarchy manipulation helpers for scene/editor node trees.
//!
//! Provides a standalone [`HierarchyTree`] with cycle-safe reparenting,
//! sibling reordering, recursive subtree cloning, recursive visibility/lock/expand
//! toggles, and [`HierarchySelection`] with Shift/Ctrl multi-select semantics.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Unique identifier for a node in a [`HierarchyTree`].
pub type NodeId = u64;

/// A single node stored inside a [`HierarchyTree`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HierarchyNode {
    /// Stable identifier of this node.
    pub id: NodeId,
    /// Display name shown in hierarchy views.
    pub name: String,
    /// Parent node identifier, or `None` if this is a root node.
    pub parent: Option<NodeId>,
    /// Ordered list of direct child node identifiers.
    pub children: Vec<NodeId>,
    /// Local visibility flag (effective visibility also depends on ancestors).
    pub visible: bool,
    /// Local lock flag preventing edits in editor tooling.
    pub locked: bool,
    /// Whether this node's children are expanded in tree views.
    pub expanded: bool,
}

impl HierarchyNode {
    /// Creates a new visible, unlocked, expanded node with no children.
    pub fn new(id: NodeId, name: impl Into<String>, parent: Option<NodeId>) -> Self {
        Self {
            id,
            name: name.into(),
            parent,
            children: Vec::new(),
            visible: true,
            locked: false,
            expanded: true,
        }
    }
}

/// Errors produced by [`HierarchyTree`] operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HierarchyError {
    /// The referenced node does not exist in the tree.
    NodeNotFound(NodeId),
    /// The requested parent node does not exist in the tree.
    ParentNotFound(NodeId),
    /// Attempted to make a node its own parent.
    SelfParenting(NodeId),
    /// Reparenting `node` under `new_parent` would introduce a cycle.
    CycleDetected {
        /// Node being moved.
        node: NodeId,
        /// Proposed parent that is a descendant of `node`.
        new_parent: NodeId,
    },
    /// Attempted to insert a node with an ID that is already present.
    DuplicateId(NodeId),
    /// A parent/child link invariant was violated.
    InvalidLink {
        /// Node whose link failed validation.
        node: NodeId,
        /// Expected parent reference.
        expected_parent: Option<NodeId>,
        /// Actual parent reference stored on the node.
        actual_parent: Option<NodeId>,
    },
}

impl fmt::Display for HierarchyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeNotFound(id) => write!(f, "hierarchy node {id} not found"),
            Self::ParentNotFound(id) => write!(f, "parent node {id} not found"),
            Self::SelfParenting(id) => write!(f, "node {id} cannot be parented to itself"),
            Self::CycleDetected { node, new_parent } => {
                write!(
                    f,
                    "reparenting node {node} under descendant {new_parent} would create a cycle"
                )
            }
            Self::DuplicateId(id) => write!(f, "hierarchy node id {id} already exists"),
            Self::InvalidLink {
                node,
                expected_parent,
                actual_parent,
            } => write!(
                f,
                "invalid parent link on node {node}: expected {expected_parent:?}, found {actual_parent:?}"
            ),
        }
    }
}

impl std::error::Error for HierarchyError {}

/// Keyboard modifier state for hierarchy click selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SelectModifiers {
    /// Range selection modifier (`Shift`).
    pub shift: bool,
    /// Additive/toggle selection modifier (`Ctrl` / `Cmd`).
    pub ctrl: bool,
}

impl SelectModifiers {
    /// No modifiers pressed (single selection).
    pub const NONE: Self = Self {
        shift: false,
        ctrl: false,
    };

    /// Only `Shift` pressed (range selection).
    pub const SHIFT: Self = Self {
        shift: true,
        ctrl: false,
    };

    /// Only `Ctrl` / `Cmd` pressed (toggle selection).
    pub const CTRL: Self = Self {
        shift: false,
        ctrl: true,
    };

    /// Both `Shift` and `Ctrl` / `Cmd` pressed (additive range selection).
    pub const SHIFT_CTRL: Self = Self {
        shift: true,
        ctrl: true,
    };
}

/// Drop target position relative to another node during drag-and-drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DropPosition {
    /// Insert immediately before the target node among its siblings.
    Before(NodeId),
    /// Insert immediately after the target node among its siblings.
    After(NodeId),
    /// Reparent as the last child of the target node.
    Inside(NodeId),
}

/// Multi-selection state supporting single click, Ctrl-toggle, and Shift-range.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HierarchySelection {
    selected: BTreeSet<NodeId>,
    anchor: Option<NodeId>,
    primary: Option<NodeId>,
}

impl HierarchySelection {
    /// Creates an empty selection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if no nodes are selected.
    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// Returns the number of selected nodes.
    pub fn len(&self) -> usize {
        self.selected.len()
    }

    /// Returns `true` if `id` is currently selected.
    pub fn contains(&self, id: NodeId) -> bool {
        self.selected.contains(&id)
    }

    /// Returns the most recently focused/clicked node, if any.
    pub fn primary(&self) -> Option<NodeId> {
        self.primary
    }

    /// Returns the anchor node used for Shift-range selection, if any.
    pub fn anchor(&self) -> Option<NodeId> {
        self.anchor
    }

    /// Iterates over all selected node IDs in ascending ID order.
    pub fn iter(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.selected.iter().copied()
    }

    /// Returns all selected node IDs as a `Vec` in ascending ID order.
    pub fn as_vec(&self) -> Vec<NodeId> {
        self.selected.iter().copied().collect()
    }

    /// Clears all selected nodes as well as anchor and primary markers.
    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.primary = None;
    }

    /// Replaces the selection with a single node.
    pub fn set_single(&mut self, id: NodeId) {
        self.selected.clear();
        self.selected.insert(id);
        self.anchor = Some(id);
        self.primary = Some(id);
    }

    /// Toggles membership of `id` (standard Ctrl-click behavior).
    pub fn toggle(&mut self, id: NodeId) {
        if self.selected.remove(&id) {
            if self.primary == Some(id) {
                self.primary = self.selected.iter().next_back().copied();
            }
            if self.anchor == Some(id) {
                self.anchor = self.primary;
            }
        } else {
            self.selected.insert(id);
            self.anchor = Some(id);
            self.primary = Some(id);
        }
    }

    /// Selects a contiguous range in `visible_order` from `anchor` to `target`.
    ///
    /// When `additive` is `false`, any previously selected nodes outside the
    /// range are cleared. When `additive` is `true`, the range is unioned with
    /// the existing selection.
    pub fn select_range(&mut self, visible_order: &[NodeId], target: NodeId, additive: bool) {
        let Some(target_idx) = visible_order.iter().position(|&id| id == target) else {
            if additive {
                self.selected.insert(target);
                self.anchor = Some(target);
                self.primary = Some(target);
            } else {
                self.set_single(target);
            }
            return;
        };

        let anchor_idx = self
            .anchor
            .and_then(|anchor| visible_order.iter().position(|&id| id == anchor))
            .unwrap_or(target_idx);

        let (start, end) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };

        if !additive {
            self.selected.clear();
        }
        for &id in &visible_order[start..=end] {
            self.selected.insert(id);
        }
        if self.anchor.is_none() || visible_order.get(anchor_idx).copied() != self.anchor {
            self.anchor = Some(visible_order[anchor_idx]);
        }
        self.primary = Some(target);
    }

    /// Applies a click on `clicked` according to `modifiers` and `visible_order`.
    pub fn handle_click(
        &mut self,
        visible_order: &[NodeId],
        clicked: NodeId,
        modifiers: SelectModifiers,
    ) {
        match (modifiers.shift, modifiers.ctrl) {
            (false, false) => self.set_single(clicked),
            (false, true) => self.toggle(clicked),
            (true, false) => self.select_range(visible_order, clicked, false),
            (true, true) => self.select_range(visible_order, clicked, true),
        }
    }

    /// Removes any selected IDs that no longer exist in `tree`.
    pub fn retain_existing(&mut self, tree: &HierarchyTree) {
        self.selected.retain(|&id| tree.contains(id));
        if let Some(anchor) = self.anchor
            && !tree.contains(anchor)
        {
            self.anchor = None;
        }
        if let Some(primary) = self.primary
            && !tree.contains(primary)
        {
            self.primary = self.selected.iter().next_back().copied();
        }
    }

    /// Returns only the top-level selected nodes whose ancestors are not also selected.
    ///
    /// Useful before drag-reparenting, cloning, or deleting so nested selections
    /// are not processed twice.
    pub fn top_level_in(&self, tree: &HierarchyTree) -> Vec<NodeId> {
        let mut result = Vec::new();
        for id in tree.all_order() {
            if !self.selected.contains(&id) {
                continue;
            }
            let has_selected_ancestor = tree
                .ancestors(id)
                .into_iter()
                .any(|anc| self.selected.contains(&anc));
            if !has_selected_ancestor {
                result.push(id);
            }
        }
        result
    }
}

/// Tree container supporting safe structural and recursive hierarchy operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HierarchyTree {
    nodes: BTreeMap<NodeId, HierarchyNode>,
    roots: Vec<NodeId>,
    next_id: NodeId,
}

impl Default for HierarchyTree {
    fn default() -> Self {
        Self::new()
    }
}

impl HierarchyTree {
    /// Creates an empty hierarchy tree.
    pub fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            roots: Vec::new(),
            next_id: 1,
        }
    }

    /// Allocates the next unused [`NodeId`].
    pub fn alloc_id(&mut self) -> NodeId {
        let mut id = self.next_id.max(1);
        while self.nodes.contains_key(&id) {
            id = id.wrapping_add(1).max(1);
        }
        self.next_id = id.wrapping_add(1).max(1);
        id
    }

    /// Returns the total number of nodes in the tree.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` if the tree contains no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Returns `true` if a node with `id` exists in the tree.
    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    /// Returns a reference to the node with `id`, if present.
    pub fn get(&self, id: NodeId) -> Option<&HierarchyNode> {
        self.nodes.get(&id)
    }

    /// Returns a mutable reference to the node with `id`, if present.
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut HierarchyNode> {
        self.nodes.get_mut(&id)
    }

    /// Returns the ordered list of root node IDs.
    pub fn roots(&self) -> &[NodeId] {
        &self.roots
    }

    /// Returns the ordered children of `parent`, or root IDs if `parent` is `None`.
    pub fn children_of(&self, parent: Option<NodeId>) -> &[NodeId] {
        match parent {
            Some(pid) => self
                .nodes
                .get(&pid)
                .map_or(&[], |node| node.children.as_slice()),
            None => &self.roots,
        }
    }

    /// Adds a new node with an auto-allocated ID under `parent`.
    pub fn add_node(
        &mut self,
        name: impl Into<String>,
        parent: Option<NodeId>,
    ) -> Result<NodeId, HierarchyError> {
        if let Some(pid) = parent
            && !self.nodes.contains_key(&pid)
        {
            return Err(HierarchyError::ParentNotFound(pid));
        }
        let id = self.alloc_id();
        let node = HierarchyNode::new(id, name, parent);
        self.nodes.insert(id, node);
        match parent {
            Some(pid) => {
                if let Some(p) = self.nodes.get_mut(&pid) {
                    p.children.push(id);
                }
            }
            None => self.roots.push(id),
        }
        Ok(id)
    }

    /// Inserts a node with an explicit ID. Any pre-populated `children` list is cleared.
    pub fn insert_node(&mut self, mut node: HierarchyNode) -> Result<(), HierarchyError> {
        if self.nodes.contains_key(&node.id) {
            return Err(HierarchyError::DuplicateId(node.id));
        }
        if let Some(pid) = node.parent {
            if pid == node.id {
                return Err(HierarchyError::SelfParenting(node.id));
            }
            if !self.nodes.contains_key(&pid) {
                return Err(HierarchyError::ParentNotFound(pid));
            }
        }
        let id = node.id;
        let parent = node.parent;
        node.children.clear();
        self.nodes.insert(id, node);
        match parent {
            Some(pid) => {
                if let Some(p) = self.nodes.get_mut(&pid) {
                    p.children.push(id);
                }
            }
            None => self.roots.push(id),
        }
        if id >= self.next_id {
            self.next_id = id.wrapping_add(1).max(1);
        }
        Ok(())
    }

    /// Removes `id` and all of its descendants, returning the removed nodes in pre-order.
    pub fn remove_subtree(&mut self, id: NodeId) -> Result<Vec<HierarchyNode>, HierarchyError> {
        if !self.nodes.contains_key(&id) {
            return Err(HierarchyError::NodeNotFound(id));
        }
        let to_remove = self.subtree_ids(id);
        let parent = self.nodes.get(&id).and_then(|n| n.parent);
        self.detach_from_parent(id, parent);

        let mut removed = Vec::with_capacity(to_remove.len());
        for nid in to_remove {
            if let Some(node) = self.nodes.remove(&nid) {
                removed.push(node);
            }
        }
        Ok(removed)
    }

    /// Returns `true` if `ancestor` is a strict ancestor of `descendant`.
    pub fn is_ancestor(&self, ancestor: NodeId, descendant: NodeId) -> bool {
        let mut current = self.nodes.get(&descendant).and_then(|n| n.parent);
        let mut steps = 0;
        while let Some(pid) = current {
            if pid == ancestor {
                return true;
            }
            steps += 1;
            if steps > self.nodes.len() {
                break;
            }
            current = self.nodes.get(&pid).and_then(|n| n.parent);
        }
        false
    }

    /// Returns `true` if `candidate` equals `node` or is a strict ancestor of `node`.
    pub fn is_ancestor_or_self(&self, candidate: NodeId, node: NodeId) -> bool {
        candidate == node || self.is_ancestor(candidate, node)
    }

    /// Returns `true` if reparenting `node` under `new_parent` would create a cycle.
    pub fn would_create_cycle(&self, node: NodeId, new_parent: Option<NodeId>) -> bool {
        match new_parent {
            None => false,
            Some(pid) => self.is_ancestor_or_self(node, pid),
        }
    }

    /// Returns the chain of ancestors from direct parent up to the root.
    pub fn ancestors(&self, id: NodeId) -> Vec<NodeId> {
        let mut result = Vec::new();
        let mut current = self.nodes.get(&id).and_then(|n| n.parent);
        let mut steps = 0;
        while let Some(pid) = current {
            result.push(pid);
            steps += 1;
            if steps > self.nodes.len() {
                break;
            }
            current = self.nodes.get(&pid).and_then(|n| n.parent);
        }
        result
    }

    /// Returns the zero-based nesting depth of `id` (`0` for root nodes).
    pub fn depth(&self, id: NodeId) -> Option<usize> {
        self.nodes.get(&id)?;
        Some(self.ancestors(id).len())
    }

    /// Returns all node IDs in the subtree rooted at `id` in pre-order DFS.
    pub fn subtree_ids(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.collect_subtree(id, false, &mut out);
        out
    }

    /// Returns all node IDs in full pre-order DFS, ignoring `expanded` state.
    pub fn all_order(&self) -> Vec<NodeId> {
        let mut out = Vec::with_capacity(self.nodes.len());
        for &root in &self.roots {
            self.collect_subtree(root, false, &mut out);
        }
        out
    }

    /// Returns node IDs currently visible in a collapsed tree view (pre-order DFS).
    pub fn visible_order(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        for &root in &self.roots {
            self.collect_subtree(root, true, &mut out);
        }
        out
    }

    /// Returns the effective visibility of `id` (true iff `id` and all ancestors are visible).
    pub fn effective_visibility(&self, id: NodeId) -> Option<bool> {
        let node = self.nodes.get(&id)?;
        if !node.visible {
            return Some(false);
        }
        for anc in self.ancestors(id) {
            if let Some(a) = self.nodes.get(&anc)
                && !a.visible
            {
                return Some(false);
            }
        }
        Some(true)
    }

    /// Returns the effective lock state of `id` (true iff `id` or any ancestor is locked).
    pub fn effective_locked(&self, id: NodeId) -> Option<bool> {
        let node = self.nodes.get(&id)?;
        if node.locked {
            return Some(true);
        }
        for anc in self.ancestors(id) {
            if let Some(a) = self.nodes.get(&anc)
                && a.locked
            {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Returns the zero-based index of `id` among its siblings.
    pub fn sibling_index(&self, id: NodeId) -> Option<usize> {
        let parent = self.nodes.get(&id)?.parent;
        self.children_of(parent).iter().position(|&cid| cid == id)
    }

    /// Reparents `node` under `new_parent`, rejecting self-parenting and cycles.
    ///
    /// If `insert_index` is `None`, the node is appended as the last child.
    /// When moving within the same parent, `insert_index` is interpreted in the
    /// sibling list before removal and clamped cleanly.
    pub fn reparent(
        &mut self,
        node: NodeId,
        new_parent: Option<NodeId>,
        insert_index: Option<usize>,
    ) -> Result<(), HierarchyError> {
        let old_parent = self
            .nodes
            .get(&node)
            .ok_or(HierarchyError::NodeNotFound(node))?
            .parent;

        if let Some(pid) = new_parent {
            if pid == node {
                return Err(HierarchyError::SelfParenting(node));
            }
            if !self.nodes.contains_key(&pid) {
                return Err(HierarchyError::ParentNotFound(pid));
            }
            if self.is_ancestor(node, pid) {
                return Err(HierarchyError::CycleDetected {
                    node,
                    new_parent: pid,
                });
            }
        }

        if old_parent == new_parent {
            let target_idx = insert_index.unwrap_or_else(|| self.children_of(new_parent).len());
            self.reorder_sibling(node, target_idx)?;
            return Ok(());
        }

        self.detach_from_parent(node, old_parent);

        if let Some(n) = self.nodes.get_mut(&node) {
            n.parent = new_parent;
        }

        let siblings = self.siblings_mut(new_parent);
        let idx = insert_index.unwrap_or(siblings.len()).min(siblings.len());
        siblings.insert(idx, node);
        Ok(())
    }

    /// Reparents a batch of nodes atomically (validating all before mutating any).
    ///
    /// Nested selections are pruned so only top-level nodes are moved, preserving
    /// their order in the tree. Returns the list of nodes that were actually moved.
    pub fn reparent_batch(
        &mut self,
        ids: &[NodeId],
        new_parent: Option<NodeId>,
        insert_index: Option<usize>,
    ) -> Result<Vec<NodeId>, HierarchyError> {
        if let Some(pid) = new_parent
            && !self.nodes.contains_key(&pid)
        {
            return Err(HierarchyError::ParentNotFound(pid));
        }

        let id_set: BTreeSet<NodeId> = ids.iter().copied().collect();
        for &id in &id_set {
            if !self.nodes.contains_key(&id) {
                return Err(HierarchyError::NodeNotFound(id));
            }
            if let Some(pid) = new_parent {
                if pid == id {
                    return Err(HierarchyError::SelfParenting(id));
                }
                if self.is_ancestor(id, pid) {
                    return Err(HierarchyError::CycleDetected {
                        node: id,
                        new_parent: pid,
                    });
                }
            }
        }

        let mut top_level = Vec::new();
        for id in self.all_order() {
            if !id_set.contains(&id) {
                continue;
            }
            let has_ancestor = self.ancestors(id).into_iter().any(|a| id_set.contains(&a));
            if !has_ancestor {
                top_level.push(id);
            }
        }

        let mut next_idx = insert_index;
        for &id in &top_level {
            let old_parent = self.nodes.get(&id).and_then(|n| n.parent);
            let old_idx = self.sibling_index(id);
            self.reparent(id, new_parent, next_idx)?;
            if let Some(idx) = next_idx {
                if old_parent == new_parent
                    && let Some(prev) = old_idx
                    && prev < idx
                {
                    next_idx = Some(idx);
                } else {
                    next_idx = Some(idx + 1);
                }
            }
        }

        Ok(top_level)
    }

    /// Moves `node` according to a drag-and-drop [`DropPosition`].
    pub fn move_drop(
        &mut self,
        node: NodeId,
        position: DropPosition,
    ) -> Result<(), HierarchyError> {
        if !self.nodes.contains_key(&node) {
            return Err(HierarchyError::NodeNotFound(node));
        }
        match position {
            DropPosition::Inside(target) => self.reparent(node, Some(target), None),
            DropPosition::Before(target) => {
                if target == node {
                    return Ok(());
                }
                let target_node = self
                    .nodes
                    .get(&target)
                    .ok_or(HierarchyError::NodeNotFound(target))?;
                let target_parent = target_node.parent;
                let target_idx = self.sibling_index(target).unwrap_or(0);
                let adjusted = if self.nodes.get(&node).and_then(|n| n.parent) == target_parent
                    && let Some(cur_idx) = self.sibling_index(node)
                    && cur_idx < target_idx
                {
                    target_idx.saturating_sub(1)
                } else {
                    target_idx
                };
                self.reparent(node, target_parent, Some(adjusted))
            }
            DropPosition::After(target) => {
                if target == node {
                    return Ok(());
                }
                let target_node = self
                    .nodes
                    .get(&target)
                    .ok_or(HierarchyError::NodeNotFound(target))?;
                let target_parent = target_node.parent;
                let target_idx = self.sibling_index(target).unwrap_or(0);
                let adjusted = if self.nodes.get(&node).and_then(|n| n.parent) == target_parent
                    && let Some(cur_idx) = self.sibling_index(node)
                    && cur_idx < target_idx
                {
                    target_idx
                } else {
                    target_idx + 1
                };
                self.reparent(node, target_parent, Some(adjusted))
            }
        }
    }

    /// Reorders `id` within its current sibling list to `new_index` (clamped).
    ///
    /// Returns the node's final sibling index.
    pub fn reorder_sibling(
        &mut self,
        id: NodeId,
        new_index: usize,
    ) -> Result<usize, HierarchyError> {
        let parent = self
            .nodes
            .get(&id)
            .ok_or(HierarchyError::NodeNotFound(id))?
            .parent;
        let siblings = self.siblings_mut(parent);
        let Some(cur_idx) = siblings.iter().position(|&cid| cid == id) else {
            return Err(HierarchyError::InvalidLink {
                node: id,
                expected_parent: parent,
                actual_parent: parent,
            });
        };
        let clamped = new_index.min(siblings.len().saturating_sub(1));
        if cur_idx != clamped {
            let item = siblings.remove(cur_idx);
            siblings.insert(clamped, item);
        }
        Ok(clamped)
    }

    /// Moves `id` one slot earlier among its siblings. Returns `true` if moved.
    pub fn move_sibling_up(&mut self, id: NodeId) -> Result<bool, HierarchyError> {
        let cur = self
            .sibling_index(id)
            .ok_or(HierarchyError::NodeNotFound(id))?;
        if cur == 0 {
            return Ok(false);
        }
        self.reorder_sibling(id, cur - 1)?;
        Ok(true)
    }

    /// Moves `id` one slot later among its siblings. Returns `true` if moved.
    pub fn move_sibling_down(&mut self, id: NodeId) -> Result<bool, HierarchyError> {
        let parent = self
            .nodes
            .get(&id)
            .ok_or(HierarchyError::NodeNotFound(id))?
            .parent;
        let len = self.children_of(parent).len();
        let cur = self
            .sibling_index(id)
            .ok_or(HierarchyError::NodeNotFound(id))?;
        if cur + 1 >= len {
            return Ok(false);
        }
        self.reorder_sibling(id, cur + 1)?;
        Ok(true)
    }

    /// Moves `id` to the first slot among its siblings. Returns `true` if moved.
    pub fn move_sibling_to_top(&mut self, id: NodeId) -> Result<bool, HierarchyError> {
        let cur = self
            .sibling_index(id)
            .ok_or(HierarchyError::NodeNotFound(id))?;
        if cur == 0 {
            return Ok(false);
        }
        self.reorder_sibling(id, 0)?;
        Ok(true)
    }

    /// Moves `id` to the last slot among its siblings. Returns `true` if moved.
    pub fn move_sibling_to_bottom(&mut self, id: NodeId) -> Result<bool, HierarchyError> {
        let parent = self
            .nodes
            .get(&id)
            .ok_or(HierarchyError::NodeNotFound(id))?
            .parent;
        let len = self.children_of(parent).len();
        let cur = self
            .sibling_index(id)
            .ok_or(HierarchyError::NodeNotFound(id))?;
        if cur + 1 >= len {
            return Ok(false);
        }
        self.reorder_sibling(id, len - 1)?;
        Ok(true)
    }

    /// Swaps two siblings sharing the same parent. Returns `false` if they have different parents or are equal.
    pub fn swap_siblings(&mut self, a: NodeId, b: NodeId) -> Result<bool, HierarchyError> {
        let parent_a = self
            .nodes
            .get(&a)
            .ok_or(HierarchyError::NodeNotFound(a))?
            .parent;
        let parent_b = self
            .nodes
            .get(&b)
            .ok_or(HierarchyError::NodeNotFound(b))?
            .parent;
        if a == b || parent_a != parent_b {
            return Ok(false);
        }
        let siblings = self.siblings_mut(parent_a);
        let idx_a = siblings.iter().position(|&cid| cid == a);
        let idx_b = siblings.iter().position(|&cid| cid == b);
        if let (Some(ia), Some(ib)) = (idx_a, idx_b) {
            siblings.swap(ia, ib);
            return Ok(true);
        }
        Ok(false)
    }

    /// Recursively clones the subtree rooted at `root_id` under `target_parent`.
    ///
    /// Returns `(new_root_id, id_remap)` where `id_remap` lists `(old_id, new_id)`
    /// pairs in pre-order. `name_suffix` is appended only to the cloned root node.
    /// Cloning into a descendant of `root_id` is safe because the source subtree
    /// is snapshotted before any new nodes are inserted.
    pub fn clone_subtree(
        &mut self,
        root_id: NodeId,
        target_parent: Option<NodeId>,
        insert_index: Option<usize>,
        name_suffix: &str,
    ) -> Result<(NodeId, Vec<(NodeId, NodeId)>), HierarchyError> {
        if !self.nodes.contains_key(&root_id) {
            return Err(HierarchyError::NodeNotFound(root_id));
        }
        if let Some(pid) = target_parent
            && !self.nodes.contains_key(&pid)
        {
            return Err(HierarchyError::ParentNotFound(pid));
        }

        let snapshot_ids = self.subtree_ids(root_id);
        let mut id_map = BTreeMap::new();
        let mut remap = Vec::with_capacity(snapshot_ids.len());
        let mut cloned_nodes = Vec::with_capacity(snapshot_ids.len());

        for &old_id in &snapshot_ids {
            let new_id = self.alloc_id();
            id_map.insert(old_id, new_id);
            remap.push((old_id, new_id));
            if let Some(src) = self.nodes.get(&old_id) {
                let name = if old_id == root_id && !name_suffix.is_empty() {
                    format!("{}{}", src.name, name_suffix)
                } else {
                    src.name.clone()
                };
                cloned_nodes.push((
                    old_id,
                    new_id,
                    name,
                    src.parent,
                    src.visible,
                    src.locked,
                    src.expanded,
                ));
            }
        }

        let new_root_id = id_map[&root_id];

        for (old_id, new_id, name, old_parent, visible, locked, expanded) in cloned_nodes {
            let new_parent = if old_id == root_id {
                target_parent
            } else {
                old_parent.and_then(|pid| id_map.get(&pid).copied())
            };
            let new_node = HierarchyNode {
                id: new_id,
                name,
                parent: new_parent,
                children: Vec::new(),
                visible,
                locked,
                expanded,
            };
            self.nodes.insert(new_id, new_node);
            if old_id == root_id {
                let siblings = self.siblings_mut(target_parent);
                let idx = insert_index.unwrap_or(siblings.len()).min(siblings.len());
                siblings.insert(idx, new_id);
            } else if let Some(pid) = new_parent
                && let Some(p) = self.nodes.get_mut(&pid)
            {
                p.children.push(new_id);
            }
        }

        Ok((new_root_id, remap))
    }

    /// Clones `root_id` immediately after itself inside the same parent.
    pub fn duplicate_in_place(
        &mut self,
        root_id: NodeId,
        name_suffix: &str,
    ) -> Result<(NodeId, Vec<(NodeId, NodeId)>), HierarchyError> {
        let parent = self
            .nodes
            .get(&root_id)
            .ok_or(HierarchyError::NodeNotFound(root_id))?
            .parent;
        let insert_idx = self.sibling_index(root_id).map(|i| i + 1);
        self.clone_subtree(root_id, parent, insert_idx, name_suffix)
    }

    /// Sets `visible` on `id` and every descendant. Returns the number of nodes updated.
    pub fn set_visibility_recursive(
        &mut self,
        id: NodeId,
        visible: bool,
    ) -> Result<usize, HierarchyError> {
        if !self.nodes.contains_key(&id) {
            return Err(HierarchyError::NodeNotFound(id));
        }
        let ids = self.subtree_ids(id);
        for &nid in &ids {
            if let Some(node) = self.nodes.get_mut(&nid) {
                node.visible = visible;
            }
        }
        Ok(ids.len())
    }

    /// Toggles `id`'s visibility and applies the new state recursively to its subtree.
    ///
    /// Returns `(new_visibility, updated_count)`.
    pub fn toggle_visibility_recursive(
        &mut self,
        id: NodeId,
    ) -> Result<(bool, usize), HierarchyError> {
        let current = self
            .nodes
            .get(&id)
            .ok_or(HierarchyError::NodeNotFound(id))?
            .visible;
        let new_state = !current;
        let count = self.set_visibility_recursive(id, new_state)?;
        Ok((new_state, count))
    }

    /// Sets `locked` on `id` and every descendant. Returns the number of nodes updated.
    pub fn set_locked_recursive(
        &mut self,
        id: NodeId,
        locked: bool,
    ) -> Result<usize, HierarchyError> {
        if !self.nodes.contains_key(&id) {
            return Err(HierarchyError::NodeNotFound(id));
        }
        let ids = self.subtree_ids(id);
        for &nid in &ids {
            if let Some(node) = self.nodes.get_mut(&nid) {
                node.locked = locked;
            }
        }
        Ok(ids.len())
    }

    /// Sets `expanded` on `id` and every descendant. Returns the number of nodes updated.
    pub fn set_expanded_recursive(
        &mut self,
        id: NodeId,
        expanded: bool,
    ) -> Result<usize, HierarchyError> {
        if !self.nodes.contains_key(&id) {
            return Err(HierarchyError::NodeNotFound(id));
        }
        let ids = self.subtree_ids(id);
        for &nid in &ids {
            if let Some(node) = self.nodes.get_mut(&nid) {
                node.expanded = expanded;
            }
        }
        Ok(ids.len())
    }

    /// Expands all ancestors of `id` so it becomes visible in `visible_order`.
    ///
    /// Returns the number of ancestor nodes that changed from collapsed to expanded.
    pub fn expand_to_node(&mut self, id: NodeId) -> Result<usize, HierarchyError> {
        if !self.nodes.contains_key(&id) {
            return Err(HierarchyError::NodeNotFound(id));
        }
        let ancestors = self.ancestors(id);
        let mut expanded_count = 0;
        for anc in ancestors {
            if let Some(node) = self.nodes.get_mut(&anc)
                && !node.expanded
            {
                node.expanded = true;
                expanded_count += 1;
            }
        }
        Ok(expanded_count)
    }

    /// Validates all parent/child links and verifies that every node is reachable from `roots`.
    pub fn validate(&self) -> Result<(), HierarchyError> {
        for &root_id in &self.roots {
            let root = self
                .nodes
                .get(&root_id)
                .ok_or(HierarchyError::NodeNotFound(root_id))?;
            if root.parent.is_some() {
                return Err(HierarchyError::InvalidLink {
                    node: root_id,
                    expected_parent: None,
                    actual_parent: root.parent,
                });
            }
        }

        for (&id, node) in &self.nodes {
            if let Some(pid) = node.parent {
                let parent = self
                    .nodes
                    .get(&pid)
                    .ok_or(HierarchyError::ParentNotFound(pid))?;
                if !parent.children.contains(&id) {
                    return Err(HierarchyError::InvalidLink {
                        node: id,
                        expected_parent: Some(pid),
                        actual_parent: node.parent,
                    });
                }
            } else if !self.roots.contains(&id) {
                return Err(HierarchyError::InvalidLink {
                    node: id,
                    expected_parent: None,
                    actual_parent: None,
                });
            }

            for &cid in &node.children {
                let child = self
                    .nodes
                    .get(&cid)
                    .ok_or(HierarchyError::NodeNotFound(cid))?;
                if child.parent != Some(id) {
                    return Err(HierarchyError::InvalidLink {
                        node: cid,
                        expected_parent: Some(id),
                        actual_parent: child.parent,
                    });
                }
            }
        }
        Ok(())
    }

    fn siblings_mut(&mut self, parent: Option<NodeId>) -> &mut Vec<NodeId> {
        match parent {
            Some(pid) => match self.nodes.get_mut(&pid) {
                Some(node) => &mut node.children,
                None => &mut self.roots,
            },
            None => &mut self.roots,
        }
    }

    fn detach_from_parent(&mut self, id: NodeId, parent: Option<NodeId>) {
        let siblings = self.siblings_mut(parent);
        siblings.retain(|&cid| cid != id);
    }

    fn collect_subtree(&self, id: NodeId, respect_expanded: bool, out: &mut Vec<NodeId>) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        out.push(id);
        if respect_expanded && !node.expanded {
            return;
        }
        for &cid in &node.children {
            self.collect_subtree(cid, respect_expanded, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tree() -> (HierarchyTree, NodeId, NodeId, NodeId, NodeId, NodeId) {
        let mut tree = HierarchyTree::new();
        let root_a = tree.add_node("RootA", None).unwrap();
        let child_1 = tree.add_node("Child1", Some(root_a)).unwrap();
        let grand_1 = tree.add_node("Grand1", Some(child_1)).unwrap();
        let child_2 = tree.add_node("Child2", Some(root_a)).unwrap();
        let root_b = tree.add_node("RootB", None).unwrap();
        (tree, root_a, child_1, grand_1, child_2, root_b)
    }

    #[test]
    fn build_and_validate_tree() {
        let (tree, root_a, child_1, grand_1, child_2, root_b) = sample_tree();
        assert_eq!(tree.len(), 5);
        assert_eq!(tree.roots(), &[root_a, root_b]);
        assert_eq!(tree.children_of(Some(root_a)), &[child_1, child_2]);
        assert_eq!(tree.depth(root_a), Some(0));
        assert_eq!(tree.depth(child_1), Some(1));
        assert_eq!(tree.depth(grand_1), Some(2));
        assert_eq!(
            tree.all_order(),
            vec![root_a, child_1, grand_1, child_2, root_b]
        );
        tree.validate().unwrap();
    }

    #[test]
    fn multi_select_single_ctrl_and_shift() {
        let (mut tree, root_a, child_1, grand_1, child_2, root_b) = sample_tree();
        let visible = tree.visible_order();
        let mut sel = HierarchySelection::new();

        // Single click
        sel.handle_click(&visible, child_1, SelectModifiers::NONE);
        assert_eq!(sel.as_vec(), vec![child_1]);
        assert_eq!(sel.primary(), Some(child_1));
        assert_eq!(sel.anchor(), Some(child_1));

        // Shift range downward
        sel.handle_click(&visible, child_2, SelectModifiers::SHIFT);
        assert_eq!(sel.as_vec(), vec![child_1, grand_1, child_2]);
        assert_eq!(sel.primary(), Some(child_2));
        assert_eq!(sel.anchor(), Some(child_1));

        // Ctrl toggle removes middle item
        sel.handle_click(&visible, grand_1, SelectModifiers::CTRL);
        assert_eq!(sel.as_vec(), vec![child_1, child_2]);

        // Ctrl toggle adds root_b
        sel.handle_click(&visible, root_b, SelectModifiers::CTRL);
        assert_eq!(sel.as_vec(), vec![child_1, child_2, root_b]);

        // Shift+Ctrl range from anchor (root_b) to child_2 keeps child_1
        sel.handle_click(&visible, child_2, SelectModifiers::SHIFT_CTRL);
        assert_eq!(sel.as_vec(), vec![child_1, child_2, root_b]);

        // Collapse root_a -> visible order shrinks
        tree.get_mut(root_a).unwrap().expanded = false;
        let collapsed = tree.visible_order();
        assert_eq!(collapsed, vec![root_a, root_b]);

        // Shift-select across collapsed tree only selects visible nodes
        sel.handle_click(&collapsed, root_a, SelectModifiers::NONE);
        sel.handle_click(&collapsed, root_b, SelectModifiers::SHIFT);
        assert_eq!(sel.as_vec(), vec![root_a, root_b]);
    }

    #[test]
    fn selection_top_level_and_retain() {
        let (mut tree, root_a, child_1, grand_1, _child_2, root_b) = sample_tree();
        let order = tree.all_order();
        let mut sel = HierarchySelection::new();
        sel.handle_click(&order, root_a, SelectModifiers::NONE);
        sel.handle_click(&order, child_1, SelectModifiers::CTRL);
        sel.handle_click(&order, grand_1, SelectModifiers::CTRL);
        sel.handle_click(&order, root_b, SelectModifiers::CTRL);

        assert_eq!(sel.top_level_in(&tree), vec![root_a, root_b]);

        tree.remove_subtree(child_1).unwrap();
        sel.retain_existing(&tree);
        assert_eq!(sel.as_vec(), vec![root_a, root_b]);
    }

    #[test]
    fn reparent_cycle_safe_and_self_rejected() {
        let (mut tree, root_a, child_1, grand_1, child_2, root_b) = sample_tree();

        assert_eq!(
            tree.reparent(root_a, Some(root_a), None),
            Err(HierarchyError::SelfParenting(root_a))
        );
        assert_eq!(
            tree.reparent(root_a, Some(grand_1), None),
            Err(HierarchyError::CycleDetected {
                node: root_a,
                new_parent: grand_1
            })
        );
        assert!(tree.would_create_cycle(root_a, Some(child_1)));
        assert!(!tree.would_create_cycle(child_2, Some(root_b)));

        // Valid reparent to another root
        tree.reparent(child_1, Some(root_b), Some(0)).unwrap();
        assert_eq!(tree.children_of(Some(root_b)), &[child_1]);
        assert_eq!(tree.children_of(Some(root_a)), &[child_2]);
        assert_eq!(tree.get(child_1).unwrap().parent, Some(root_b));
        tree.validate().unwrap();

        // Reparent back to root level
        tree.reparent(grand_1, None, Some(1)).unwrap();
        assert_eq!(tree.roots(), &[root_a, grand_1, root_b]);
        tree.validate().unwrap();
    }

    #[test]
    fn reparent_batch_atomic_and_nested() {
        let (mut tree, root_a, child_1, grand_1, child_2, root_b) = sample_tree();

        // Should fail atomically if any node would create a cycle
        let err = tree.reparent_batch(&[root_a, child_2], Some(grand_1), None);
        assert_eq!(
            err,
            Err(HierarchyError::CycleDetected {
                node: root_a,
                new_parent: grand_1
            })
        );
        assert_eq!(tree.children_of(Some(root_a)), &[child_1, child_2]);

        // Nested selection moves only top-level child_1 and child_2
        let moved = tree
            .reparent_batch(&[grand_1, child_2, child_1], Some(root_b), None)
            .unwrap();
        assert_eq!(moved, vec![child_1, child_2]);
        assert_eq!(tree.children_of(Some(root_b)), &[child_1, child_2]);
        assert_eq!(tree.get(grand_1).unwrap().parent, Some(child_1));
        tree.validate().unwrap();
    }

    #[test]
    fn move_drop_before_after_inside() {
        let (mut tree, root_a, child_1, _grand_1, child_2, root_b) = sample_tree();
        tree.move_drop(root_b, DropPosition::Before(child_2))
            .unwrap();
        assert_eq!(tree.children_of(Some(root_a)), &[child_1, root_b, child_2]);

        tree.move_drop(child_1, DropPosition::After(child_2))
            .unwrap();
        assert_eq!(tree.children_of(Some(root_a)), &[root_b, child_2, child_1]);

        tree.move_drop(child_2, DropPosition::Inside(root_b))
            .unwrap();
        assert_eq!(tree.children_of(Some(root_b)), &[child_2]);
        tree.validate().unwrap();
    }

    #[test]
    fn sibling_reorder_operations() {
        let mut tree = HierarchyTree::new();
        let root = tree.add_node("Root", None).unwrap();
        let a = tree.add_node("A", Some(root)).unwrap();
        let b = tree.add_node("B", Some(root)).unwrap();
        let c = tree.add_node("C", Some(root)).unwrap();
        let d = tree.add_node("D", Some(root)).unwrap();

        assert!(!tree.move_sibling_up(a).unwrap());
        assert!(!tree.move_sibling_down(d).unwrap());

        assert!(tree.move_sibling_down(a).unwrap());
        assert_eq!(tree.children_of(Some(root)), &[b, a, c, d]);

        assert!(tree.move_sibling_to_bottom(b).unwrap());
        assert_eq!(tree.children_of(Some(root)), &[a, c, d, b]);

        assert!(tree.move_sibling_to_top(d).unwrap());
        assert_eq!(tree.children_of(Some(root)), &[d, a, c, b]);

        assert!(tree.swap_siblings(a, c).unwrap());
        assert_eq!(tree.children_of(Some(root)), &[d, c, a, b]);

        // Clamped index
        let final_idx = tree.reorder_sibling(d, 99).unwrap();
        assert_eq!(final_idx, 3);
        assert_eq!(tree.children_of(Some(root)), &[c, a, b, d]);
        tree.validate().unwrap();
    }

    #[test]
    fn recursive_clone_and_clone_into_descendant() {
        let (mut tree, root_a, child_1, grand_1, child_2, root_b) = sample_tree();
        tree.get_mut(child_1).unwrap().visible = false;
        tree.get_mut(grand_1).unwrap().locked = true;

        let (cloned_root, remap) = tree.duplicate_in_place(root_a, " (Copy)").unwrap();
        assert_eq!(remap.len(), 4);
        assert_eq!(tree.roots(), &[root_a, cloned_root, root_b]);
        assert_eq!(tree.get(cloned_root).unwrap().name, "RootA (Copy)");

        let cloned_child_1 = remap.iter().find(|(old, _)| *old == child_1).unwrap().1;
        let cloned_grand_1 = remap.iter().find(|(old, _)| *old == grand_1).unwrap().1;
        assert_eq!(tree.get(cloned_child_1).unwrap().name, "Child1");
        assert!(!tree.get(cloned_child_1).unwrap().visible);
        assert!(tree.get(cloned_grand_1).unwrap().locked);
        tree.validate().unwrap();

        // Cloning subtree into its own descendant must terminate cleanly
        let (nested_clone, nested_remap) = tree
            .clone_subtree(child_1, Some(grand_1), None, "_Nested")
            .unwrap();
        assert_eq!(nested_remap.len(), 2);
        assert_eq!(tree.children_of(Some(grand_1)), &[nested_clone]);
        assert_eq!(tree.get(child_2).unwrap().parent, Some(root_a));
        tree.validate().unwrap();
    }

    #[test]
    fn recursive_visibility_lock_and_expand_toggles() {
        let (mut tree, root_a, child_1, grand_1, child_2, root_b) = sample_tree();

        // Hide RootA subtree recursively
        let (state, count) = tree.toggle_visibility_recursive(root_a).unwrap();
        assert!(!state);
        assert_eq!(count, 4);
        assert_eq!(tree.effective_visibility(grand_1), Some(false));
        assert_eq!(tree.effective_visibility(child_2), Some(false));
        assert_eq!(tree.effective_visibility(root_b), Some(true));

        // Unhide RootA subtree recursively
        let (state, count) = tree.toggle_visibility_recursive(root_a).unwrap();
        assert!(state);
        assert_eq!(count, 4);
        assert_eq!(tree.effective_visibility(grand_1), Some(true));

        // Lock child_1 propagates effectively to grand_1 only
        let locked_count = tree.set_locked_recursive(child_1, true).unwrap();
        assert_eq!(locked_count, 2);
        assert_eq!(tree.effective_locked(grand_1), Some(true));
        assert_eq!(tree.effective_locked(child_2), Some(false));

        // Collapse everything under root_a, then expand_to_node(grand_1)
        assert_eq!(tree.set_expanded_recursive(root_a, false).unwrap(), 4);
        assert_eq!(tree.visible_order(), vec![root_a, root_b]);
        assert_eq!(tree.expand_to_node(grand_1).unwrap(), 2);
        assert!(tree.visible_order().contains(&grand_1));
    }

    #[test]
    fn serde_roundtrip() {
        let (tree, root_a, child_1, _grand_1, _child_2, _root_b) = sample_tree();
        let json = serde_json::to_string(&tree).unwrap();
        let restored: HierarchyTree = serde_json::from_str(&json).unwrap();
        assert_eq!(tree, restored);
        restored.validate().unwrap();

        let mut sel = HierarchySelection::new();
        sel.handle_click(&tree.visible_order(), root_a, SelectModifiers::NONE);
        sel.handle_click(&tree.visible_order(), child_1, SelectModifiers::CTRL);
        let sel_json = serde_json::to_string(&sel).unwrap();
        let sel_restored: HierarchySelection = serde_json::from_str(&sel_json).unwrap();
        assert_eq!(sel, sel_restored);
    }
}
