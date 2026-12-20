//! Standalone prefab asset serializer, instance spawner, field-level property
//! override diffing, revert-to-prefab, and apply-overrides-back workflows.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Epsilon used when diffing floating-point transform components.
const FLOAT_EPSILON: f32 = 1e-5;

/// Sequence counter used to produce unique sibling temp files during atomic saves.
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors returned by prefab validation, serialization, spawning, and override operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrefabError {
    /// The prefab contains no nodes.
    EmptyPrefab,
    /// The declared `root_local_id` does not exist in `nodes`.
    MissingRootNode(u64),
    /// Two nodes share the same `local_id` within a prefab.
    DuplicateLocalId(u64),
    /// A node references a parent `local_id` that does not exist in the prefab.
    InvalidParentRef { node: u64, parent: u64 },
    /// A parent chain forms a cycle.
    ParentCycle(u64),
    /// An instance was paired with a prefab whose `id` does not match `instance.prefab_id`.
    PrefabIdMismatch { expected: u64, actual: u64 },
    /// A target node `local_id` was not found in the prefab or instance.
    NodeNotFound(u64),
    /// A property override carried a JSON value incompatible with the target field.
    InvalidOverrideValue { field: String, reason: String },
    /// JSON serialization or deserialization failed.
    Serialization(String),
    /// Filesystem read, write, or rename failed.
    Io(String),
}

impl fmt::Display for PrefabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPrefab => write!(f, "prefab contains no nodes"),
            Self::MissingRootNode(id) => write!(f, "prefab root node {id} not found"),
            Self::DuplicateLocalId(id) => write!(f, "duplicate prefab local_id {id}"),
            Self::InvalidParentRef { node, parent } => {
                write!(f, "node {node} references missing parent {parent}")
            }
            Self::ParentCycle(id) => write!(f, "parent hierarchy cycle detected at node {id}"),
            Self::PrefabIdMismatch { expected, actual } => {
                write!(f, "prefab id mismatch: expected {expected}, got {actual}")
            }
            Self::NodeNotFound(id) => write!(f, "node local_id {id} not found"),
            Self::InvalidOverrideValue { field, reason } => {
                write!(f, "invalid override value for '{field}': {reason}")
            }
            Self::Serialization(msg) => write!(f, "prefab serialization error: {msg}"),
            Self::Io(msg) => write!(f, "prefab I/O error: {msg}"),
        }
    }
}

impl std::error::Error for PrefabError {}

/// Local transform stored on prefab nodes and spawned instance nodes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PrefabTransform {
    /// Local position in meters.
    pub position: Vec3,
    /// Local Euler rotation in degrees.
    pub rotation_deg: Vec3,
    /// Local non-uniform scale.
    pub scale: Vec3,
}

impl PrefabTransform {
    /// Identity transform at the origin with unit scale.
    pub const IDENTITY: Self = Self {
        position: Vec3::ZERO,
        rotation_deg: Vec3::ZERO,
        scale: Vec3::ONE,
    };
}

impl Default for PrefabTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// A single node definition inside a [`PrefabAsset`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrefabNode {
    /// Stable identifier local to the owning prefab asset.
    pub local_id: u64,
    /// Optional parent node `local_id` within the same prefab.
    pub parent_local_id: Option<u64>,
    /// Display name of the node.
    pub name: String,
    /// Local transform relative to parent (or spawn root).
    pub transform: PrefabTransform,
    /// Visibility flag.
    pub visible: bool,
    /// Arbitrary tags associated with the node.
    pub tags: Vec<String>,
    /// Extensible field/component property bag serialized deterministically by key.
    pub properties: BTreeMap<String, serde_json::Value>,
}

impl PrefabNode {
    /// Creates a new node with identity transform, visible state, and no tags or properties.
    pub fn new(local_id: u64, name: impl Into<String>, parent_local_id: Option<u64>) -> Self {
        Self {
            local_id,
            parent_local_id,
            name: name.into(),
            transform: PrefabTransform::IDENTITY,
            visible: true,
            tags: Vec::new(),
            properties: BTreeMap::new(),
        }
    }
}

/// Serializable, versioned prefab asset containing a validated hierarchy of nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrefabAsset {
    /// Unique identifier for this prefab asset.
    pub id: u64,
    /// Human-readable prefab name.
    pub name: String,
    /// Monotonic revision bumped whenever overrides are applied back.
    pub version: u32,
    /// `local_id` of the root node inside `nodes`.
    pub root_local_id: u64,
    /// Nodes belonging to this prefab hierarchy.
    pub nodes: Vec<PrefabNode>,
}

impl PrefabAsset {
    /// Constructs and validates a new prefab asset at version `1`.
    pub fn new(
        id: u64,
        name: impl Into<String>,
        root_local_id: u64,
        nodes: Vec<PrefabNode>,
    ) -> Result<Self, PrefabError> {
        let asset = Self {
            id,
            name: name.into(),
            version: 1,
            root_local_id,
            nodes,
        };
        asset.validate()?;
        Ok(asset)
    }

    /// Creates a single-node prefab asset from `root`.
    pub fn single(id: u64, name: impl Into<String>, root: PrefabNode) -> Result<Self, PrefabError> {
        let root_local_id = root.local_id;
        Self::new(id, name, root_local_id, vec![root])
    }

    /// Validates node uniqueness, root existence, parent references, and acyclicity.
    pub fn validate(&self) -> Result<(), PrefabError> {
        if self.nodes.is_empty() {
            return Err(PrefabError::EmptyPrefab);
        }

        let mut parent_map = BTreeMap::new();
        for node in &self.nodes {
            if parent_map
                .insert(node.local_id, node.parent_local_id)
                .is_some()
            {
                return Err(PrefabError::DuplicateLocalId(node.local_id));
            }
        }

        if !parent_map.contains_key(&self.root_local_id) {
            return Err(PrefabError::MissingRootNode(self.root_local_id));
        }

        for (&local_id, &parent_id) in &parent_map {
            if let Some(pid) = parent_id
                && !parent_map.contains_key(&pid)
            {
                return Err(PrefabError::InvalidParentRef {
                    node: local_id,
                    parent: pid,
                });
            }
        }

        for &start in parent_map.keys() {
            let mut visited = BTreeSet::new();
            let mut current = Some(start);
            while let Some(id) = current {
                if !visited.insert(id) {
                    return Err(PrefabError::ParentCycle(id));
                }
                current = parent_map.get(&id).copied().flatten();
            }
        }

        Ok(())
    }

    /// Returns a shared reference to the node with `local_id`, if present.
    pub fn node(&self, local_id: u64) -> Option<&PrefabNode> {
        self.nodes.iter().find(|n| n.local_id == local_id)
    }

    /// Returns a mutable reference to the node with `local_id`, if present.
    pub fn node_mut(&mut self, local_id: u64) -> Option<&mut PrefabNode> {
        self.nodes.iter_mut().find(|n| n.local_id == local_id)
    }

    /// Returns the `local_id`s of direct children of `parent_local_id`.
    pub fn children_of(&self, parent_local_id: Option<u64>) -> Vec<u64> {
        self.nodes
            .iter()
            .filter(|n| n.parent_local_id == parent_local_id)
            .map(|n| n.local_id)
            .collect()
    }

    /// Returns all descendant `local_id`s of `root_local_id` in breadth-first order.
    pub fn descendants_of(&self, root_local_id: u64) -> Vec<u64> {
        let mut queue = vec![root_local_id];
        let mut result = Vec::new();
        let mut idx = 0;
        while idx < queue.len() {
            let current = queue[idx];
            idx += 1;
            for child in self.children_of(Some(current)) {
                if !queue.contains(&child) {
                    queue.push(child);
                    result.push(child);
                }
            }
        }
        result
    }

    /// Serializes this prefab to compact JSON.
    pub fn to_json(&self) -> Result<String, PrefabError> {
        serde_json::to_string(self).map_err(|e| PrefabError::Serialization(e.to_string()))
    }

    /// Serializes this prefab to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, PrefabError> {
        serde_json::to_string_pretty(self).map_err(|e| PrefabError::Serialization(e.to_string()))
    }

    /// Deserializes a prefab from JSON and validates its hierarchy.
    pub fn from_json(json: &str) -> Result<Self, PrefabError> {
        let asset: Self =
            serde_json::from_str(json).map_err(|e| PrefabError::Serialization(e.to_string()))?;
        asset.validate()?;
        Ok(asset)
    }

    /// Atomically writes this prefab as pretty-printed JSON to `path`.
    pub fn save_to_file(&self, path: &Path) -> Result<(), PrefabError> {
        self.validate()?;
        let json = self.to_json_pretty()?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| PrefabError::Io(e.to_string()))?;
        }
        let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("prefab");
        let tmp_path =
            path.with_file_name(format!(".{file_name}.{}.{seq}.tmp", std::process::id()));
        if let Err(err) = fs::write(&tmp_path, json.as_bytes()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(PrefabError::Io(err.to_string()));
        }
        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(PrefabError::Io(err.to_string()));
        }
        Ok(())
    }

    /// Reads, parses, and validates a prefab asset from `path`.
    pub fn load_from_file(path: &Path) -> Result<Self, PrefabError> {
        let raw = fs::read_to_string(path).map_err(|e| PrefabError::Io(e.to_string()))?;
        Self::from_json(&raw)
    }
}

/// Identifies a specific field on a prefab or instance node for override tracking.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PropertyField {
    /// Node display name (`String`).
    Name,
    /// Local position (`[f32; 3]`).
    Position,
    /// Local Euler rotation in degrees (`[f32; 3]`).
    RotationDeg,
    /// Local scale (`[f32; 3]`).
    Scale,
    /// Visibility flag (`bool`).
    Visible,
    /// Node tag list (`Vec<String>`).
    Tags,
    /// Named key inside the node's `properties` map.
    Property(String),
}

impl PropertyField {
    /// Returns a stable human-readable path segment for this field.
    pub fn as_path(&self) -> String {
        match self {
            Self::Name => "name".to_owned(),
            Self::Position => "transform.position".to_owned(),
            Self::RotationDeg => "transform.rotation_deg".to_owned(),
            Self::Scale => "transform.scale".to_owned(),
            Self::Visible => "visible".to_owned(),
            Self::Tags => "tags".to_owned(),
            Self::Property(key) => format!("properties.{key}"),
        }
    }
}

/// A single field-level override recorded against a prefab node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyOverride {
    /// Target node `local_id` within the source prefab.
    pub target_local_id: u64,
    /// Field on the node being overridden.
    pub field: PropertyField,
    /// New serialized field value, or `None` to remove a custom `Property(key)`.
    pub value: Option<serde_json::Value>,
}

impl PropertyOverride {
    /// Returns a canonical path string combining node ID and field path.
    pub fn canonical_path(&self) -> String {
        format!("node:{}/{}", self.target_local_id, self.field.as_path())
    }
}

/// A spawned runtime node belonging to a [`PrefabInstance`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnedNode {
    /// Unique entity ID assigned by the [`InstanceSpawner`].
    pub instance_entity_id: u64,
    /// Source node `local_id` in the originating [`PrefabAsset`].
    pub prefab_local_id: u64,
    /// Remapped parent entity ID in the target world.
    pub parent_entity_id: Option<u64>,
    /// Current node display name.
    pub name: String,
    /// Current local transform.
    pub transform: PrefabTransform,
    /// Current visibility flag.
    pub visible: bool,
    /// Current tag list.
    pub tags: Vec<String>,
    /// Current property bag.
    pub properties: BTreeMap<String, serde_json::Value>,
}

/// Live instance spawned from a [`PrefabAsset`] with tracked field-level overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrefabInstance {
    /// Unique identifier for this instance.
    pub instance_id: u64,
    /// Identifier of the source [`PrefabAsset`].
    pub prefab_id: u64,
    /// Revision of the prefab this instance is synced against.
    pub base_version: u32,
    /// Entity ID assigned to the instance's root node.
    pub root_entity_id: u64,
    /// Spawned nodes with remapped entity IDs.
    pub nodes: Vec<SpawnedNode>,
    /// Cached list of active field-level overrides relative to the source prefab.
    pub overrides: Vec<PropertyOverride>,
}

impl PrefabInstance {
    /// Returns a shared reference to the spawned node matching `prefab_local_id`.
    pub fn node_by_local_id(&self, prefab_local_id: u64) -> Option<&SpawnedNode> {
        self.nodes
            .iter()
            .find(|n| n.prefab_local_id == prefab_local_id)
    }

    /// Returns a mutable reference to the spawned node matching `prefab_local_id`.
    pub fn node_by_local_id_mut(&mut self, prefab_local_id: u64) -> Option<&mut SpawnedNode> {
        self.nodes
            .iter_mut()
            .find(|n| n.prefab_local_id == prefab_local_id)
    }

    /// Returns a shared reference to the spawned node matching `entity_id`.
    pub fn node_by_entity_id(&self, entity_id: u64) -> Option<&SpawnedNode> {
        self.nodes
            .iter()
            .find(|n| n.instance_entity_id == entity_id)
    }

    /// Returns whether the given `(local_id, field)` pair is currently overridden.
    pub fn has_override(&self, local_id: u64, field: &PropertyField) -> bool {
        self.overrides
            .iter()
            .any(|ov| ov.target_local_id == local_id && &ov.field == field)
    }

    /// Returns the number of cached overrides on this instance.
    pub fn override_count(&self) -> usize {
        self.overrides.len()
    }
}

/// Deterministic spawner that remaps prefab-local IDs into unique runtime entity IDs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceSpawner {
    next_instance_id: u64,
    next_entity_id: u64,
}

impl Default for InstanceSpawner {
    fn default() -> Self {
        Self::new()
    }
}

impl InstanceSpawner {
    /// Creates a spawner starting both instance and entity IDs at `1`.
    pub fn new() -> Self {
        Self::with_start_ids(1, 1)
    }

    /// Creates a spawner starting at explicit instance and entity IDs.
    pub fn with_start_ids(start_instance_id: u64, start_entity_id: u64) -> Self {
        Self {
            next_instance_id: start_instance_id,
            next_entity_id: start_entity_id,
        }
    }

    /// Next instance ID that will be allocated.
    pub fn next_instance_id(&self) -> u64 {
        self.next_instance_id
    }

    /// Next entity ID that will be allocated.
    pub fn next_entity_id(&self) -> u64 {
        self.next_entity_id
    }

    /// Spawns a new [`PrefabInstance`] from `prefab` with optional parent and root offset.
    pub fn spawn(
        &mut self,
        prefab: &PrefabAsset,
        parent_entity_id: Option<u64>,
        root_offset: Vec3,
    ) -> Result<PrefabInstance, PrefabError> {
        prefab.validate()?;

        let instance_id = self.next_instance_id;
        self.next_instance_id += 1;

        let mut id_map = BTreeMap::new();
        for node in &prefab.nodes {
            let entity_id = self.next_entity_id;
            self.next_entity_id += 1;
            id_map.insert(node.local_id, entity_id);
        }

        let root_entity_id = id_map[&prefab.root_local_id];
        let mut nodes = Vec::with_capacity(prefab.nodes.len());
        for src in &prefab.nodes {
            let is_root = src.local_id == prefab.root_local_id;
            let mut transform = src.transform;
            if is_root {
                transform.position += root_offset;
            }
            let mapped_parent = if is_root {
                parent_entity_id
            } else {
                src.parent_local_id
                    .and_then(|pid| id_map.get(&pid).copied())
            };
            nodes.push(SpawnedNode {
                instance_entity_id: id_map[&src.local_id],
                prefab_local_id: src.local_id,
                parent_entity_id: mapped_parent,
                name: src.name.clone(),
                transform,
                visible: src.visible,
                tags: src.tags.clone(),
                properties: src.properties.clone(),
            });
        }

        let mut instance = PrefabInstance {
            instance_id,
            prefab_id: prefab.id,
            base_version: prefab.version,
            root_entity_id,
            nodes,
            overrides: Vec::new(),
        };
        refresh_overrides(prefab, &mut instance)?;
        Ok(instance)
    }

    /// Spawns a new instance and immediately applies `initial_overrides`.
    pub fn spawn_with_overrides(
        &mut self,
        prefab: &PrefabAsset,
        parent_entity_id: Option<u64>,
        root_offset: Vec3,
        initial_overrides: &[PropertyOverride],
    ) -> Result<PrefabInstance, PrefabError> {
        let mut instance = self.spawn(prefab, parent_entity_id, root_offset)?;
        for ov in initial_overrides {
            let node = instance
                .node_by_local_id_mut(ov.target_local_id)
                .ok_or(PrefabError::NodeNotFound(ov.target_local_id))?;
            apply_override_to_spawned_node(node, ov)?;
        }
        refresh_overrides(prefab, &mut instance)?;
        Ok(instance)
    }

    /// Spawns multiple instances at the given root offsets.
    pub fn spawn_batch(
        &mut self,
        prefab: &PrefabAsset,
        parent_entity_id: Option<u64>,
        offsets: &[Vec3],
    ) -> Result<Vec<PrefabInstance>, PrefabError> {
        let mut out = Vec::with_capacity(offsets.len());
        for &offset in offsets {
            out.push(self.spawn(prefab, parent_entity_id, offset)?);
        }
        Ok(out)
    }
}

/// Computes all field-level overrides between `prefab` and `instance`.
///
/// Transform vectors are compared using [`FLOAT_EPSILON`] so round-tripped
/// floating-point values do not produce spurious diffs.
pub fn diff_instance(
    prefab: &PrefabAsset,
    instance: &PrefabInstance,
) -> Result<Vec<PropertyOverride>, PrefabError> {
    ensure_matching_prefab(prefab, instance)?;

    let mut overrides = Vec::new();
    for spawned in &instance.nodes {
        let base = prefab
            .node(spawned.prefab_local_id)
            .ok_or(PrefabError::NodeNotFound(spawned.prefab_local_id))?;
        diff_node_fields(base, spawned, &mut overrides)?;
    }

    overrides.sort_by(|a, b| {
        a.target_local_id
            .cmp(&b.target_local_id)
            .then_with(|| a.field.cmp(&b.field))
    });
    Ok(overrides)
}

/// Recomputes and stores `instance.overrides`, returning the active override count.
pub fn refresh_overrides(
    prefab: &PrefabAsset,
    instance: &mut PrefabInstance,
) -> Result<usize, PrefabError> {
    let diffs = diff_instance(prefab, instance)?;
    let count = diffs.len();
    instance.overrides = diffs;
    Ok(count)
}

/// Reverts a single field on one instance node back to the prefab default.
///
/// Returns `Ok(true)` if the field differed and was reverted, or `Ok(false)` if it
/// already matched the prefab.
pub fn revert_override(
    prefab: &PrefabAsset,
    instance: &mut PrefabInstance,
    target_local_id: u64,
    field: &PropertyField,
) -> Result<bool, PrefabError> {
    ensure_matching_prefab(prefab, instance)?;
    let base = prefab
        .node(target_local_id)
        .ok_or(PrefabError::NodeNotFound(target_local_id))?;
    let spawned = instance
        .node_by_local_id_mut(target_local_id)
        .ok_or(PrefabError::NodeNotFound(target_local_id))?;

    let changed = revert_single_field(base, spawned, field);
    refresh_overrides(prefab, instance)?;
    Ok(changed)
}

/// Reverts all overridden fields on a single instance node back to the prefab defaults.
///
/// Returns the number of fields that were reverted.
pub fn revert_node(
    prefab: &PrefabAsset,
    instance: &mut PrefabInstance,
    target_local_id: u64,
) -> Result<usize, PrefabError> {
    ensure_matching_prefab(prefab, instance)?;
    let base = prefab
        .node(target_local_id)
        .ok_or(PrefabError::NodeNotFound(target_local_id))?;
    let spawned = instance
        .node_by_local_id_mut(target_local_id)
        .ok_or(PrefabError::NodeNotFound(target_local_id))?;

    let mut pending = Vec::new();
    diff_node_fields(base, spawned, &mut pending)?;
    let mut reverted = 0;
    for ov in &pending {
        if revert_single_field(base, spawned, &ov.field) {
            reverted += 1;
        }
    }
    refresh_overrides(prefab, instance)?;
    Ok(reverted)
}

/// Reverts every overridden field across the entire instance back to `prefab`.
///
/// Also updates `instance.base_version` to match `prefab.version` and clears
/// `instance.overrides`. Returns the number of reverted fields.
pub fn revert_all(
    prefab: &PrefabAsset,
    instance: &mut PrefabInstance,
) -> Result<usize, PrefabError> {
    let diffs = diff_instance(prefab, instance)?;
    let reverted = diffs.len();
    for spawned in &mut instance.nodes {
        let base = prefab
            .node(spawned.prefab_local_id)
            .ok_or(PrefabError::NodeNotFound(spawned.prefab_local_id))?;
        spawned.name = base.name.clone();
        spawned.transform = base.transform;
        spawned.visible = base.visible;
        spawned.tags = base.tags.clone();
        spawned.properties = base.properties.clone();
    }
    instance.base_version = prefab.version;
    instance.overrides.clear();
    Ok(reverted)
}

/// Applies a single [`PropertyOverride`] directly onto `prefab`.
pub fn apply_override_to_prefab(
    prefab: &mut PrefabAsset,
    ov: &PropertyOverride,
) -> Result<(), PrefabError> {
    let node = prefab
        .node_mut(ov.target_local_id)
        .ok_or(PrefabError::NodeNotFound(ov.target_local_id))?;
    apply_override_to_prefab_node(node, ov)
}

/// Applies all overrides for `target_local_id` from `instance` back into `prefab`.
///
/// Bumps `prefab.version` if at least one field changed and refreshes `instance.overrides`.
pub fn apply_node_overrides_to_prefab(
    prefab: &mut PrefabAsset,
    instance: &mut PrefabInstance,
    target_local_id: u64,
) -> Result<usize, PrefabError> {
    let diffs: Vec<PropertyOverride> = diff_instance(prefab, instance)?
        .into_iter()
        .filter(|ov| ov.target_local_id == target_local_id)
        .collect();
    if diffs.is_empty() {
        refresh_overrides(prefab, instance)?;
        return Ok(0);
    }

    for ov in &diffs {
        apply_override_to_prefab(prefab, ov)?;
    }
    prefab.version += 1;
    instance.base_version = prefab.version;
    refresh_overrides(prefab, instance)?;
    Ok(diffs.len())
}

/// Applies every override from `instance` back into `prefab`.
///
/// Bumps `prefab.version` when at least one override is applied, syncs
/// `instance.base_version`, and clears `instance.overrides`.
pub fn apply_all_overrides_to_prefab(
    prefab: &mut PrefabAsset,
    instance: &mut PrefabInstance,
) -> Result<usize, PrefabError> {
    let diffs = diff_instance(prefab, instance)?;
    if diffs.is_empty() {
        instance.base_version = prefab.version;
        instance.overrides.clear();
        return Ok(0);
    }

    for ov in &diffs {
        apply_override_to_prefab(prefab, ov)?;
    }
    prefab.version += 1;
    instance.base_version = prefab.version;
    instance.overrides.clear();
    Ok(diffs.len())
}

/// Propagates updates from `prefab` into `instance` for all non-overridden fields,
/// keeping `instance.overrides` intact.
///
/// Returns the number of fields updated from the prefab.
pub fn propagate_prefab_to_instance(
    prefab: &PrefabAsset,
    instance: &mut PrefabInstance,
) -> Result<usize, PrefabError> {
    ensure_matching_prefab(prefab, instance)?;
    let preserved: BTreeSet<(u64, PropertyField)> = instance
        .overrides
        .iter()
        .map(|ov| (ov.target_local_id, ov.field.clone()))
        .collect();

    let mut updated = 0;
    for spawned in &mut instance.nodes {
        let base = prefab
            .node(spawned.prefab_local_id)
            .ok_or(PrefabError::NodeNotFound(spawned.prefab_local_id))?;
        let lid = spawned.prefab_local_id;

        if !preserved.contains(&(lid, PropertyField::Name)) && spawned.name != base.name {
            spawned.name = base.name.clone();
            updated += 1;
        }
        if !preserved.contains(&(lid, PropertyField::Position))
            && !vec3_approx_eq(spawned.transform.position, base.transform.position)
        {
            spawned.transform.position = base.transform.position;
            updated += 1;
        }
        if !preserved.contains(&(lid, PropertyField::RotationDeg))
            && !vec3_approx_eq(spawned.transform.rotation_deg, base.transform.rotation_deg)
        {
            spawned.transform.rotation_deg = base.transform.rotation_deg;
            updated += 1;
        }
        if !preserved.contains(&(lid, PropertyField::Scale))
            && !vec3_approx_eq(spawned.transform.scale, base.transform.scale)
        {
            spawned.transform.scale = base.transform.scale;
            updated += 1;
        }
        if !preserved.contains(&(lid, PropertyField::Visible)) && spawned.visible != base.visible {
            spawned.visible = base.visible;
            updated += 1;
        }
        if !preserved.contains(&(lid, PropertyField::Tags)) && spawned.tags != base.tags {
            spawned.tags = base.tags.clone();
            updated += 1;
        }

        let keys: BTreeSet<String> = base
            .properties
            .keys()
            .chain(spawned.properties.keys())
            .cloned()
            .collect();
        for key in keys {
            if preserved.contains(&(lid, PropertyField::Property(key.clone()))) {
                continue;
            }
            match (base.properties.get(&key), spawned.properties.get(&key)) {
                (Some(bv), Some(sv)) if bv == sv => {}
                (Some(bv), _) => {
                    spawned.properties.insert(key, bv.clone());
                    updated += 1;
                }
                (None, Some(_)) => {
                    spawned.properties.remove(&key);
                    updated += 1;
                }
                (None, None) => {}
            }
        }
    }

    instance.base_version = prefab.version;
    refresh_overrides(prefab, instance)?;
    Ok(updated)
}

fn ensure_matching_prefab(
    prefab: &PrefabAsset,
    instance: &PrefabInstance,
) -> Result<(), PrefabError> {
    if prefab.id != instance.prefab_id {
        return Err(PrefabError::PrefabIdMismatch {
            expected: prefab.id,
            actual: instance.prefab_id,
        });
    }
    Ok(())
}

fn vec3_approx_eq(a: Vec3, b: Vec3) -> bool {
    (a.x - b.x).abs() <= FLOAT_EPSILON
        && (a.y - b.y).abs() <= FLOAT_EPSILON
        && (a.z - b.z).abs() <= FLOAT_EPSILON
}

fn vec3_to_json(v: Vec3) -> Result<serde_json::Value, PrefabError> {
    serde_json::to_value(v.to_array()).map_err(|e| PrefabError::Serialization(e.to_string()))
}

fn json_to_vec3(
    field: &PropertyField,
    value: Option<&serde_json::Value>,
) -> Result<Vec3, PrefabError> {
    let val = value.ok_or_else(|| PrefabError::InvalidOverrideValue {
        field: field.as_path(),
        reason: "expected [f32; 3], got null/none".to_owned(),
    })?;
    let arr: [f32; 3] =
        serde_json::from_value(val.clone()).map_err(|e| PrefabError::InvalidOverrideValue {
            field: field.as_path(),
            reason: e.to_string(),
        })?;
    Ok(Vec3::from_array(arr))
}

fn json_to_string(
    field: &PropertyField,
    value: Option<&serde_json::Value>,
) -> Result<String, PrefabError> {
    let val = value.ok_or_else(|| PrefabError::InvalidOverrideValue {
        field: field.as_path(),
        reason: "expected string, got null/none".to_owned(),
    })?;
    serde_json::from_value(val.clone()).map_err(|e| PrefabError::InvalidOverrideValue {
        field: field.as_path(),
        reason: e.to_string(),
    })
}

fn json_to_bool(
    field: &PropertyField,
    value: Option<&serde_json::Value>,
) -> Result<bool, PrefabError> {
    let val = value.ok_or_else(|| PrefabError::InvalidOverrideValue {
        field: field.as_path(),
        reason: "expected bool, got null/none".to_owned(),
    })?;
    serde_json::from_value(val.clone()).map_err(|e| PrefabError::InvalidOverrideValue {
        field: field.as_path(),
        reason: e.to_string(),
    })
}

fn json_to_tags(
    field: &PropertyField,
    value: Option<&serde_json::Value>,
) -> Result<Vec<String>, PrefabError> {
    let val = value.ok_or_else(|| PrefabError::InvalidOverrideValue {
        field: field.as_path(),
        reason: "expected string array, got null/none".to_owned(),
    })?;
    serde_json::from_value(val.clone()).map_err(|e| PrefabError::InvalidOverrideValue {
        field: field.as_path(),
        reason: e.to_string(),
    })
}

fn diff_node_fields(
    base: &PrefabNode,
    spawned: &SpawnedNode,
    out: &mut Vec<PropertyOverride>,
) -> Result<(), PrefabError> {
    let lid = base.local_id;

    if spawned.name != base.name {
        out.push(PropertyOverride {
            target_local_id: lid,
            field: PropertyField::Name,
            value: Some(serde_json::Value::String(spawned.name.clone())),
        });
    }
    if !vec3_approx_eq(spawned.transform.position, base.transform.position) {
        out.push(PropertyOverride {
            target_local_id: lid,
            field: PropertyField::Position,
            value: Some(vec3_to_json(spawned.transform.position)?),
        });
    }
    if !vec3_approx_eq(spawned.transform.rotation_deg, base.transform.rotation_deg) {
        out.push(PropertyOverride {
            target_local_id: lid,
            field: PropertyField::RotationDeg,
            value: Some(vec3_to_json(spawned.transform.rotation_deg)?),
        });
    }
    if !vec3_approx_eq(spawned.transform.scale, base.transform.scale) {
        out.push(PropertyOverride {
            target_local_id: lid,
            field: PropertyField::Scale,
            value: Some(vec3_to_json(spawned.transform.scale)?),
        });
    }
    if spawned.visible != base.visible {
        out.push(PropertyOverride {
            target_local_id: lid,
            field: PropertyField::Visible,
            value: Some(serde_json::Value::Bool(spawned.visible)),
        });
    }
    if spawned.tags != base.tags {
        let val = serde_json::to_value(&spawned.tags)
            .map_err(|e| PrefabError::Serialization(e.to_string()))?;
        out.push(PropertyOverride {
            target_local_id: lid,
            field: PropertyField::Tags,
            value: Some(val),
        });
    }

    let keys: BTreeSet<&str> = base
        .properties
        .keys()
        .chain(spawned.properties.keys())
        .map(String::as_str)
        .collect();
    for key in keys {
        match (base.properties.get(key), spawned.properties.get(key)) {
            (Some(bv), Some(sv)) if bv == sv => {}
            (_, Some(sv)) => out.push(PropertyOverride {
                target_local_id: lid,
                field: PropertyField::Property(key.to_owned()),
                value: Some(sv.clone()),
            }),
            (Some(_), None) => out.push(PropertyOverride {
                target_local_id: lid,
                field: PropertyField::Property(key.to_owned()),
                value: None,
            }),
            (None, None) => {}
        }
    }

    Ok(())
}

fn revert_single_field(
    base: &PrefabNode,
    spawned: &mut SpawnedNode,
    field: &PropertyField,
) -> bool {
    match field {
        PropertyField::Name if spawned.name != base.name => {
            spawned.name = base.name.clone();
            true
        }
        PropertyField::Position
            if !vec3_approx_eq(spawned.transform.position, base.transform.position) =>
        {
            spawned.transform.position = base.transform.position;
            true
        }
        PropertyField::RotationDeg
            if !vec3_approx_eq(spawned.transform.rotation_deg, base.transform.rotation_deg) =>
        {
            spawned.transform.rotation_deg = base.transform.rotation_deg;
            true
        }
        PropertyField::Scale if !vec3_approx_eq(spawned.transform.scale, base.transform.scale) => {
            spawned.transform.scale = base.transform.scale;
            true
        }
        PropertyField::Visible if spawned.visible != base.visible => {
            spawned.visible = base.visible;
            true
        }
        PropertyField::Tags if spawned.tags != base.tags => {
            spawned.tags = base.tags.clone();
            true
        }
        PropertyField::Property(key) => {
            match (base.properties.get(key), spawned.properties.get(key)) {
                (Some(bv), Some(sv)) if bv == sv => false,
                (Some(bv), _) => {
                    spawned.properties.insert(key.clone(), bv.clone());
                    true
                }
                (None, Some(_)) => {
                    spawned.properties.remove(key);
                    true
                }
                (None, None) => false,
            }
        }
        _ => false,
    }
}

fn apply_override_to_prefab_node(
    node: &mut PrefabNode,
    ov: &PropertyOverride,
) -> Result<(), PrefabError> {
    let val = ov.value.as_ref();
    match &ov.field {
        PropertyField::Name => node.name = json_to_string(&ov.field, val)?,
        PropertyField::Position => node.transform.position = json_to_vec3(&ov.field, val)?,
        PropertyField::RotationDeg => node.transform.rotation_deg = json_to_vec3(&ov.field, val)?,
        PropertyField::Scale => node.transform.scale = json_to_vec3(&ov.field, val)?,
        PropertyField::Visible => node.visible = json_to_bool(&ov.field, val)?,
        PropertyField::Tags => node.tags = json_to_tags(&ov.field, val)?,
        PropertyField::Property(key) => {
            if let Some(v) = val {
                node.properties.insert(key.clone(), v.clone());
            } else {
                node.properties.remove(key);
            }
        }
    }
    Ok(())
}

fn apply_override_to_spawned_node(
    node: &mut SpawnedNode,
    ov: &PropertyOverride,
) -> Result<(), PrefabError> {
    let val = ov.value.as_ref();
    match &ov.field {
        PropertyField::Name => node.name = json_to_string(&ov.field, val)?,
        PropertyField::Position => node.transform.position = json_to_vec3(&ov.field, val)?,
        PropertyField::RotationDeg => node.transform.rotation_deg = json_to_vec3(&ov.field, val)?,
        PropertyField::Scale => node.transform.scale = json_to_vec3(&ov.field, val)?,
        PropertyField::Visible => node.visible = json_to_bool(&ov.field, val)?,
        PropertyField::Tags => node.tags = json_to_tags(&ov.field, val)?,
        PropertyField::Property(key) => {
            if let Some(v) = val {
                node.properties.insert(key.clone(), v.clone());
            } else {
                node.properties.remove(key);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_turret_prefab() -> PrefabAsset {
        let mut root = PrefabNode::new(1, "TurretBase", None);
        root.transform.position = Vec3::new(0.0, 0.0, 0.0);
        root.tags = vec!["structure".to_owned(), "combat".to_owned()];
        root.properties.insert("hp".to_owned(), json!(100));
        root.properties.insert("team".to_owned(), json!("blue"));

        let mut barrel = PrefabNode::new(2, "TurretBarrel", Some(1));
        barrel.transform.position = Vec3::new(0.0, 1.5, 0.5);
        barrel.properties.insert("damage".to_owned(), json!(25));

        PrefabAsset::new(42, "TurretPrefab", 1, vec![root, barrel]).unwrap()
    }

    #[test]
    fn json_round_trip_preserves_prefab_exactly() {
        let prefab = sample_turret_prefab();
        let json = prefab.to_json_pretty().unwrap();
        let decoded = PrefabAsset::from_json(&json).unwrap();
        assert_eq!(decoded, prefab);
        assert_eq!(decoded.to_json().unwrap(), prefab.to_json().unwrap());
    }

    #[test]
    fn file_save_and_load_round_trip() {
        let prefab = sample_turret_prefab();
        let dir =
            std::env::temp_dir().join(format!("cairn_prefab_instance_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("nested/turret.prefab.json");

        prefab.save_to_file(&path).unwrap();
        let loaded = PrefabAsset::load_from_file(&path).unwrap();
        assert_eq!(loaded, prefab);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_catches_invalid_hierarchies() {
        assert_eq!(
            PrefabAsset::new(1, "Empty", 1, vec![]),
            Err(PrefabError::EmptyPrefab)
        );
        assert_eq!(
            PrefabAsset::new(1, "BadRoot", 99, vec![PrefabNode::new(1, "A", None)]),
            Err(PrefabError::MissingRootNode(99))
        );
        assert_eq!(
            PrefabAsset::new(
                1,
                "Dup",
                1,
                vec![PrefabNode::new(1, "A", None), PrefabNode::new(1, "B", None)],
            ),
            Err(PrefabError::DuplicateLocalId(1))
        );
        assert_eq!(
            PrefabAsset::new(1, "BadParent", 1, vec![PrefabNode::new(1, "A", Some(7))]),
            Err(PrefabError::InvalidParentRef { node: 1, parent: 7 })
        );
        assert_eq!(
            PrefabAsset::new(
                1,
                "Cycle",
                1,
                vec![
                    PrefabNode::new(1, "A", Some(2)),
                    PrefabNode::new(2, "B", Some(1)),
                ],
            ),
            Err(PrefabError::ParentCycle(1))
        );
    }

    #[test]
    fn spawner_remaps_ids_preserves_hierarchy_and_applies_offset() {
        let prefab = sample_turret_prefab();
        let mut spawner = InstanceSpawner::with_start_ids(10, 100);

        let inst = spawner
            .spawn(&prefab, Some(50), Vec3::new(10.0, 2.0, -3.0))
            .unwrap();
        assert_eq!(inst.instance_id, 10);
        assert_eq!(inst.prefab_id, 42);
        assert_eq!(inst.root_entity_id, 100);
        assert_eq!(inst.nodes.len(), 2);

        let root = inst.node_by_local_id(1).unwrap();
        let barrel = inst.node_by_local_id(2).unwrap();
        assert_eq!(root.parent_entity_id, Some(50));
        assert_eq!(root.transform.position, Vec3::new(10.0, 2.0, -3.0));
        assert_eq!(barrel.parent_entity_id, Some(root.instance_entity_id));
        assert_eq!(barrel.transform.position, Vec3::new(0.0, 1.5, 0.5));
        assert_eq!(inst.override_count(), 1);
        assert!(inst.has_override(1, &PropertyField::Position));
    }

    #[test]
    fn batch_spawn_allocates_disjoint_ids() {
        let prefab = sample_turret_prefab();
        let mut spawner = InstanceSpawner::new();
        let batch = spawner
            .spawn_batch(&prefab, None, &[Vec3::ZERO, Vec3::X * 5.0, Vec3::X * 10.0])
            .unwrap();
        assert_eq!(batch.len(), 3);
        let entity_ids: BTreeSet<u64> = batch
            .iter()
            .flat_map(|i| i.nodes.iter().map(|n| n.instance_entity_id))
            .collect();
        assert_eq!(entity_ids.len(), 6);
    }

    #[test]
    fn diff_detects_field_level_changes_and_ignores_epsilon_noise() {
        let prefab = sample_turret_prefab();
        let mut spawner = InstanceSpawner::new();
        let mut inst = spawner.spawn(&prefab, None, Vec3::ZERO).unwrap();
        assert!(diff_instance(&prefab, &inst).unwrap().is_empty());

        let root = inst.node_by_local_id_mut(1).unwrap();
        root.transform.position += Vec3::new(1e-6, -2e-6, 0.0);
        assert!(diff_instance(&prefab, &inst).unwrap().is_empty());

        let root = inst.node_by_local_id_mut(1).unwrap();
        root.name = "HeavyTurret".to_owned();
        root.transform.rotation_deg = Vec3::new(0.0, 45.0, 0.0);
        root.transform.scale = Vec3::splat(1.25);
        root.visible = false;
        root.tags.push("boss".to_owned());
        root.properties.insert("hp".to_owned(), json!(250));
        root.properties.insert("armor".to_owned(), json!(10));
        root.properties.remove("team");

        let count = refresh_overrides(&prefab, &mut inst).unwrap();
        assert_eq!(count, 8);
        assert!(inst.has_override(1, &PropertyField::Name));
        assert!(inst.has_override(1, &PropertyField::RotationDeg));
        assert!(inst.has_override(1, &PropertyField::Scale));
        assert!(inst.has_override(1, &PropertyField::Visible));
        assert!(inst.has_override(1, &PropertyField::Tags));
        assert!(inst.has_override(1, &PropertyField::Property("hp".to_owned())));
        assert!(inst.has_override(1, &PropertyField::Property("armor".to_owned())));
        assert!(inst.has_override(1, &PropertyField::Property("team".to_owned())));
    }

    #[test]
    fn revert_single_field_node_and_all() {
        let prefab = sample_turret_prefab();
        let mut spawner = InstanceSpawner::new();
        let mut inst = spawner.spawn(&prefab, None, Vec3::ZERO).unwrap();

        let root = inst.node_by_local_id_mut(1).unwrap();
        root.name = "Alt".to_owned();
        root.visible = false;
        root.properties.insert("hp".to_owned(), json!(999));

        let barrel = inst.node_by_local_id_mut(2).unwrap();
        barrel.properties.insert("damage".to_owned(), json!(60));

        assert_eq!(refresh_overrides(&prefab, &mut inst).unwrap(), 4);

        assert!(revert_override(&prefab, &mut inst, 1, &PropertyField::Name).unwrap());
        assert!(!revert_override(&prefab, &mut inst, 1, &PropertyField::Name).unwrap());
        assert_eq!(inst.node_by_local_id(1).unwrap().name, "TurretBase");
        assert_eq!(inst.override_count(), 3);

        assert_eq!(revert_node(&prefab, &mut inst, 1).unwrap(), 2);
        assert_eq!(inst.override_count(), 1);
        assert!(inst.has_override(2, &PropertyField::Property("damage".to_owned())));

        assert_eq!(revert_all(&prefab, &mut inst).unwrap(), 1);
        assert_eq!(inst.override_count(), 0);
        assert_eq!(
            inst.node_by_local_id(2).unwrap().properties.get("damage"),
            Some(&json!(25))
        );
    }

    #[test]
    fn apply_overrides_back_updates_prefab_and_bumps_version() {
        let mut prefab = sample_turret_prefab();
        let mut spawner = InstanceSpawner::new();
        let mut inst = spawner.spawn(&prefab, None, Vec3::ZERO).unwrap();

        inst.node_by_local_id_mut(1)
            .unwrap()
            .properties
            .insert("hp".to_owned(), json!(500));
        inst.node_by_local_id_mut(1)
            .unwrap()
            .properties
            .remove("team");
        inst.node_by_local_id_mut(2)
            .unwrap()
            .properties
            .insert("damage".to_owned(), json!(40));

        assert_eq!(
            apply_node_overrides_to_prefab(&mut prefab, &mut inst, 2).unwrap(),
            1
        );
        assert_eq!(prefab.version, 2);
        assert_eq!(
            prefab.node(2).unwrap().properties.get("damage"),
            Some(&json!(40))
        );
        assert_eq!(inst.override_count(), 2);

        assert_eq!(
            apply_all_overrides_to_prefab(&mut prefab, &mut inst).unwrap(),
            2
        );
        assert_eq!(prefab.version, 3);
        assert_eq!(inst.base_version, 3);
        assert_eq!(inst.override_count(), 0);
        assert_eq!(
            prefab.node(1).unwrap().properties.get("hp"),
            Some(&json!(500))
        );
        assert!(!prefab.node(1).unwrap().properties.contains_key("team"));
    }

    #[test]
    fn propagate_prefab_updates_preserves_instance_overrides() {
        let mut prefab = sample_turret_prefab();
        let mut spawner = InstanceSpawner::new();
        let mut inst = spawner.spawn(&prefab, None, Vec3::ZERO).unwrap();

        // Instance overrides hp, leaves team and barrel damage untouched.
        inst.node_by_local_id_mut(1)
            .unwrap()
            .properties
            .insert("hp".to_owned(), json!(777));
        refresh_overrides(&prefab, &mut inst).unwrap();

        // Source prefab evolves.
        prefab.version = 2;
        prefab
            .node_mut(1)
            .unwrap()
            .properties
            .insert("hp".to_owned(), json!(200));
        prefab
            .node_mut(1)
            .unwrap()
            .properties
            .insert("team".to_owned(), json!("red"));
        prefab.node_mut(2).unwrap().visible = false;

        let updated = propagate_prefab_to_instance(&prefab, &mut inst).unwrap();
        assert_eq!(updated, 2);
        assert_eq!(inst.base_version, 2);
        assert_eq!(
            inst.node_by_local_id(1).unwrap().properties.get("hp"),
            Some(&json!(777))
        );
        assert_eq!(
            inst.node_by_local_id(1).unwrap().properties.get("team"),
            Some(&json!("red"))
        );
        assert!(!inst.node_by_local_id(2).unwrap().visible);
        assert_eq!(inst.override_count(), 1);
        assert!(inst.has_override(1, &PropertyField::Property("hp".to_owned())));
    }

    #[test]
    fn spawn_with_overrides_and_error_paths() {
        let prefab = sample_turret_prefab();
        let mut spawner = InstanceSpawner::new();
        let initial = vec![
            PropertyOverride {
                target_local_id: 1,
                field: PropertyField::Visible,
                value: Some(json!(false)),
            },
            PropertyOverride {
                target_local_id: 2,
                field: PropertyField::Property("element".to_owned()),
                value: Some(json!("fire")),
            },
        ];

        let inst = spawner
            .spawn_with_overrides(&prefab, None, Vec3::ZERO, &initial)
            .unwrap();
        assert!(!inst.node_by_local_id(1).unwrap().visible);
        assert_eq!(
            inst.node_by_local_id(2).unwrap().properties.get("element"),
            Some(&json!("fire"))
        );
        assert_eq!(inst.override_count(), 2);

        let wrong_prefab =
            PrefabAsset::single(999, "Other", PrefabNode::new(1, "Other", None)).unwrap();
        assert_eq!(
            diff_instance(&wrong_prefab, &inst),
            Err(PrefabError::PrefabIdMismatch {
                expected: 999,
                actual: 42
            })
        );

        let mut mutable_prefab = sample_turret_prefab();
        let bad_ov = PropertyOverride {
            target_local_id: 1,
            field: PropertyField::Visible,
            value: Some(json!("not_a_bool")),
        };
        assert!(matches!(
            apply_override_to_prefab(&mut mutable_prefab, &bad_ov),
            Err(PrefabError::InvalidOverrideValue { .. })
        ));
    }
}
