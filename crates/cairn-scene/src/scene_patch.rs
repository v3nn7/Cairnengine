//! Structural entity/component diff builder, patch applier, and 3-way merge conflict detector.
//!
//! This module operates on deterministic [`SceneSnapshot`] graphs keyed by entity ID and
//! component name, with JSON payloads for arbitrary component schemas. It supports:
//! - Building minimal, invertible [`SceneDiff`] patches between two snapshots (including
//!   recursive JSON object field diffs).
//! - Strict precondition-checked patch application with hierarchy cycle detection.
//! - 3-way merging with automatic convergence on identical edits, field-level merging inside
//!   components, and structured [`MergeConflict`] reporting with configurable resolution
//!   strategies.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Stable entity identifier within a [`SceneSnapshot`].
pub type EntityId = u64;

/// Component type key within an [`EntitySnapshot`].
pub type ComponentKey = String;

/// Canonical, deterministic snapshot of a single entity and its components.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntitySnapshot {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    pub components: BTreeMap<ComponentKey, Value>,
}

impl EntitySnapshot {
    /// Creates a new entity snapshot with no parent and no components.
    pub fn new(id: EntityId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            parent: None,
            components: BTreeMap::new(),
        }
    }

    /// Builder helper to set the entity's parent.
    pub fn with_parent(mut self, parent: Option<EntityId>) -> Self {
        self.parent = parent;
        self
    }

    /// Builder helper to insert a component payload.
    pub fn with_component(mut self, key: impl Into<ComponentKey>, value: Value) -> Self {
        self.components.insert(key.into(), value);
        self
    }
}

/// Canonical, deterministic snapshot of a scene's entity hierarchy and component data.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneSnapshot {
    pub entities: BTreeMap<EntityId, EntitySnapshot>,
}

impl SceneSnapshot {
    /// Creates an empty scene snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces an entity in the snapshot.
    ///
    /// Returns the previous snapshot for `entity.id`, if one existed.
    pub fn insert_entity(&mut self, entity: EntitySnapshot) -> Option<EntitySnapshot> {
        self.entities.insert(entity.id, entity)
    }

    /// Removes an entity by ID and returns it if present.
    pub fn remove_entity(&mut self, id: EntityId) -> Option<EntitySnapshot> {
        self.entities.remove(&id)
    }

    /// Returns a reference to the entity with the given ID, if present.
    pub fn get_entity(&self, id: EntityId) -> Option<&EntitySnapshot> {
        self.entities.get(&id)
    }

    /// Returns a mutable reference to the entity with the given ID, if present.
    pub fn get_entity_mut(&mut self, id: EntityId) -> Option<&mut EntitySnapshot> {
        self.entities.get_mut(&id)
    }

    /// Validates that all non-`None` parent references exist and form no cycles.
    pub fn validate_hierarchy(&self) -> Result<(), PatchError> {
        for (&id, entity) in &self.entities {
            if let Some(parent_id) = entity.parent
                && !self.entities.contains_key(&parent_id)
            {
                return Err(PatchError::ParentNotFound {
                    entity_id: id,
                    parent_id,
                });
            }
        }
        if let Some(cycle) = find_hierarchy_cycle(self) {
            return Err(PatchError::CycleDetected { entity_ids: cycle });
        }
        Ok(())
    }
}

/// Reversible change to a single scalar field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange<T> {
    pub old: T,
    pub new: T,
}

impl<T: Clone> FieldChange<T> {
    /// Returns the inverse change swapping `old` and `new`.
    pub fn invert(&self) -> Self {
        Self {
            old: self.new.clone(),
            new: self.old.clone(),
        }
    }
}

/// Recursive structural diff for a JSON value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JsonDiff {
    /// Field was absent and is now present.
    Added(Value),
    /// Field was present and is now absent.
    Removed(Value),
    /// Value was replaced with a different value (or changed JSON type).
    Replaced { old: Value, new: Value },
    /// Both values are JSON objects; contains only keys that changed.
    Object(BTreeMap<String, JsonDiff>),
}

impl JsonDiff {
    /// Computes a minimal structural diff between two JSON values.
    /// Returns `None` if the values are equal.
    pub fn diff(old: &Value, new: &Value) -> Option<Self> {
        if old == new {
            return None;
        }
        match (old, new) {
            (Value::Object(old_map), Value::Object(new_map)) => {
                let mut changes = BTreeMap::new();
                for (k, old_v) in old_map {
                    match new_map.get(k) {
                        Some(new_v) => {
                            if let Some(sub) = Self::diff(old_v, new_v) {
                                changes.insert(k.clone(), sub);
                            }
                        }
                        None => {
                            changes.insert(k.clone(), JsonDiff::Removed(old_v.clone()));
                        }
                    }
                }
                for (k, new_v) in new_map {
                    if !old_map.contains_key(k) {
                        changes.insert(k.clone(), JsonDiff::Added(new_v.clone()));
                    }
                }
                if changes.is_empty() {
                    None
                } else {
                    Some(JsonDiff::Object(changes))
                }
            }
            _ => Some(JsonDiff::Replaced {
                old: old.clone(),
                new: new.clone(),
            }),
        }
    }

    /// Returns the inverse diff that reverts this change.
    pub fn invert(&self) -> Self {
        match self {
            JsonDiff::Added(v) => JsonDiff::Removed(v.clone()),
            JsonDiff::Removed(v) => JsonDiff::Added(v.clone()),
            JsonDiff::Replaced { old, new } => JsonDiff::Replaced {
                old: new.clone(),
                new: old.clone(),
            },
            JsonDiff::Object(map) => {
                JsonDiff::Object(map.iter().map(|(k, v)| (k.clone(), v.invert())).collect())
            }
        }
    }

    /// Applies this diff strictly to `value`, checking `old` preconditions.
    pub fn apply(
        &self,
        value: &Value,
        path: &str,
        entity_id: EntityId,
        component: &str,
    ) -> Result<Value, PatchError> {
        match self {
            JsonDiff::Replaced { old, new } => {
                if value != old {
                    return Err(PatchError::PreconditionMismatch {
                        entity_id,
                        path: format_component_path(component, path),
                        expected: old.clone(),
                        actual: value.clone(),
                    });
                }
                Ok(new.clone())
            }
            JsonDiff::Object(changes) => {
                let mut map = match value {
                    Value::Object(m) => m.clone(),
                    _ => {
                        return Err(PatchError::TypeMismatch {
                            entity_id,
                            path: format_component_path(component, path),
                            expected: "object",
                        });
                    }
                };
                for (k, sub_diff) in changes {
                    let sub_path = join_path(path, k);
                    match sub_diff {
                        JsonDiff::Added(v) => {
                            if map.contains_key(k) {
                                return Err(PatchError::FieldAlreadyExists {
                                    entity_id,
                                    path: format_component_path(component, &sub_path),
                                });
                            }
                            map.insert(k.clone(), v.clone());
                        }
                        JsonDiff::Removed(expected) => match map.remove(k) {
                            Some(actual) if &actual == expected => {}
                            Some(actual) => {
                                return Err(PatchError::PreconditionMismatch {
                                    entity_id,
                                    path: format_component_path(component, &sub_path),
                                    expected: expected.clone(),
                                    actual,
                                });
                            }
                            None => {
                                return Err(PatchError::FieldNotFound {
                                    entity_id,
                                    path: format_component_path(component, &sub_path),
                                });
                            }
                        },
                        JsonDiff::Replaced { .. } | JsonDiff::Object(_) => {
                            let cur = map.get(k).ok_or_else(|| PatchError::FieldNotFound {
                                entity_id,
                                path: format_component_path(component, &sub_path),
                            })?;
                            let updated = sub_diff.apply(cur, &sub_path, entity_id, component)?;
                            map.insert(k.clone(), updated);
                        }
                    }
                }
                Ok(Value::Object(map))
            }
            JsonDiff::Added(_) | JsonDiff::Removed(_) => Err(PatchError::TypeMismatch {
                entity_id,
                path: format_component_path(component, path),
                expected: "object entry",
            }),
        }
    }
}

/// Structural change to a single component on an entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ComponentDiff {
    /// Component was added with the given payload.
    Added(Value),
    /// Component was removed; stores the previous payload for inversion and validation.
    Removed(Value),
    /// Component payload was modified.
    Modified(JsonDiff),
}

impl ComponentDiff {
    /// Returns the inverse component change.
    pub fn invert(&self) -> Self {
        match self {
            ComponentDiff::Added(v) => ComponentDiff::Removed(v.clone()),
            ComponentDiff::Removed(v) => ComponentDiff::Added(v.clone()),
            ComponentDiff::Modified(diff) => ComponentDiff::Modified(diff.invert()),
        }
    }
}

/// Structural diff for an existing entity present in both snapshots.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EntityDiff {
    pub name: Option<FieldChange<String>>,
    pub parent: Option<FieldChange<Option<EntityId>>>,
    pub components: BTreeMap<ComponentKey, ComponentDiff>,
}

impl EntityDiff {
    /// Returns `true` if this diff contains no field or component changes.
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.parent.is_none() && self.components.is_empty()
    }

    /// Computes the diff between two snapshots of the same entity.
    /// Returns `None` if no fields or components changed.
    pub fn diff(old: &EntitySnapshot, new: &EntitySnapshot) -> Option<Self> {
        let name = (old.name != new.name).then(|| FieldChange {
            old: old.name.clone(),
            new: new.name.clone(),
        });
        let parent = (old.parent != new.parent).then_some(FieldChange {
            old: old.parent,
            new: new.parent,
        });

        let mut components = BTreeMap::new();
        for (key, old_val) in &old.components {
            match new.components.get(key) {
                Some(new_val) => {
                    if let Some(sub) = JsonDiff::diff(old_val, new_val) {
                        components.insert(key.clone(), ComponentDiff::Modified(sub));
                    }
                }
                None => {
                    components.insert(key.clone(), ComponentDiff::Removed(old_val.clone()));
                }
            }
        }
        for (key, new_val) in &new.components {
            if !old.components.contains_key(key) {
                components.insert(key.clone(), ComponentDiff::Added(new_val.clone()));
            }
        }

        let diff = Self {
            name,
            parent,
            components,
        };
        if diff.is_empty() { None } else { Some(diff) }
    }

    /// Returns the inverse entity diff.
    pub fn invert(&self) -> Self {
        Self {
            name: self.name.as_ref().map(FieldChange::invert),
            parent: self.parent.as_ref().map(FieldChange::invert),
            components: self
                .components
                .iter()
                .map(|(k, v)| (k.clone(), v.invert()))
                .collect(),
        }
    }
}

/// Summary counts for a [`SceneDiff`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffStats {
    pub entities_added: usize,
    pub entities_removed: usize,
    pub entities_modified: usize,
    pub components_added: usize,
    pub components_removed: usize,
    pub components_modified: usize,
}

/// Minimal structural diff between two [`SceneSnapshot`] instances.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneDiff {
    pub added_entities: BTreeMap<EntityId, EntitySnapshot>,
    pub removed_entities: BTreeMap<EntityId, EntitySnapshot>,
    pub modified_entities: BTreeMap<EntityId, EntityDiff>,
}

impl SceneDiff {
    /// Computes the structural diff required to transform `base` into `target`.
    pub fn diff(base: &SceneSnapshot, target: &SceneSnapshot) -> Self {
        let mut added_entities = BTreeMap::new();
        let mut removed_entities = BTreeMap::new();
        let mut modified_entities = BTreeMap::new();

        for (&id, base_ent) in &base.entities {
            match target.entities.get(&id) {
                Some(target_ent) => {
                    if let Some(ent_diff) = EntityDiff::diff(base_ent, target_ent) {
                        modified_entities.insert(id, ent_diff);
                    }
                }
                None => {
                    removed_entities.insert(id, base_ent.clone());
                }
            }
        }
        for (&id, target_ent) in &target.entities {
            if !base.entities.contains_key(&id) {
                added_entities.insert(id, target_ent.clone());
            }
        }

        Self {
            added_entities,
            removed_entities,
            modified_entities,
        }
    }

    /// Returns `true` if this diff represents no changes.
    pub fn is_empty(&self) -> bool {
        self.added_entities.is_empty()
            && self.removed_entities.is_empty()
            && self.modified_entities.is_empty()
    }

    /// Returns the inverse diff suitable for rollback/undo.
    pub fn invert(&self) -> Self {
        Self {
            added_entities: self.removed_entities.clone(),
            removed_entities: self.added_entities.clone(),
            modified_entities: self
                .modified_entities
                .iter()
                .map(|(&id, diff)| (id, diff.invert()))
                .collect(),
        }
    }

    /// Returns aggregate counts of entity and component changes.
    pub fn stats(&self) -> DiffStats {
        let mut stats = DiffStats {
            entities_added: self.added_entities.len(),
            entities_removed: self.removed_entities.len(),
            entities_modified: self.modified_entities.len(),
            ..DiffStats::default()
        };
        for ent in self.modified_entities.values() {
            for comp in ent.components.values() {
                match comp {
                    ComponentDiff::Added(_) => stats.components_added += 1,
                    ComponentDiff::Removed(_) => stats.components_removed += 1,
                    ComponentDiff::Modified(_) => stats.components_modified += 1,
                }
            }
        }
        stats
    }

    /// Returns all entity IDs touched by this diff in ascending order.
    pub fn changed_entity_ids(&self) -> BTreeSet<EntityId> {
        let mut ids = BTreeSet::new();
        ids.extend(self.added_entities.keys().copied());
        ids.extend(self.removed_entities.keys().copied());
        ids.extend(self.modified_entities.keys().copied());
        ids
    }

    /// Strictly applies this diff to `base`, returning a new [`SceneSnapshot`].
    ///
    /// Verifies entity existence, component/field `old` value preconditions, valid parent
    /// references, and absence of hierarchy cycles.
    pub fn apply(&self, base: &SceneSnapshot) -> Result<SceneSnapshot, PatchError> {
        let mut result = base.clone();

        for (&id, expected) in &self.removed_entities {
            match result.entities.remove(&id) {
                Some(actual) if &actual == expected => {}
                Some(actual) => {
                    return Err(PatchError::PreconditionMismatch {
                        entity_id: id,
                        path: "<entity>".to_string(),
                        expected: serde_json::to_value(expected).unwrap_or(Value::Null),
                        actual: serde_json::to_value(actual).unwrap_or(Value::Null),
                    });
                }
                None => return Err(PatchError::EntityNotFound { entity_id: id }),
            }
        }

        for (&id, entity) in &self.added_entities {
            if result.entities.contains_key(&id) {
                return Err(PatchError::EntityAlreadyExists { entity_id: id });
            }
            result.entities.insert(id, entity.clone());
        }

        for (&id, ent_diff) in &self.modified_entities {
            let entity = result
                .entities
                .get_mut(&id)
                .ok_or(PatchError::EntityNotFound { entity_id: id })?;

            if let Some(name_change) = &ent_diff.name {
                if entity.name != name_change.old {
                    return Err(PatchError::PreconditionMismatch {
                        entity_id: id,
                        path: "name".to_string(),
                        expected: Value::String(name_change.old.clone()),
                        actual: Value::String(entity.name.clone()),
                    });
                }
                entity.name = name_change.new.clone();
            }

            if let Some(parent_change) = &ent_diff.parent {
                if entity.parent != parent_change.old {
                    return Err(PatchError::PreconditionMismatch {
                        entity_id: id,
                        path: "parent".to_string(),
                        expected: serde_json::to_value(parent_change.old).unwrap_or(Value::Null),
                        actual: serde_json::to_value(entity.parent).unwrap_or(Value::Null),
                    });
                }
                entity.parent = parent_change.new;
            }

            for (comp_key, comp_diff) in &ent_diff.components {
                match comp_diff {
                    ComponentDiff::Added(val) => {
                        if entity.components.contains_key(comp_key) {
                            return Err(PatchError::ComponentAlreadyExists {
                                entity_id: id,
                                component: comp_key.clone(),
                            });
                        }
                        entity.components.insert(comp_key.clone(), val.clone());
                    }
                    ComponentDiff::Removed(expected) => match entity.components.remove(comp_key) {
                        Some(actual) if &actual == expected => {}
                        Some(actual) => {
                            return Err(PatchError::PreconditionMismatch {
                                entity_id: id,
                                path: comp_key.clone(),
                                expected: expected.clone(),
                                actual,
                            });
                        }
                        None => {
                            return Err(PatchError::ComponentNotFound {
                                entity_id: id,
                                component: comp_key.clone(),
                            });
                        }
                    },
                    ComponentDiff::Modified(json_diff) => {
                        let current = entity.components.get(comp_key).ok_or_else(|| {
                            PatchError::ComponentNotFound {
                                entity_id: id,
                                component: comp_key.clone(),
                            }
                        })?;
                        let updated = json_diff.apply(current, "", id, comp_key)?;
                        entity.components.insert(comp_key.clone(), updated);
                    }
                }
            }
        }

        result.validate_hierarchy()?;
        Ok(result)
    }
}

/// Errors returned during strict patch application or hierarchy validation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PatchError {
    EntityAlreadyExists {
        entity_id: EntityId,
    },
    EntityNotFound {
        entity_id: EntityId,
    },
    ComponentAlreadyExists {
        entity_id: EntityId,
        component: ComponentKey,
    },
    ComponentNotFound {
        entity_id: EntityId,
        component: ComponentKey,
    },
    FieldAlreadyExists {
        entity_id: EntityId,
        path: String,
    },
    FieldNotFound {
        entity_id: EntityId,
        path: String,
    },
    TypeMismatch {
        entity_id: EntityId,
        path: String,
        expected: &'static str,
    },
    PreconditionMismatch {
        entity_id: EntityId,
        path: String,
        expected: Value,
        actual: Value,
    },
    ParentNotFound {
        entity_id: EntityId,
        parent_id: EntityId,
    },
    CycleDetected {
        entity_ids: Vec<EntityId>,
    },
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatchError::EntityAlreadyExists { entity_id } => {
                write!(f, "entity {entity_id} already exists")
            }
            PatchError::EntityNotFound { entity_id } => {
                write!(f, "entity {entity_id} not found")
            }
            PatchError::ComponentAlreadyExists {
                entity_id,
                component,
            } => write!(
                f,
                "component '{component}' already exists on entity {entity_id}"
            ),
            PatchError::ComponentNotFound {
                entity_id,
                component,
            } => write!(f, "component '{component}' not found on entity {entity_id}"),
            PatchError::FieldAlreadyExists { entity_id, path } => {
                write!(f, "field '{path}' already exists on entity {entity_id}")
            }
            PatchError::FieldNotFound { entity_id, path } => {
                write!(f, "field '{path}' not found on entity {entity_id}")
            }
            PatchError::TypeMismatch {
                entity_id,
                path,
                expected,
            } => write!(
                f,
                "type mismatch at '{path}' on entity {entity_id}: expected {expected}"
            ),
            PatchError::PreconditionMismatch {
                entity_id,
                path,
                expected,
                actual,
            } => write!(
                f,
                "precondition mismatch at '{path}' on entity {entity_id}: expected {expected}, got {actual}"
            ),
            PatchError::ParentNotFound {
                entity_id,
                parent_id,
            } => write!(
                f,
                "entity {entity_id} references missing parent {parent_id}"
            ),
            PatchError::CycleDetected { entity_ids } => {
                write!(
                    f,
                    "hierarchy cycle detected involving entities {entity_ids:?}"
                )
            }
        }
    }
}

impl std::error::Error for PatchError {}

/// Side participating in a 3-way merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Ours,
    Theirs,
}

/// Policy controlling how detected conflicts are applied to the merged snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictStrategy {
    /// Record conflicts and leave the conflicting value at `base`.
    ReportConflicts,
    /// Record conflicts and pick the `ours` value.
    PreferOurs,
    /// Record conflicts and pick the `theirs` value.
    PreferTheirs,
}

/// Structured conflict record emitted by [`merge_three_way`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeConflict {
    pub kind: ConflictKind,
}

impl MergeConflict {
    fn new(kind: ConflictKind) -> Self {
        Self { kind }
    }
}

/// Specific kind of structural conflict detected during a 3-way scene merge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConflictKind {
    /// Both sides added the same entity ID with different snapshots.
    AddAddEntityMismatch {
        entity_id: EntityId,
        ours: Box<EntitySnapshot>,
        theirs: Box<EntitySnapshot>,
    },
    /// One side modified an entity while the other deleted it.
    ModifyDeleteEntity {
        entity_id: EntityId,
        modified_by: Side,
        removed_by: Side,
    },
    /// Both sides renamed the same entity differently.
    NameConflict {
        entity_id: EntityId,
        base: String,
        ours: String,
        theirs: String,
    },
    /// Both sides reparented the same entity differently.
    ParentConflict {
        entity_id: EntityId,
        base: Option<EntityId>,
        ours: Option<EntityId>,
        theirs: Option<EntityId>,
    },
    /// Combined parent changes introduce a cycle in the scene hierarchy.
    HierarchyCycle { entity_ids: Vec<EntityId> },
    /// Both sides added the same component with different payloads.
    ComponentAddAddMismatch {
        entity_id: EntityId,
        component: ComponentKey,
        ours: Value,
        theirs: Value,
    },
    /// One side modified a component while the other removed it.
    ComponentModifyDelete {
        entity_id: EntityId,
        component: ComponentKey,
        modified_by: Side,
        removed_by: Side,
    },
    /// Both sides made incompatible edits to the same component field path.
    ComponentFieldConflict {
        entity_id: EntityId,
        component: ComponentKey,
        path: String,
        base: Option<Value>,
        ours: Option<Value>,
        theirs: Option<Value>,
    },
    /// Merged entity references a parent that was deleted by the other side.
    DanglingParent {
        entity_id: EntityId,
        parent_id: EntityId,
    },
}

/// Output of a 3-way scene merge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeResult {
    pub merged: SceneSnapshot,
    pub conflicts: Vec<MergeConflict>,
}

impl MergeResult {
    /// Returns `true` if no conflicts were detected.
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }

    /// Returns the merged snapshot if conflict-free, or the list of conflicts otherwise.
    pub fn into_clean(self) -> Result<SceneSnapshot, Vec<MergeConflict>> {
        if self.conflicts.is_empty() {
            Ok(self.merged)
        } else {
            Err(self.conflicts)
        }
    }
}

/// Performs a 3-way structural merge of `ours` and `theirs` against their common ancestor `base`.
///
/// Disjoint edits and identical concurrent edits merge cleanly. Conflicting edits are always
/// recorded in [`MergeResult::conflicts`] and resolved in [`MergeResult::merged`] according to
/// `strategy`.
pub fn merge_three_way(
    base: &SceneSnapshot,
    ours: &SceneSnapshot,
    theirs: &SceneSnapshot,
    strategy: ConflictStrategy,
) -> MergeResult {
    let mut all_ids = BTreeSet::new();
    all_ids.extend(base.entities.keys().copied());
    all_ids.extend(ours.entities.keys().copied());
    all_ids.extend(theirs.entities.keys().copied());

    let mut merged = SceneSnapshot::new();
    let mut conflicts = Vec::new();

    for id in all_ids {
        match (
            base.entities.get(&id),
            ours.entities.get(&id),
            theirs.entities.get(&id),
        ) {
            (None, Some(o), None) => {
                merged.insert_entity(o.clone());
            }
            (None, None, Some(t)) => {
                merged.insert_entity(t.clone());
            }
            (None, Some(o), Some(t)) => {
                if o == t {
                    merged.insert_entity(o.clone());
                } else {
                    conflicts.push(MergeConflict::new(ConflictKind::AddAddEntityMismatch {
                        entity_id: id,
                        ours: Box::new(o.clone()),
                        theirs: Box::new(t.clone()),
                    }));
                    match strategy {
                        ConflictStrategy::PreferTheirs => {
                            merged.insert_entity(t.clone());
                        }
                        ConflictStrategy::PreferOurs | ConflictStrategy::ReportConflicts => {
                            if strategy == ConflictStrategy::PreferOurs {
                                merged.insert_entity(o.clone());
                            }
                        }
                    }
                }
            }
            (Some(_), None, None) => {
                // Deleted on both sides; convergent.
            }
            (Some(b), Some(o), None) => {
                if o != b {
                    conflicts.push(MergeConflict::new(ConflictKind::ModifyDeleteEntity {
                        entity_id: id,
                        modified_by: Side::Ours,
                        removed_by: Side::Theirs,
                    }));
                    match strategy {
                        ConflictStrategy::PreferOurs => {
                            merged.insert_entity(o.clone());
                        }
                        ConflictStrategy::PreferTheirs => {}
                        ConflictStrategy::ReportConflicts => {
                            merged.insert_entity(b.clone());
                        }
                    }
                }
            }
            (Some(b), None, Some(t)) => {
                if t != b {
                    conflicts.push(MergeConflict::new(ConflictKind::ModifyDeleteEntity {
                        entity_id: id,
                        modified_by: Side::Theirs,
                        removed_by: Side::Ours,
                    }));
                    match strategy {
                        ConflictStrategy::PreferTheirs => {
                            merged.insert_entity(t.clone());
                        }
                        ConflictStrategy::PreferOurs => {}
                        ConflictStrategy::ReportConflicts => {
                            merged.insert_entity(b.clone());
                        }
                    }
                }
            }
            (Some(b), Some(o), Some(t)) => {
                let ent = merge_entity(b, o, t, strategy, &mut conflicts);
                merged.insert_entity(ent);
            }
            (None, None, None) => unreachable!(),
        }
    }

    // Check for dangling parent references caused by concurrent delete + reparent.
    let mut dangling = Vec::new();
    for (&id, ent) in &merged.entities {
        if let Some(parent_id) = ent.parent
            && !merged.entities.contains_key(&parent_id)
        {
            dangling.push((id, parent_id));
        }
    }
    for (id, parent_id) in dangling {
        conflicts.push(MergeConflict::new(ConflictKind::DanglingParent {
            entity_id: id,
            parent_id,
        }));
        let fallback_parent = base
            .entities
            .get(&id)
            .and_then(|b| b.parent)
            .filter(|p| merged.entities.contains_key(p));
        if let Some(ent) = merged.entities.get_mut(&id) {
            ent.parent = fallback_parent;
        }
    }

    // Check for cycles created by concurrent reparenting (e.g., A->B and B->A).
    if let Some(cycle) = find_hierarchy_cycle(&merged) {
        conflicts.push(MergeConflict::new(ConflictKind::HierarchyCycle {
            entity_ids: cycle.clone(),
        }));
        for id in cycle {
            if let Some(ent) = merged.entities.get_mut(&id) {
                ent.parent = match strategy {
                    ConflictStrategy::PreferOurs => ours.entities.get(&id).and_then(|e| e.parent),
                    ConflictStrategy::PreferTheirs => {
                        theirs.entities.get(&id).and_then(|e| e.parent)
                    }
                    ConflictStrategy::ReportConflicts => {
                        base.entities.get(&id).and_then(|e| e.parent)
                    }
                };
            }
        }
    }

    MergeResult { merged, conflicts }
}

fn merge_entity(
    base: &EntitySnapshot,
    ours: &EntitySnapshot,
    theirs: &EntitySnapshot,
    strategy: ConflictStrategy,
    conflicts: &mut Vec<MergeConflict>,
) -> EntitySnapshot {
    let name = if ours.name == theirs.name || theirs.name == base.name {
        ours.name.clone()
    } else if ours.name == base.name {
        theirs.name.clone()
    } else {
        conflicts.push(MergeConflict::new(ConflictKind::NameConflict {
            entity_id: base.id,
            base: base.name.clone(),
            ours: ours.name.clone(),
            theirs: theirs.name.clone(),
        }));
        pick_by_strategy(strategy, &base.name, &ours.name, &theirs.name).clone()
    };

    let parent = if ours.parent == theirs.parent || theirs.parent == base.parent {
        ours.parent
    } else if ours.parent == base.parent {
        theirs.parent
    } else {
        conflicts.push(MergeConflict::new(ConflictKind::ParentConflict {
            entity_id: base.id,
            base: base.parent,
            ours: ours.parent,
            theirs: theirs.parent,
        }));
        *pick_by_strategy(strategy, &base.parent, &ours.parent, &theirs.parent)
    };

    let mut comp_keys = BTreeSet::new();
    comp_keys.extend(base.components.keys().cloned());
    comp_keys.extend(ours.components.keys().cloned());
    comp_keys.extend(theirs.components.keys().cloned());

    let mut components = BTreeMap::new();
    for key in comp_keys {
        match (
            base.components.get(&key),
            ours.components.get(&key),
            theirs.components.get(&key),
        ) {
            (None, Some(o), None) => {
                components.insert(key, o.clone());
            }
            (None, None, Some(t)) => {
                components.insert(key, t.clone());
            }
            (None, Some(o), Some(t)) => {
                if o == t {
                    components.insert(key, o.clone());
                } else {
                    conflicts.push(MergeConflict::new(ConflictKind::ComponentAddAddMismatch {
                        entity_id: base.id,
                        component: key.clone(),
                        ours: o.clone(),
                        theirs: t.clone(),
                    }));
                    match strategy {
                        ConflictStrategy::PreferOurs => {
                            components.insert(key, o.clone());
                        }
                        ConflictStrategy::PreferTheirs => {
                            components.insert(key, t.clone());
                        }
                        ConflictStrategy::ReportConflicts => {}
                    }
                }
            }
            (Some(_), None, None) => {}
            (Some(b), Some(o), None) => {
                if o != b {
                    conflicts.push(MergeConflict::new(ConflictKind::ComponentModifyDelete {
                        entity_id: base.id,
                        component: key.clone(),
                        modified_by: Side::Ours,
                        removed_by: Side::Theirs,
                    }));
                    match strategy {
                        ConflictStrategy::PreferOurs => {
                            components.insert(key, o.clone());
                        }
                        ConflictStrategy::PreferTheirs => {}
                        ConflictStrategy::ReportConflicts => {
                            components.insert(key, b.clone());
                        }
                    }
                }
            }
            (Some(b), None, Some(t)) => {
                if t != b {
                    conflicts.push(MergeConflict::new(ConflictKind::ComponentModifyDelete {
                        entity_id: base.id,
                        component: key.clone(),
                        modified_by: Side::Theirs,
                        removed_by: Side::Ours,
                    }));
                    match strategy {
                        ConflictStrategy::PreferTheirs => {
                            components.insert(key, t.clone());
                        }
                        ConflictStrategy::PreferOurs => {}
                        ConflictStrategy::ReportConflicts => {
                            components.insert(key, b.clone());
                        }
                    }
                }
            }
            (Some(b), Some(o), Some(t)) => {
                if let Some(merged_val) = merge_json(
                    base.id,
                    &key,
                    "",
                    Some(b),
                    Some(o),
                    Some(t),
                    strategy,
                    conflicts,
                ) {
                    components.insert(key, merged_val);
                }
            }
            (None, None, None) => unreachable!(),
        }
    }

    EntitySnapshot {
        id: base.id,
        name,
        parent,
        components,
    }
}

#[allow(clippy::too_many_arguments)]
fn merge_json(
    entity_id: EntityId,
    component: &str,
    path: &str,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    strategy: ConflictStrategy,
    conflicts: &mut Vec<MergeConflict>,
) -> Option<Value> {
    if ours == theirs {
        return ours.cloned();
    }
    if theirs == base {
        return ours.cloned();
    }
    if ours == base {
        return theirs.cloned();
    }

    // Both sides changed relative to base and disagree; recurse if all three are objects.
    if let (Some(Value::Object(b_map)), Some(Value::Object(o_map)), Some(Value::Object(t_map))) =
        (base, ours, theirs)
    {
        let mut keys = BTreeSet::new();
        keys.extend(b_map.keys().cloned());
        keys.extend(o_map.keys().cloned());
        keys.extend(t_map.keys().cloned());

        let mut merged_map = Map::new();
        for k in keys {
            let sub_path = join_path(path, &k);
            if let Some(v) = merge_json(
                entity_id,
                component,
                &sub_path,
                b_map.get(&k),
                o_map.get(&k),
                t_map.get(&k),
                strategy,
                conflicts,
            ) {
                merged_map.insert(k, v);
            }
        }
        return Some(Value::Object(merged_map));
    }

    conflicts.push(MergeConflict::new(ConflictKind::ComponentFieldConflict {
        entity_id,
        component: component.to_string(),
        path: path.to_string(),
        base: base.cloned(),
        ours: ours.cloned(),
        theirs: theirs.cloned(),
    }));

    match strategy {
        ConflictStrategy::ReportConflicts => base.cloned(),
        ConflictStrategy::PreferOurs => ours.cloned(),
        ConflictStrategy::PreferTheirs => theirs.cloned(),
    }
}

fn pick_by_strategy<'a, T>(
    strategy: ConflictStrategy,
    base: &'a T,
    ours: &'a T,
    theirs: &'a T,
) -> &'a T {
    match strategy {
        ConflictStrategy::ReportConflicts => base,
        ConflictStrategy::PreferOurs => ours,
        ConflictStrategy::PreferTheirs => theirs,
    }
}

fn find_hierarchy_cycle(scene: &SceneSnapshot) -> Option<Vec<EntityId>> {
    for &start in scene.entities.keys() {
        let mut visited = BTreeMap::<EntityId, usize>::new();
        let mut stack = Vec::new();
        let mut current = Some(start);
        while let Some(id) = current {
            if let Some(&idx) = visited.get(&id) {
                return Some(stack[idx..].to_vec());
            }
            visited.insert(id, stack.len());
            stack.push(id);
            current = scene.entities.get(&id).and_then(|e| e.parent);
        }
    }
    None
}

fn join_path(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    }
}

fn format_component_path(component: &str, field_path: &str) -> String {
    if field_path.is_empty() {
        component.to_string()
    } else {
        format!("{component}.{field_path}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_scene() -> SceneSnapshot {
        let mut scene = SceneSnapshot::new();
        scene.insert_entity(
            EntitySnapshot::new(1, "Root")
                .with_component(
                    "Transform",
                    json!({ "pos": { "x": 0.0, "y": 0.0, "z": 0.0 }, "scale": 1.0 }),
                )
                .with_component("Tag", json!({ "label": "world" })),
        );
        scene.insert_entity(
            EntitySnapshot::new(2, "Camera")
                .with_parent(Some(1))
                .with_component("Camera", json!({ "fov": 60.0, "near": 0.1 })),
        );
        scene
    }

    #[test]
    fn empty_diff_is_noop() {
        let base = sample_scene();
        let diff = SceneDiff::diff(&base, &base);
        assert!(diff.is_empty());
        assert_eq!(diff.stats(), DiffStats::default());
        assert_eq!(diff.apply(&base).unwrap(), base);
    }

    #[test]
    fn diff_apply_and_invert_round_trip() {
        let base = sample_scene();
        let mut target = base.clone();

        // Rename and edit nested component field on entity 1.
        let root = target.get_entity_mut(1).unwrap();
        root.name = "WorldRoot".to_string();
        root.components.insert(
            "Transform".to_string(),
            json!({ "pos": { "x": 4.0, "y": 0.0, "z": -2.0 }, "scale": 1.0 }),
        );
        root.components.remove("Tag");

        // Add component to entity 2.
        target
            .get_entity_mut(2)
            .unwrap()
            .components
            .insert("AudioListener".to_string(), json!({ "volume": 0.8 }));

        // Add new entity 3 under root.
        target.insert_entity(
            EntitySnapshot::new(3, "Sun")
                .with_parent(Some(1))
                .with_component("Light", json!({ "intensity": 2.5 })),
        );

        let diff = SceneDiff::diff(&base, &target);
        let stats = diff.stats();
        assert_eq!(stats.entities_added, 1);
        assert_eq!(stats.entities_removed, 0);
        assert_eq!(stats.entities_modified, 2);
        assert_eq!(stats.components_added, 1);
        assert_eq!(stats.components_removed, 1);
        assert_eq!(stats.components_modified, 1);
        assert_eq!(diff.changed_entity_ids(), BTreeSet::from([1, 2, 3]));

        let applied = diff.apply(&base).unwrap();
        assert_eq!(applied, target);

        let reverted = diff.invert().apply(&applied).unwrap();
        assert_eq!(reverted, base);
    }

    #[test]
    fn strict_apply_rejects_precondition_mismatch_and_cycles() {
        let base = sample_scene();
        let mut target = base.clone();
        target.get_entity_mut(2).unwrap().name = "MainCam".to_string();
        let diff = SceneDiff::diff(&base, &target);

        let mut diverged = base.clone();
        diverged.get_entity_mut(2).unwrap().name = "OtherCam".to_string();
        assert!(matches!(
            diff.apply(&diverged),
            Err(PatchError::PreconditionMismatch { entity_id: 2, .. })
        ));

        let mut cyclic = base.clone();
        cyclic.get_entity_mut(1).unwrap().parent = Some(2);
        let cyclic_diff = SceneDiff::diff(&base, &cyclic);
        assert!(matches!(
            cyclic_diff.apply(&base),
            Err(PatchError::CycleDetected { .. })
        ));
    }

    #[test]
    fn strict_apply_rejects_missing_parent_and_duplicate_entity() {
        let base = sample_scene();
        let mut target = base.clone();
        target.insert_entity(EntitySnapshot::new(9, "Orphan").with_parent(Some(999)));
        let diff = SceneDiff::diff(&base, &target);
        assert!(matches!(
            diff.apply(&base),
            Err(PatchError::ParentNotFound {
                entity_id: 9,
                parent_id: 999
            })
        ));

        let mut add_diff = SceneDiff::default();
        add_diff
            .added_entities
            .insert(1, EntitySnapshot::new(1, "Dup"));
        assert!(matches!(
            add_diff.apply(&base),
            Err(PatchError::EntityAlreadyExists { entity_id: 1 })
        ));
    }

    #[test]
    fn serde_round_trip_for_diff_and_snapshot() {
        let base = sample_scene();
        let mut target = base.clone();
        target.remove_entity(2);
        let diff = SceneDiff::diff(&base, &target);

        let json = serde_json::to_string(&diff).unwrap();
        let decoded: SceneDiff = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, diff);
        assert_eq!(decoded.apply(&base).unwrap(), target);
    }

    #[test]
    fn three_way_merge_disjoint_and_nested_fields_are_clean() {
        let base = sample_scene();

        let mut ours = base.clone();
        ours.get_entity_mut(1).unwrap().name = "RootRenamed".to_string();
        ours.get_entity_mut(1).unwrap().components.insert(
            "Transform".to_string(),
            json!({ "pos": { "x": 10.0, "y": 0.0, "z": 0.0 }, "scale": 1.0 }),
        );
        ours.insert_entity(EntitySnapshot::new(3, "OursEntity"));

        let mut theirs = base.clone();
        theirs.get_entity_mut(1).unwrap().components.insert(
            "Transform".to_string(),
            json!({ "pos": { "x": 0.0, "y": 5.0, "z": 0.0 }, "scale": 2.0 }),
        );
        theirs
            .get_entity_mut(2)
            .unwrap()
            .components
            .insert("Camera".to_string(), json!({ "fov": 75.0, "near": 0.1 }));
        theirs.insert_entity(EntitySnapshot::new(4, "TheirsEntity"));

        let result = merge_three_way(&base, &ours, &theirs, ConflictStrategy::ReportConflicts);
        let merged = result.into_clean().expect("expected clean merge");

        assert_eq!(merged.get_entity(1).unwrap().name, "RootRenamed");
        assert_eq!(
            merged.get_entity(1).unwrap().components["Transform"],
            json!({ "pos": { "x": 10.0, "y": 5.0, "z": 0.0 }, "scale": 2.0 })
        );
        assert_eq!(
            merged.get_entity(2).unwrap().components["Camera"],
            json!({ "fov": 75.0, "near": 0.1 })
        );
        assert!(merged.get_entity(3).is_some());
        assert!(merged.get_entity(4).is_some());
    }

    #[test]
    fn three_way_merge_convergent_edits_do_not_conflict() {
        let base = sample_scene();
        let mut ours = base.clone();
        let mut theirs = base.clone();

        ours.get_entity_mut(2).unwrap().name = "HeroCam".to_string();
        theirs.get_entity_mut(2).unwrap().name = "HeroCam".to_string();

        ours.insert_entity(EntitySnapshot::new(10, "Shared"));
        theirs.insert_entity(EntitySnapshot::new(10, "Shared"));

        let result = merge_three_way(&base, &ours, &theirs, ConflictStrategy::ReportConflicts);
        assert!(result.is_clean());
        assert_eq!(result.merged.get_entity(2).unwrap().name, "HeroCam");
        assert_eq!(result.merged.get_entity(10).unwrap().name, "Shared");
    }

    #[test]
    fn three_way_merge_detects_field_and_name_conflicts_with_strategies() {
        let base = sample_scene();

        let mut ours = base.clone();
        ours.get_entity_mut(1).unwrap().name = "OursRoot".to_string();
        ours.get_entity_mut(1).unwrap().components.insert(
            "Transform".to_string(),
            json!({ "pos": { "x": 1.0, "y": 0.0, "z": 0.0 }, "scale": 1.0 }),
        );

        let mut theirs = base.clone();
        theirs.get_entity_mut(1).unwrap().name = "TheirsRoot".to_string();
        theirs.get_entity_mut(1).unwrap().components.insert(
            "Transform".to_string(),
            json!({ "pos": { "x": 2.0, "y": 0.0, "z": 0.0 }, "scale": 1.0 }),
        );

        let report = merge_three_way(&base, &ours, &theirs, ConflictStrategy::ReportConflicts);
        assert_eq!(report.conflicts.len(), 2);
        assert!(
            report
                .conflicts
                .iter()
                .any(|c| matches!(&c.kind, ConflictKind::NameConflict { entity_id: 1, .. }))
        );
        assert!(report.conflicts.iter().any(|c| matches!(
            &c.kind,
            ConflictKind::ComponentFieldConflict { entity_id: 1, component, path, .. }
            if component == "Transform" && path == "pos.x"
        )));
        assert_eq!(report.merged.get_entity(1).unwrap().name, "Root");

        let prefer_ours = merge_three_way(&base, &ours, &theirs, ConflictStrategy::PreferOurs);
        assert_eq!(prefer_ours.conflicts.len(), 2);
        assert_eq!(prefer_ours.merged.get_entity(1).unwrap().name, "OursRoot");
        assert_eq!(
            prefer_ours.merged.get_entity(1).unwrap().components["Transform"]["pos"]["x"],
            json!(1.0)
        );

        let prefer_theirs = merge_three_way(&base, &ours, &theirs, ConflictStrategy::PreferTheirs);
        assert_eq!(prefer_theirs.conflicts.len(), 2);
        assert_eq!(
            prefer_theirs.merged.get_entity(1).unwrap().name,
            "TheirsRoot"
        );
        assert_eq!(
            prefer_theirs.merged.get_entity(1).unwrap().components["Transform"]["pos"]["x"],
            json!(2.0)
        );
    }

    #[test]
    fn three_way_merge_detects_modify_delete_and_add_add_conflicts() {
        let base = sample_scene();

        let mut ours = base.clone();
        ours.get_entity_mut(2).unwrap().name = "UpdatedCam".to_string();
        ours.insert_entity(EntitySnapshot::new(7, "OursBox"));

        let mut theirs = base.clone();
        theirs.remove_entity(2);
        theirs.insert_entity(EntitySnapshot::new(7, "TheirsBox"));

        let result = merge_three_way(&base, &ours, &theirs, ConflictStrategy::ReportConflicts);
        assert!(result.conflicts.iter().any(|c| matches!(
            c.kind,
            ConflictKind::ModifyDeleteEntity {
                entity_id: 2,
                modified_by: Side::Ours,
                removed_by: Side::Theirs
            }
        )));
        assert!(result.conflicts.iter().any(|c| matches!(
            c.kind,
            ConflictKind::AddAddEntityMismatch { entity_id: 7, .. }
        )));
    }

    #[test]
    fn three_way_merge_detects_hierarchy_cycle_and_dangling_parent() {
        let mut base = SceneSnapshot::new();
        base.insert_entity(EntitySnapshot::new(1, "A"));
        base.insert_entity(EntitySnapshot::new(2, "B"));

        let mut ours = base.clone();
        ours.get_entity_mut(1).unwrap().parent = Some(2);

        let mut theirs = base.clone();
        theirs.get_entity_mut(2).unwrap().parent = Some(1);

        let result = merge_three_way(&base, &ours, &theirs, ConflictStrategy::ReportConflicts);
        assert!(
            result
                .conflicts
                .iter()
                .any(|c| matches!(&c.kind, ConflictKind::HierarchyCycle { .. }))
        );
        assert!(result.merged.validate_hierarchy().is_ok());

        let mut ours_dangling = base.clone();
        ours_dangling.get_entity_mut(2).unwrap().parent = Some(1);
        let mut theirs_dangling = base.clone();
        theirs_dangling.remove_entity(1);

        let dangling = merge_three_way(
            &base,
            &ours_dangling,
            &theirs_dangling,
            ConflictStrategy::ReportConflicts,
        );
        assert!(dangling.conflicts.iter().any(|c| matches!(
            c.kind,
            ConflictKind::DanglingParent {
                entity_id: 2,
                parent_id: 1
            }
        )));
        assert!(dangling.merged.validate_hierarchy().is_ok());
    }
}
