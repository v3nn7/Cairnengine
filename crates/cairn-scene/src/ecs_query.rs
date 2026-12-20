//! Typed component bitset query builder, entity mask matching, and per-tick change detection.
//!
//! This module provides a standalone, dependency-light query layer that can sit alongside
//! an archetype or sparse-set ECS:
//! - [`ComponentRegistry`] assigns compact [`ComponentId`] handles to Rust types (`TypeId`).
//! - [`ComponentMask`] is a canonical, growable bitset supporting arbitrary component counts.
//! - [`ChangeTracker`] records per-entity, per-component `added` and `changed` [`Tick`] stamps.
//! - [`EntityMaskIndex`] maintains entity component masks in deterministic order.
//! - [`QueryBuilder`] constructs typed [`ComponentQuery`] filters including `with`, `without`,
//!   `with_any`, `changed`, and `added` predicates.

use serde::{Deserialize, Serialize};
use std::any::{TypeId, type_name};
use std::collections::{BTreeMap, HashMap};

/// Compact identifier assigned to a registered component type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ComponentId(pub u32);

impl ComponentId {
    /// Returns the zero-based bit index for this component.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Monotonic simulation/frame tick used for component change detection.
///
/// Tick `0` is reserved as the "never run" sentinel; [`ChangeTracker`] starts at tick `1`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Tick(pub u64);

impl Tick {
    /// Sentinel tick representing a system that has not run yet.
    pub const ZERO: Self = Self(0);

    /// Returns the next tick using wrapping arithmetic.
    #[inline]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }

    /// Returns `true` if `self` is strictly newer than `since` in modular tick space.
    ///
    /// This uses half-range signed distance so comparisons remain well-defined if the tick
    /// counter ever wraps around `u64::MAX`.
    #[inline]
    pub const fn is_newer_than(self, since: Self) -> bool {
        let diff = self.0.wrapping_sub(since.0);
        diff > 0 && diff <= (u64::MAX / 2)
    }

    /// Returns `true` if `self` falls strictly after `last_run` and at or before `this_run`.
    #[inline]
    pub const fn is_in_window(self, last_run: Self, this_run: Self) -> bool {
        let elapsed = this_run.0.wrapping_sub(last_run.0);
        if elapsed == 0 {
            return false;
        }
        let age = this_run.0.wrapping_sub(self.0);
        age < elapsed
    }
}

/// Recorded lifecycle ticks for a single `(entity, component)` pair.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChangeStamp {
    /// Tick when the component was added to the entity.
    pub added: Tick,
    /// Tick when the component was most recently added or mutated.
    pub changed: Tick,
}

impl ChangeStamp {
    /// Creates a new stamp with both `added` and `changed` initialized to `tick`.
    #[inline]
    pub const fn new(tick: Tick) -> Self {
        Self {
            added: tick,
            changed: tick,
        }
    }

    /// Marks the component as mutated at `tick`.
    #[inline]
    pub fn mark_changed(&mut self, tick: Tick) {
        self.changed = tick;
    }

    /// Returns `true` if the component was added strictly after `since`.
    #[inline]
    pub const fn was_added_since(self, since: Tick) -> bool {
        self.added.is_newer_than(since)
    }

    /// Returns `true` if the component was changed strictly after `since`.
    #[inline]
    pub const fn was_changed_since(self, since: Tick) -> bool {
        self.changed.is_newer_than(since)
    }

    /// Returns `true` if the component was added in the half-open window `(last_run, this_run]`.
    #[inline]
    pub const fn was_added_in_window(self, last_run: Tick, this_run: Tick) -> bool {
        self.added.is_in_window(last_run, this_run)
    }

    /// Returns `true` if the component was changed in the half-open window `(last_run, this_run]`.
    #[inline]
    pub const fn was_changed_in_window(self, last_run: Tick, this_run: Tick) -> bool {
        self.changed.is_in_window(last_run, this_run)
    }
}

/// Canonical growable bitset representing a set of [`ComponentId`] values.
///
/// Trailing zero words are always trimmed so `PartialEq`, `Eq`, and `Hash` depend only on
/// the logical set of enabled bits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ComponentMask {
    words: Vec<u64>,
}

impl ComponentMask {
    /// Creates an empty component mask.
    #[inline]
    pub const fn new() -> Self {
        Self { words: Vec::new() }
    }

    /// Creates a mask with a single component bit enabled.
    pub fn single(id: ComponentId) -> Self {
        let mut mask = Self::new();
        mask.set(id);
        mask
    }

    /// Creates a mask from an iterator of component IDs.
    pub fn from_ids(ids: impl IntoIterator<Item = ComponentId>) -> Self {
        let mut mask = Self::new();
        for id in ids {
            mask.set(id);
        }
        mask
    }

    /// Removes trailing zero words to keep the internal representation canonical.
    fn trim(&mut self) {
        while matches!(self.words.last(), Some(0)) {
            self.words.pop();
        }
    }

    /// Returns `true` if no component bits are set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Returns the number of enabled component bits.
    pub fn len(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// Enables the bit for `id`.
    pub fn set(&mut self, id: ComponentId) {
        let word_idx = id.index() / 64;
        let bit_idx = id.index() % 64;
        if word_idx >= self.words.len() {
            self.words.resize(word_idx + 1, 0);
        }
        self.words[word_idx] |= 1u64 << bit_idx;
    }

    /// Disables the bit for `id`, returning `true` if the bit was previously set.
    pub fn clear(&mut self, id: ComponentId) -> bool {
        let word_idx = id.index() / 64;
        let bit_idx = id.index() % 64;
        if word_idx >= self.words.len() {
            return false;
        }
        let bit = 1u64 << bit_idx;
        let was_set = (self.words[word_idx] & bit) != 0;
        if was_set {
            self.words[word_idx] &= !bit;
            self.trim();
        }
        was_set
    }

    /// Clears all bits from the mask.
    pub fn clear_all(&mut self) {
        self.words.clear();
    }

    /// Returns `true` if the bit for `id` is set.
    #[inline]
    pub fn contains(&self, id: ComponentId) -> bool {
        let word_idx = id.index() / 64;
        let bit_idx = id.index() % 64;
        self.words
            .get(word_idx)
            .is_some_and(|w| (w & (1u64 << bit_idx)) != 0)
    }

    /// Returns `true` if every bit set in `required` is also set in `self`.
    pub fn contains_all(&self, required: &Self) -> bool {
        for (idx, &req_word) in required.words.iter().enumerate() {
            if req_word == 0 {
                continue;
            }
            let own_word = self.words.get(idx).copied().unwrap_or(0);
            if (own_word & req_word) != req_word {
                return false;
            }
        }
        true
    }

    /// Returns `true` if `self` and `other` share at least one enabled bit.
    pub fn intersects(&self, other: &Self) -> bool {
        self.words
            .iter()
            .zip(other.words.iter())
            .any(|(&a, &b)| (a & b) != 0)
    }

    /// Returns `true` if `self` and `other` share no enabled bits.
    #[inline]
    pub fn is_disjoint(&self, other: &Self) -> bool {
        !self.intersects(other)
    }

    /// Returns the union (`self | other`) of two masks.
    pub fn union(&self, other: &Self) -> Self {
        let max_len = self.words.len().max(other.words.len());
        let mut words = Vec::with_capacity(max_len);
        for idx in 0..max_len {
            let a = self.words.get(idx).copied().unwrap_or(0);
            let b = other.words.get(idx).copied().unwrap_or(0);
            words.push(a | b);
        }
        let mut out = Self { words };
        out.trim();
        out
    }

    /// Returns the intersection (`self & other`) of two masks.
    pub fn intersection(&self, other: &Self) -> Self {
        let min_len = self.words.len().min(other.words.len());
        let mut words = Vec::with_capacity(min_len);
        for idx in 0..min_len {
            words.push(self.words[idx] & other.words[idx]);
        }
        let mut out = Self { words };
        out.trim();
        out
    }

    /// Returns the set difference (`self & !other`) of two masks.
    pub fn difference(&self, other: &Self) -> Self {
        let mut words = Vec::with_capacity(self.words.len());
        for (idx, &a) in self.words.iter().enumerate() {
            let b = other.words.get(idx).copied().unwrap_or(0);
            words.push(a & !b);
        }
        let mut out = Self { words };
        out.trim();
        out
    }

    /// Iterates over all enabled [`ComponentId`] values in ascending order.
    pub fn iter_ids(&self) -> impl Iterator<Item = ComponentId> + '_ {
        self.words.iter().enumerate().flat_map(|(word_idx, &word)| {
            let mut remaining = word;
            std::iter::from_fn(move || {
                if remaining == 0 {
                    return None;
                }
                let tz = remaining.trailing_zeros();
                remaining &= remaining - 1;
                Some(ComponentId((word_idx as u32) * 64 + tz))
            })
        })
    }
}

/// Registry mapping Rust component `TypeId` values to compact [`ComponentId`] handles.
#[derive(Debug, Default)]
pub struct ComponentRegistry {
    type_to_id: HashMap<TypeId, ComponentId>,
    id_to_name: Vec<&'static str>,
}

impl ComponentRegistry {
    /// Creates an empty component registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers component type `T` if absent and returns its [`ComponentId`].
    pub fn register<T: 'static>(&mut self) -> ComponentId {
        let type_id = TypeId::of::<T>();
        if let Some(&id) = self.type_to_id.get(&type_id) {
            return id;
        }
        let raw_id = u32::try_from(self.id_to_name.len())
            .expect("component registry exceeded u32::MAX component types");
        let id = ComponentId(raw_id);
        self.type_to_id.insert(type_id, id);
        self.id_to_name.push(type_name::<T>());
        id
    }

    /// Looks up the [`ComponentId`] for a previously registered type `T`.
    #[inline]
    pub fn id<T: 'static>(&self) -> Option<ComponentId> {
        self.type_to_id.get(&TypeId::of::<T>()).copied()
    }

    /// Returns the `std::any::type_name` associated with `id`, if registered.
    #[inline]
    pub fn name(&self, id: ComponentId) -> Option<&'static str> {
        self.id_to_name.get(id.index()).copied()
    }

    /// Registers `T` if needed and returns a [`ComponentMask`] with only its bit set.
    pub fn register_mask<T: 'static>(&mut self) -> ComponentMask {
        ComponentMask::single(self.register::<T>())
    }

    /// Returns a single-bit [`ComponentMask`] for `T` if it is already registered.
    pub fn mask_of<T: 'static>(&self) -> Option<ComponentMask> {
        self.id::<T>().map(ComponentMask::single)
    }

    /// Returns the number of registered component types.
    #[inline]
    pub fn len(&self) -> usize {
        self.id_to_name.len()
    }

    /// Returns `true` if no component types have been registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.id_to_name.is_empty()
    }
}

/// Per-entity, per-component tick tracker supporting added/changed queries.
#[derive(Debug, Clone)]
pub struct ChangeTracker {
    current_tick: Tick,
    stamps: BTreeMap<u64, BTreeMap<ComponentId, ChangeStamp>>,
}

impl Default for ChangeTracker {
    fn default() -> Self {
        Self {
            current_tick: Tick(1),
            stamps: BTreeMap::new(),
        }
    }
}

impl ChangeTracker {
    /// Creates a new tracker initialized at [`Tick(1)`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the current tick.
    #[inline]
    pub const fn current_tick(&self) -> Tick {
        self.current_tick
    }

    /// Advances the tracker to the next tick and returns the new tick.
    #[inline]
    pub fn advance_tick(&mut self) -> Tick {
        self.current_tick = self.current_tick.next();
        self.current_tick
    }

    /// Records that `component` was added to `entity` at the current tick.
    ///
    /// Both `added` and `changed` are set to [`Self::current_tick`].
    pub fn record_added(&mut self, entity: u64, component: ComponentId) {
        let tick = self.current_tick;
        self.stamps
            .entry(entity)
            .or_default()
            .insert(component, ChangeStamp::new(tick));
    }

    /// Records that `component` was mutated on `entity` at the current tick.
    ///
    /// If no prior stamp exists for `(entity, component)`, a new stamp is created with
    /// `added` initialized to the current tick as well.
    pub fn record_changed(&mut self, entity: u64, component: ComponentId) {
        let tick = self.current_tick;
        self.stamps
            .entry(entity)
            .or_default()
            .entry(component)
            .and_modify(|stamp| stamp.mark_changed(tick))
            .or_insert_with(|| ChangeStamp::new(tick));
    }

    /// Returns the [`ChangeStamp`] for `(entity, component)`, if recorded.
    pub fn stamp(&self, entity: u64, component: ComponentId) -> Option<ChangeStamp> {
        self.stamps
            .get(&entity)
            .and_then(|components| components.get(&component).copied())
    }

    /// Returns `true` if `component` was added to `entity` strictly after `since`.
    pub fn was_added_since(&self, entity: u64, component: ComponentId, since: Tick) -> bool {
        self.stamp(entity, component)
            .is_some_and(|s| s.was_added_since(since))
    }

    /// Returns `true` if `component` was changed on `entity` strictly after `since`.
    pub fn was_changed_since(&self, entity: u64, component: ComponentId, since: Tick) -> bool {
        self.stamp(entity, component)
            .is_some_and(|s| s.was_changed_since(since))
    }

    /// Returns `true` if every component in `mask` was added to `entity` strictly after `since`.
    pub fn were_all_added_since(&self, entity: u64, mask: &ComponentMask, since: Tick) -> bool {
        let Some(components) = self.stamps.get(&entity) else {
            return mask.is_empty();
        };
        mask.iter_ids().all(|id| {
            components
                .get(&id)
                .is_some_and(|s| s.was_added_since(since))
        })
    }

    /// Returns `true` if at least one component in `mask` was added to `entity` strictly after `since`.
    pub fn was_any_added_since(&self, entity: u64, mask: &ComponentMask, since: Tick) -> bool {
        let Some(components) = self.stamps.get(&entity) else {
            return false;
        };
        mask.iter_ids().any(|id| {
            components
                .get(&id)
                .is_some_and(|s| s.was_added_since(since))
        })
    }

    /// Returns `true` if every component in `mask` was changed on `entity` strictly after `since`.
    pub fn were_all_changed_since(&self, entity: u64, mask: &ComponentMask, since: Tick) -> bool {
        let Some(components) = self.stamps.get(&entity) else {
            return mask.is_empty();
        };
        mask.iter_ids().all(|id| {
            components
                .get(&id)
                .is_some_and(|s| s.was_changed_since(since))
        })
    }

    /// Returns `true` if at least one component in `mask` was changed on `entity` strictly after `since`.
    pub fn was_any_changed_since(&self, entity: u64, mask: &ComponentMask, since: Tick) -> bool {
        let Some(components) = self.stamps.get(&entity) else {
            return false;
        };
        mask.iter_ids().any(|id| {
            components
                .get(&id)
                .is_some_and(|s| s.was_changed_since(since))
        })
    }

    /// Removes change tracking data for a single component on `entity`.
    pub fn remove_component(&mut self, entity: u64, component: ComponentId) -> Option<ChangeStamp> {
        let components = self.stamps.get_mut(&entity)?;
        let removed = components.remove(&component);
        if components.is_empty() {
            self.stamps.remove(&entity);
        }
        removed
    }

    /// Removes all change tracking data for `entity`.
    pub fn remove_entity(&mut self, entity: u64) {
        self.stamps.remove(&entity);
    }

    /// Clears all tracked stamps while preserving the current tick.
    pub fn clear(&mut self) {
        self.stamps.clear();
    }

    /// Returns the number of entities currently tracked.
    #[inline]
    pub fn entity_count(&self) -> usize {
        self.stamps.len()
    }
}

/// Deterministic index mapping entity IDs to their [`ComponentMask`].
#[derive(Debug, Clone, Default)]
pub struct EntityMaskIndex {
    entities: BTreeMap<u64, ComponentMask>,
}

impl EntityMaskIndex {
    /// Creates an empty entity mask index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `component` to `entity`'s mask, inserting the entity if absent.
    pub fn insert_component(&mut self, entity: u64, component: ComponentId) {
        self.entities.entry(entity).or_default().set(component);
    }

    /// Removes `component` from `entity`'s mask, returning `true` if it was present.
    pub fn remove_component(&mut self, entity: u64, component: ComponentId) -> bool {
        self.entities
            .get_mut(&entity)
            .is_some_and(|mask| mask.clear(component))
    }

    /// Replaces `entity`'s mask with `mask`.
    pub fn set_mask(&mut self, entity: u64, mask: ComponentMask) {
        self.entities.insert(entity, mask);
    }

    /// Removes `entity` and returns its previous mask if it existed.
    pub fn remove_entity(&mut self, entity: u64) -> Option<ComponentMask> {
        self.entities.remove(&entity)
    }

    /// Returns the mask for `entity`, if present.
    pub fn mask(&self, entity: u64) -> Option<&ComponentMask> {
        self.entities.get(&entity)
    }

    /// Returns `true` if `entity` is present in the index.
    pub fn contains_entity(&self, entity: u64) -> bool {
        self.entities.contains_key(&entity)
    }

    /// Returns the number of indexed entities.
    #[inline]
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// Returns `true` if no entities are indexed.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// Iterates over all `(entity_id, mask)` entries in ascending entity ID order.
    pub fn iter(&self) -> impl Iterator<Item = (u64, &ComponentMask)> {
        self.entities.iter().map(|(&id, mask)| (id, mask))
    }
}

/// Compiled component bitset query with optional per-tick change-detection predicates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentQuery {
    /// Entity must contain all bits in this mask.
    pub with_all: ComponentMask,
    /// Each mask is a disjunction group: entity must intersect every group.
    pub with_any: Vec<ComponentMask>,
    /// Entity must contain none of the bits in this mask.
    pub without: ComponentMask,
    /// Entity must have all of these components changed strictly after `since_tick`.
    pub changed_all: ComponentMask,
    /// If non-empty, entity must have at least one of these changed strictly after `since_tick`.
    pub changed_any: ComponentMask,
    /// Entity must have all of these components added strictly after `since_tick`.
    pub added_all: ComponentMask,
    /// If non-empty, entity must have at least one of these added strictly after `since_tick`.
    pub added_any: ComponentMask,
    /// Lower-bound tick (exclusive) for `changed_*` and `added_*` predicates.
    pub since_tick: Option<Tick>,
    /// Set when the query references an unregistered required component and can never match.
    pub unsatisfiable: bool,
}

impl ComponentQuery {
    /// Creates an unconstrained query that matches every entity.
    pub fn all() -> Self {
        Self::default()
    }

    /// Returns `true` if any `changed_*` or `added_*` filter is active.
    pub fn requires_change_tracking(&self) -> bool {
        !self.changed_all.is_empty()
            || !self.changed_any.is_empty()
            || !self.added_all.is_empty()
            || !self.added_any.is_empty()
    }

    /// Evaluates only the structural bitset predicates (`with_all`, `with_any`, `without`).
    pub fn matches_mask(&self, mask: &ComponentMask) -> bool {
        if self.unsatisfiable {
            return false;
        }
        if !mask.contains_all(&self.with_all) {
            return false;
        }
        if !mask.is_disjoint(&self.without) {
            return false;
        }
        self.with_any.iter().all(|group| mask.intersects(group))
    }

    /// Evaluates both structural predicates and change-detection predicates for `entity`.
    ///
    /// If the query requires change tracking and `tracker` is `None`, this returns `false`.
    /// If `since_tick` is unset, [`Tick::ZERO`] is used as the baseline so any recorded tick
    /// matches.
    pub fn matches(
        &self,
        entity: u64,
        mask: &ComponentMask,
        tracker: Option<&ChangeTracker>,
    ) -> bool {
        if !self.matches_mask(mask) {
            return false;
        }
        if !self.requires_change_tracking() {
            return true;
        }
        let Some(tracker) = tracker else {
            return false;
        };
        let since = self.since_tick.unwrap_or(Tick::ZERO);

        if !self.changed_all.is_empty()
            && !tracker.were_all_changed_since(entity, &self.changed_all, since)
        {
            return false;
        }
        if !self.changed_any.is_empty()
            && !tracker.was_any_changed_since(entity, &self.changed_any, since)
        {
            return false;
        }
        if !self.added_all.is_empty()
            && !tracker.were_all_added_since(entity, &self.added_all, since)
        {
            return false;
        }
        if !self.added_any.is_empty()
            && !tracker.was_any_added_since(entity, &self.added_any, since)
        {
            return false;
        }
        true
    }

    /// Returns all matching entity IDs in ascending order.
    pub fn execute(&self, index: &EntityMaskIndex, tracker: Option<&ChangeTracker>) -> Vec<u64> {
        self.execute_iter(index, tracker).collect()
    }

    /// Lazily iterates over all matching entity IDs in ascending order.
    pub fn execute_iter<'a>(
        &'a self,
        index: &'a EntityMaskIndex,
        tracker: Option<&'a ChangeTracker>,
    ) -> impl Iterator<Item = u64> + 'a {
        index
            .iter()
            .filter_map(move |(entity, mask)| self.matches(entity, mask, tracker).then_some(entity))
    }
}

/// Fluent, typed builder that compiles component predicates into a [`ComponentQuery`].
///
/// Querying for an unregistered required type (via `with`, `changed`, or `added`) marks the
/// resulting query as `unsatisfiable` so it cleanly matches zero entities instead of panicking.
/// Excluding an unregistered type via `without` is a harmless no-op.
pub struct QueryBuilder<'a> {
    registry: &'a ComponentRegistry,
    query: ComponentQuery,
    changed_any_miss: bool,
    added_any_miss: bool,
}

impl<'a> QueryBuilder<'a> {
    /// Starts a new query builder backed by `registry`.
    pub fn new(registry: &'a ComponentRegistry) -> Self {
        Self {
            registry,
            query: ComponentQuery::default(),
            changed_any_miss: false,
            added_any_miss: false,
        }
    }

    /// Requires component type `T` to be present on matched entities.
    pub fn with<T: 'static>(mut self) -> Self {
        if let Some(id) = self.registry.id::<T>() {
            self.query.with_all.set(id);
        } else {
            self.query.unsatisfiable = true;
        }
        self
    }

    /// Requires component ID `id` to be present on matched entities.
    pub fn with_id(mut self, id: ComponentId) -> Self {
        self.query.with_all.set(id);
        self
    }

    /// Requires at least one of component types `A` or `B` to be present.
    pub fn with_any_pair<A: 'static, B: 'static>(mut self) -> Self {
        let mut group = ComponentMask::new();
        if let Some(id) = self.registry.id::<A>() {
            group.set(id);
        }
        if let Some(id) = self.registry.id::<B>() {
            group.set(id);
        }
        if group.is_empty() {
            self.query.unsatisfiable = true;
        } else {
            self.query.with_any.push(group);
        }
        self
    }

    /// Requires at least one component ID from `ids` to be present.
    pub fn with_any_ids(mut self, ids: impl IntoIterator<Item = ComponentId>) -> Self {
        let group = ComponentMask::from_ids(ids);
        if group.is_empty() {
            self.query.unsatisfiable = true;
        } else {
            self.query.with_any.push(group);
        }
        self
    }

    /// Excludes entities carrying component type `T`.
    pub fn without<T: 'static>(mut self) -> Self {
        if let Some(id) = self.registry.id::<T>() {
            self.query.without.set(id);
        }
        self
    }

    /// Excludes entities carrying component ID `id`.
    pub fn without_id(mut self, id: ComponentId) -> Self {
        self.query.without.set(id);
        self
    }

    /// Requires component type `T` to be present and changed strictly after `since_tick`.
    pub fn changed<T: 'static>(mut self) -> Self {
        if let Some(id) = self.registry.id::<T>() {
            self.query.with_all.set(id);
            self.query.changed_all.set(id);
        } else {
            self.query.unsatisfiable = true;
        }
        self
    }

    /// Requires component ID `id` to be present and changed strictly after `since_tick`.
    pub fn changed_id(mut self, id: ComponentId) -> Self {
        self.query.with_all.set(id);
        self.query.changed_all.set(id);
        self
    }

    /// Adds component type `T` to the `changed_any` disjunction filter.
    ///
    /// At least one component added via `changed_any` / `changed_any_id` must have changed
    /// strictly after `since_tick`.
    pub fn changed_any<T: 'static>(mut self) -> Self {
        if let Some(id) = self.registry.id::<T>() {
            self.query.changed_any.set(id);
        } else {
            self.changed_any_miss = true;
        }
        self
    }

    /// Adds component ID `id` to the `changed_any` disjunction filter.
    pub fn changed_any_id(mut self, id: ComponentId) -> Self {
        self.query.changed_any.set(id);
        self
    }

    /// Requires component type `T` to be present and added strictly after `since_tick`.
    pub fn added<T: 'static>(mut self) -> Self {
        if let Some(id) = self.registry.id::<T>() {
            self.query.with_all.set(id);
            self.query.added_all.set(id);
        } else {
            self.query.unsatisfiable = true;
        }
        self
    }

    /// Requires component ID `id` to be present and added strictly after `since_tick`.
    pub fn added_id(mut self, id: ComponentId) -> Self {
        self.query.with_all.set(id);
        self.query.added_all.set(id);
        self
    }

    /// Adds component type `T` to the `added_any` disjunction filter.
    pub fn added_any<T: 'static>(mut self) -> Self {
        if let Some(id) = self.registry.id::<T>() {
            self.query.added_any.set(id);
        } else {
            self.added_any_miss = true;
        }
        self
    }

    /// Adds component ID `id` to the `added_any` disjunction filter.
    pub fn added_any_id(mut self, id: ComponentId) -> Self {
        self.query.added_any.set(id);
        self
    }

    /// Sets the exclusive lower-bound tick for `changed_*` and `added_*` predicates.
    pub fn since(mut self, tick: Tick) -> Self {
        self.query.since_tick = Some(tick);
        self
    }

    /// Finalizes and returns the built [`ComponentQuery`].
    pub fn build(mut self) -> ComponentQuery {
        if self.changed_any_miss && self.query.changed_any.is_empty() {
            self.query.unsatisfiable = true;
        }
        if self.added_any_miss && self.query.added_any.is_empty() {
            self.query.unsatisfiable = true;
        }
        self.query
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Position;
    struct Velocity;
    struct Health;
    struct Frozen;
    struct Player;
    struct Unregistered;

    #[test]
    fn component_mask_handles_multi_word_and_canonical_equality() {
        let mut a = ComponentMask::new();
        assert!(a.is_empty());
        assert_eq!(a.len(), 0);

        let c0 = ComponentId(0);
        let c63 = ComponentId(63);
        let c64 = ComponentId(64);
        let c190 = ComponentId(190);

        a.set(c0);
        a.set(c63);
        a.set(c64);
        a.set(c190);
        assert_eq!(a.len(), 4);
        assert!(a.contains(c0));
        assert!(a.contains(c63));
        assert!(a.contains(c64));
        assert!(a.contains(c190));
        assert!(!a.contains(ComponentId(62)));
        assert!(!a.contains(ComponentId(512)));

        let ids: Vec<ComponentId> = a.iter_ids().collect();
        assert_eq!(ids, vec![c0, c63, c64, c190]);

        // Clearing highest word must trim trailing zeros so equality matches a smaller mask.
        assert!(a.clear(c190));
        assert!(!a.clear(c190));
        let mut b = ComponentMask::new();
        b.set(c0);
        b.set(c63);
        b.set(c64);
        assert_eq!(a, b);
    }

    #[test]
    fn component_mask_set_operations() {
        let a = ComponentMask::from_ids([ComponentId(1), ComponentId(2), ComponentId(70)]);
        let b = ComponentMask::from_ids([ComponentId(2), ComponentId(3), ComponentId(70)]);

        assert!(a.intersects(&b));
        assert!(!a.is_disjoint(&b));
        assert!(!a.contains_all(&b));

        let inter = a.intersection(&b);
        assert_eq!(
            inter.iter_ids().collect::<Vec<_>>(),
            vec![ComponentId(2), ComponentId(70)]
        );
        assert!(a.contains_all(&inter));

        let uni = a.union(&b);
        assert_eq!(
            uni.iter_ids().collect::<Vec<_>>(),
            vec![
                ComponentId(1),
                ComponentId(2),
                ComponentId(3),
                ComponentId(70)
            ]
        );

        let diff = a.difference(&b);
        assert_eq!(diff.iter_ids().collect::<Vec<_>>(), vec![ComponentId(1)]);
        assert!(diff.is_disjoint(&b));
    }

    #[test]
    fn component_registry_assigns_stable_ids() {
        let mut reg = ComponentRegistry::new();
        assert!(reg.is_empty());

        let pos = reg.register::<Position>();
        let pos_again = reg.register::<Position>();
        let vel = reg.register::<Velocity>();

        assert_eq!(pos, pos_again);
        assert_ne!(pos, vel);
        assert_eq!(reg.len(), 2);
        assert_eq!(reg.id::<Position>(), Some(pos));
        assert_eq!(reg.id::<Unregistered>(), None);
        assert!(reg.name(pos).is_some_and(|n| n.contains("Position")));
        assert_eq!(reg.mask_of::<Velocity>(), Some(ComponentMask::single(vel)));
    }

    #[test]
    fn tick_modular_comparisons_and_windows() {
        assert!(Tick(2).is_newer_than(Tick(1)));
        assert!(!Tick(1).is_newer_than(Tick(1)));
        assert!(!Tick(1).is_newer_than(Tick(2)));

        // Wrap-around across u64::MAX -> 0 -> 1.
        let before = Tick(u64::MAX - 2);
        let after = Tick(2);
        assert!(after.is_newer_than(before));
        assert!(!before.is_newer_than(after));

        // Window checks: (last_run, this_run]
        assert!(Tick(5).is_in_window(Tick(4), Tick(6)));
        assert!(Tick(6).is_in_window(Tick(4), Tick(6)));
        assert!(!Tick(4).is_in_window(Tick(4), Tick(6)));
        assert!(!Tick(7).is_in_window(Tick(4), Tick(6)));
        assert!(!Tick(5).is_in_window(Tick(5), Tick(5)));
    }

    #[test]
    fn query_builder_structural_matching() {
        let mut reg = ComponentRegistry::new();
        let pos = reg.register::<Position>();
        let vel = reg.register::<Velocity>();
        let hp = reg.register::<Health>();
        let frozen = reg.register::<Frozen>();
        let player = reg.register::<Player>();

        let mut index = EntityMaskIndex::new();
        index.set_mask(1, ComponentMask::from_ids([pos, vel, hp]));
        index.set_mask(2, ComponentMask::from_ids([pos, vel, frozen]));
        index.set_mask(3, ComponentMask::from_ids([pos, player]));
        index.set_mask(4, ComponentMask::from_ids([pos, vel, player]));

        let query = QueryBuilder::new(&reg)
            .with::<Position>()
            .with::<Velocity>()
            .without::<Frozen>()
            .with_any_pair::<Health, Player>()
            .build();

        assert_eq!(query.execute(&index, None), vec![1, 4]);
    }

    #[test]
    fn query_builder_handles_unregistered_types() {
        let mut reg = ComponentRegistry::new();
        let pos = reg.register::<Position>();

        let mut index = EntityMaskIndex::new();
        index.insert_component(10, pos);

        // Unregistered `with` makes the query unsatisfiable.
        let q_with = QueryBuilder::new(&reg)
            .with::<Position>()
            .with::<Unregistered>()
            .build();
        assert!(q_with.unsatisfiable);
        assert!(q_with.execute(&index, None).is_empty());

        // Unregistered `without` is a harmless no-op.
        let q_without = QueryBuilder::new(&reg)
            .with::<Position>()
            .without::<Unregistered>()
            .build();
        assert!(!q_without.unsatisfiable);
        assert_eq!(q_without.execute(&index, None), vec![10]);

        // Unregistered `with_any_pair` where one type IS registered still matches.
        let q_any = QueryBuilder::new(&reg)
            .with_any_pair::<Unregistered, Position>()
            .build();
        assert!(!q_any.unsatisfiable);
        assert_eq!(q_any.execute(&index, None), vec![10]);

        // Unregistered `changed` makes the query unsatisfiable.
        let q_changed = QueryBuilder::new(&reg).changed::<Unregistered>().build();
        assert!(q_changed.unsatisfiable);

        // `changed_any` order does not matter when at least one type is registered.
        let q_changed_any = QueryBuilder::new(&reg)
            .changed_any::<Unregistered>()
            .changed_any::<Position>()
            .build();
        assert!(!q_changed_any.unsatisfiable);
    }

    #[test]
    fn per_tick_change_detection_filters_added_and_changed() {
        let mut reg = ComponentRegistry::new();
        let pos = reg.register::<Position>();
        let vel = reg.register::<Velocity>();

        let mut index = EntityMaskIndex::new();
        let mut tracker = ChangeTracker::new(); // Tick(1)

        // Entity 1 spawned at tick 1.
        index.set_mask(1, ComponentMask::from_ids([pos, vel]));
        tracker.record_added(1, pos);
        tracker.record_added(1, vel);

        // Advance to tick 2: spawn entity 2, mutate entity 1's position only.
        let tick2 = tracker.advance_tick();
        assert_eq!(tick2, Tick(2));
        index.set_mask(2, ComponentMask::from_ids([pos, vel]));
        tracker.record_added(2, pos);
        tracker.record_added(2, vel);
        tracker.record_changed(1, pos);

        // Advance to tick 3: mutate entity 2's velocity.
        let tick3 = tracker.advance_tick();
        assert_eq!(tick3, Tick(3));
        tracker.record_changed(2, vel);

        // Queries since tick 1 see changes from tick 2 and 3.
        let q_changed_pos = QueryBuilder::new(&reg)
            .changed::<Position>()
            .since(Tick(1))
            .build();
        assert_eq!(q_changed_pos.execute(&index, Some(&tracker)), vec![1, 2]);
        // Without a tracker, change-detection queries safely return empty.
        assert!(q_changed_pos.execute(&index, None).is_empty());

        // Queries since tick 2 see only tick 3 changes.
        let q_changed_vel = QueryBuilder::new(&reg)
            .changed::<Velocity>()
            .since(Tick(2))
            .build();
        assert_eq!(q_changed_vel.execute(&index, Some(&tracker)), vec![2]);

        // `added` distinguishes newly spawned components from mutated ones.
        let q_added_pos = QueryBuilder::new(&reg)
            .added::<Position>()
            .since(Tick(1))
            .build();
        assert_eq!(q_added_pos.execute(&index, Some(&tracker)), vec![2]);

        // `changed_any` matches entities where either component changed after tick 2.
        let q_any = QueryBuilder::new(&reg)
            .changed_any::<Position>()
            .changed_any::<Velocity>()
            .since(Tick(2))
            .build();
        assert_eq!(q_any.execute(&index, Some(&tracker)), vec![2]);

        // Removing entity clears its stamps cleanly.
        tracker.remove_entity(2);
        assert!(tracker.stamp(2, vel).is_none());
        assert_eq!(tracker.entity_count(), 1);
    }

    #[test]
    fn entity_mask_index_and_tracker_cleanup() {
        let mut reg = ComponentRegistry::new();
        let pos = reg.register::<Position>();
        let vel = reg.register::<Velocity>();

        let mut index = EntityMaskIndex::new();
        index.insert_component(7, pos);
        index.insert_component(7, vel);
        assert!(index.contains_entity(7));
        assert!(index.remove_component(7, vel));
        assert!(!index.remove_component(7, vel));
        assert_eq!(index.mask(7), Some(&ComponentMask::single(pos)));

        let removed = index.remove_entity(7);
        assert_eq!(removed, Some(ComponentMask::single(pos)));
        assert!(index.is_empty());

        let mut tracker = ChangeTracker::new();
        tracker.record_added(7, pos);
        assert_eq!(tracker.entity_count(), 1);
        assert!(tracker.remove_component(7, pos).is_some());
        assert_eq!(tracker.entity_count(), 0);
    }
}
