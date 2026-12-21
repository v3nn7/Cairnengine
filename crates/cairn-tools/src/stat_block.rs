//! RPG attribute and modifier pipeline with min/max clamping and dirty caching.
//!
//! Each [`Stat`] stores a base value, optional `min`/`max` bounds, and a list of
//! [`StatModifier`] entries. Evaluation follows a deterministic four-stage pipeline:
//!
//! ```text
//! effective_base = base + sum(Base)
//! after_pct_add  = effective_base * (1.0 + sum(PercentAdd))
//! after_pct_mult = after_pct_add * product(1.0 + PercentMult)
//! unclamped      = after_pct_mult + sum(Flat)
//! value          = clamp(unclamped, min, max)
//! ```
//!
//! Results are cached inside a [`Cell<Option<f32>>`] so repeated reads via
//! [`Stat::value`] are `O(1)` until a mutating operation invalidates the cache.
//!
//! [`StatBlock`] groups named attributes in a [`BTreeMap`] for deterministic
//! iteration, serialization, and cross-stat source removal (e.g. unequipping an item).

use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::BTreeMap;

/// Unique identifier for a modifier attached to a [`Stat`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ModifierId(pub u64);

/// Evaluation stage for a [`StatModifier`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ModifierKind {
    /// Additive adjustment applied to the base value before percentage scaling.
    Base,
    /// Additive percentage modifier (`0.2` = `+20%`), summed with other `PercentAdd` terms.
    PercentAdd,
    /// Multiplicative percentage modifier (`0.2` = `× 1.2`), multiplied with other `PercentMult` terms.
    PercentMult,
    /// Additive flat bonus applied after percentage scaling.
    Flat,
}

impl ModifierKind {
    /// Returns the pipeline stage index (0 = [`Self::Base`], 3 = [`Self::Flat`]).
    #[must_use]
    pub const fn priority(self) -> u8 {
        match self {
            Self::Base => 0,
            Self::PercentAdd => 1,
            Self::PercentMult => 2,
            Self::Flat => 3,
        }
    }
}

/// A single modifier entry attached to a [`Stat`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatModifier {
    /// Identifier unique within its owning [`Stat`].
    pub id: ModifierId,
    /// Pipeline stage at which this modifier is applied.
    pub kind: ModifierKind,
    /// Numeric magnitude of the modifier.
    pub value: f32,
    /// Optional origin tag (e.g. `"iron_sword"` or `"buff:haste"`).
    pub source: Option<String>,
}

impl StatModifier {
    /// Creates a new modifier without a source tag.
    #[must_use]
    pub fn new(id: ModifierId, kind: ModifierKind, value: f32) -> Self {
        Self {
            id,
            kind,
            value,
            source: None,
        }
    }

    /// Attaches a source tag to this modifier.
    #[must_use]
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }
}

/// Breakdown of every stage of a [`Stat`] evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModifierSummary {
    /// Unmodified base value.
    pub base: f32,
    /// Sum of all [`ModifierKind::Base`] modifiers.
    pub base_mod_sum: f32,
    /// `base + base_mod_sum`.
    pub effective_base: f32,
    /// Sum of all [`ModifierKind::PercentAdd`] modifiers.
    pub percent_add_sum: f32,
    /// Product of `1.0 + m` across all [`ModifierKind::PercentMult`] modifiers.
    pub percent_mult_product: f32,
    /// Sum of all [`ModifierKind::Flat`] modifiers.
    pub flat_sum: f32,
    /// Value after all modifiers but before `min`/`max` clamping.
    pub unclamped: f32,
    /// Final value after `min`/`max` clamping.
    pub clamped: f32,
}

/// A single numeric RPG attribute with modifier support, bounds clamping, and dirty caching.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stat {
    base: f32,
    min: Option<f32>,
    max: Option<f32>,
    modifiers: Vec<StatModifier>,
    next_modifier_id: u64,
    #[serde(skip)]
    cached_value: Cell<Option<f32>>,
    #[serde(skip)]
    recompute_count: Cell<u64>,
}

impl PartialEq for Stat {
    fn eq(&self, other: &Self) -> bool {
        self.base == other.base
            && self.min == other.min
            && self.max == other.max
            && self.modifiers == other.modifiers
            && self.next_modifier_id == other.next_modifier_id
    }
}

impl Stat {
    /// Creates an unbounded stat with the given base value.
    #[must_use]
    pub fn new(base: f32) -> Self {
        Self {
            base,
            min: None,
            max: None,
            modifiers: Vec::new(),
            next_modifier_id: 1,
            cached_value: Cell::new(None),
            recompute_count: Cell::new(0),
        }
    }

    /// Builder method setting both optional minimum and maximum bounds.
    #[must_use]
    pub fn with_bounds(mut self, min: Option<f32>, max: Option<f32>) -> Self {
        self.set_bounds(min, max);
        self
    }

    /// Builder method setting a lower bound.
    #[must_use]
    pub fn with_min(mut self, min: f32) -> Self {
        self.set_min(Some(min));
        self
    }

    /// Builder method setting an upper bound.
    #[must_use]
    pub fn with_max(mut self, max: f32) -> Self {
        self.set_max(Some(max));
        self
    }

    /// Returns the unmodified base value.
    #[must_use]
    pub fn base(&self) -> f32 {
        self.base
    }

    /// Updates the base value and invalidates the cache if it changed.
    pub fn set_base(&mut self, base: f32) {
        if self.base.to_bits() != base.to_bits() {
            self.base = base;
            self.mark_dirty();
        }
    }

    /// Returns the optional lower bound.
    #[must_use]
    pub fn min(&self) -> Option<f32> {
        self.min
    }

    /// Returns the optional upper bound.
    #[must_use]
    pub fn max(&self) -> Option<f32> {
        self.max
    }

    /// Sets or clears the lower bound and invalidates the cache if it changed.
    pub fn set_min(&mut self, min: Option<f32>) {
        if self.min.map(f32::to_bits) != min.map(f32::to_bits) {
            self.min = min;
            self.mark_dirty();
        }
    }

    /// Sets or clears the upper bound and invalidates the cache if it changed.
    pub fn set_max(&mut self, max: Option<f32>) {
        if self.max.map(f32::to_bits) != max.map(f32::to_bits) {
            self.max = max;
            self.mark_dirty();
        }
    }

    /// Sets or clears both bounds and invalidates the cache if either changed.
    pub fn set_bounds(&mut self, min: Option<f32>, max: Option<f32>) {
        self.set_min(min);
        self.set_max(max);
    }

    /// Returns `true` if the cached value is missing and will be recomputed on the next read.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.cached_value.get().is_none()
    }

    /// Marks the cached value as stale so the next call to [`Self::value`] recomputes it.
    pub fn mark_dirty(&self) {
        self.cached_value.set(None);
    }

    /// Returns the total number of full recomputations performed since creation or deserialization.
    #[must_use]
    pub fn recompute_count(&self) -> u64 {
        self.recompute_count.get()
    }

    /// Adds a modifier without a source tag and returns its [`ModifierId`].
    pub fn add_modifier(&mut self, kind: ModifierKind, value: f32) -> ModifierId {
        let id = self.alloc_modifier_id();
        self.modifiers.push(StatModifier::new(id, kind, value));
        self.mark_dirty();
        id
    }

    /// Adds a modifier tagged with `source` and returns its [`ModifierId`].
    pub fn add_modifier_from(
        &mut self,
        kind: ModifierKind,
        value: f32,
        source: impl Into<String>,
    ) -> ModifierId {
        let id = self.alloc_modifier_id();
        self.modifiers
            .push(StatModifier::new(id, kind, value).with_source(source));
        self.mark_dirty();
        id
    }

    /// Removes the modifier with the given `id`, returning it if found.
    pub fn remove_modifier(&mut self, id: ModifierId) -> Option<StatModifier> {
        let idx = self.modifiers.iter().position(|m| m.id == id)?;
        self.mark_dirty();
        Some(self.modifiers.swap_remove(idx))
    }

    /// Removes all modifiers matching `source` and returns how many were removed.
    pub fn remove_by_source(&mut self, source: &str) -> usize {
        let before = self.modifiers.len();
        self.modifiers
            .retain(|m| m.source.as_deref() != Some(source));
        let removed = before - self.modifiers.len();
        if removed > 0 {
            self.mark_dirty();
        }
        removed
    }

    /// Removes all modifiers from this stat and returns how many were removed.
    pub fn clear_modifiers(&mut self) -> usize {
        let removed = self.modifiers.len();
        if removed > 0 {
            self.modifiers.clear();
            self.mark_dirty();
        }
        removed
    }

    /// Returns a slice of all currently attached modifiers.
    #[must_use]
    pub fn modifiers(&self) -> &[StatModifier] {
        &self.modifiers
    }

    /// Returns the evaluated, clamped value, using the cached result when clean.
    #[must_use]
    pub fn value(&self) -> f32 {
        if let Some(cached) = self.cached_value.get() {
            return cached;
        }
        let computed = self.modifier_summary().clamped;
        self.cached_value.set(Some(computed));
        self.recompute_count.set(self.recompute_count.get() + 1);
        computed
    }

    /// Computes the pipeline result before `min`/`max` clamping without mutating the cache.
    #[must_use]
    pub fn unclamped_value(&self) -> f32 {
        self.modifier_summary().unclamped
    }

    /// Returns `base + sum(Base)` without mutating the cache.
    #[must_use]
    pub fn effective_base(&self) -> f32 {
        let base_mod_sum: f32 = self
            .modifiers
            .iter()
            .filter(|m| m.kind == ModifierKind::Base)
            .map(|m| m.value)
            .sum();
        self.base + base_mod_sum
    }

    /// Computes a full stage-by-stage [`ModifierSummary`] without mutating the cache.
    #[must_use]
    pub fn modifier_summary(&self) -> ModifierSummary {
        let mut base_mod_sum = 0.0_f32;
        let mut percent_add_sum = 0.0_f32;
        let mut percent_mult_product = 1.0_f32;
        let mut flat_sum = 0.0_f32;

        for m in &self.modifiers {
            match m.kind {
                ModifierKind::Base => base_mod_sum += m.value,
                ModifierKind::PercentAdd => percent_add_sum += m.value,
                ModifierKind::PercentMult => percent_mult_product *= 1.0 + m.value,
                ModifierKind::Flat => flat_sum += m.value,
            }
        }

        let effective_base = self.base + base_mod_sum;
        let unclamped = effective_base * (1.0 + percent_add_sum) * percent_mult_product + flat_sum;
        let clamped = clamp_optional(unclamped, self.min, self.max);

        ModifierSummary {
            base: self.base,
            base_mod_sum,
            effective_base,
            percent_add_sum,
            percent_mult_product,
            flat_sum,
            unclamped,
            clamped,
        }
    }

    fn alloc_modifier_id(&mut self) -> ModifierId {
        let id = ModifierId(self.next_modifier_id);
        self.next_modifier_id = self.next_modifier_id.saturating_add(1);
        id
    }
}

/// Applies optional lower and upper bounds without panicking when `min > max`.
fn clamp_optional(value: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    let mut out = value;
    if let Some(lo) = min {
        out = out.max(lo);
    }
    if let Some(hi) = max {
        out = out.min(hi);
    }
    out
}

/// A named collection of RPG attributes stored in deterministic key order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StatBlock {
    stats: BTreeMap<String, Stat>,
}

impl StatBlock {
    /// Creates an empty stat block.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a named stat, returning the previous stat if present.
    pub fn insert(&mut self, name: impl Into<String>, stat: Stat) -> Option<Stat> {
        self.stats.insert(name.into(), stat)
    }

    /// Sets the base value of `name`, inserting a new unbounded [`Stat`] if absent.
    pub fn set_base(&mut self, name: impl Into<String>, base: f32) -> &mut Stat {
        let stat = self
            .stats
            .entry(name.into())
            .or_insert_with(|| Stat::new(base));
        stat.set_base(base);
        stat
    }

    /// Returns a reference to the named stat, if present.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Stat> {
        self.stats.get(name)
    }

    /// Returns a mutable reference to the named stat, if present.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut Stat> {
        self.stats.get_mut(name)
    }

    /// Removes and returns the named stat, if present.
    pub fn remove(&mut self, name: &str) -> Option<Stat> {
        self.stats.remove(name)
    }

    /// Returns `true` if a stat with `name` exists.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.stats.contains_key(name)
    }

    /// Returns the number of stats in this block.
    #[must_use]
    pub fn len(&self) -> usize {
        self.stats.len()
    }

    /// Returns `true` if this block contains no stats.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stats.is_empty()
    }

    /// Returns the evaluated, clamped value of `name`, if present.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<f32> {
        self.stats.get(name).map(Stat::value)
    }

    /// Adds a modifier without a source tag to `name`, returning `None` if `name` is absent.
    pub fn add_modifier(
        &mut self,
        name: &str,
        kind: ModifierKind,
        value: f32,
    ) -> Option<ModifierId> {
        self.stats
            .get_mut(name)
            .map(|stat| stat.add_modifier(kind, value))
    }

    /// Adds a source-tagged modifier to `name`, returning `None` if `name` is absent.
    pub fn add_modifier_from(
        &mut self,
        name: &str,
        kind: ModifierKind,
        value: f32,
        source: impl Into<String>,
    ) -> Option<ModifierId> {
        self.stats
            .get_mut(name)
            .map(|stat| stat.add_modifier_from(kind, value, source))
    }

    /// Removes a specific modifier from `name`, returning it if both exist.
    pub fn remove_modifier(&mut self, name: &str, id: ModifierId) -> Option<StatModifier> {
        self.stats
            .get_mut(name)
            .and_then(|stat| stat.remove_modifier(id))
    }

    /// Removes all modifiers matching `source` across every stat in the block.
    ///
    /// Returns the total number of removed modifiers.
    pub fn remove_by_source(&mut self, source: &str) -> usize {
        self.stats
            .values_mut()
            .map(|stat| stat.remove_by_source(source))
            .sum()
    }

    /// Removes all modifiers from every stat in the block.
    ///
    /// Returns the total number of removed modifiers.
    pub fn clear_modifiers(&mut self) -> usize {
        self.stats.values_mut().map(Stat::clear_modifiers).sum()
    }

    /// Iterates over all `(name, stat)` pairs in sorted key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Stat)> {
        self.stats.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Mutably iterates over all `(name, stat)` pairs in sorted key order.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut Stat)> {
        self.stats.iter_mut().map(|(k, v)| (k.as_str(), v))
    }

    /// Iterates over all stat names in sorted key order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.stats.keys().map(String::as_str)
    }

    /// Evaluates every stat and returns a sorted map of stat names to final values.
    #[must_use]
    pub fn snapshot(&self) -> BTreeMap<String, f32> {
        self.stats
            .iter()
            .map(|(k, stat)| (k.clone(), stat.value()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(actual: f32, expected: f32, eps: f32) {
        assert!(
            (actual - expected).abs() <= eps,
            "expected {expected} ± {eps}, got {actual}"
        );
    }

    #[test]
    fn pipeline_order_base_pct_add_pct_mult_flat() {
        let mut stat = Stat::new(100.0);
        // Add out of order to verify evaluation order is independent of insertion order.
        stat.add_modifier(ModifierKind::Flat, 15.0);
        stat.add_modifier(ModifierKind::PercentMult, 0.25);
        stat.add_modifier(ModifierKind::PercentAdd, 0.20);
        stat.add_modifier(ModifierKind::Base, 20.0);
        stat.add_modifier(ModifierKind::PercentAdd, 0.30);
        stat.add_modifier(ModifierKind::PercentMult, -0.20);

        // effective_base = 100 + 20 = 120
        // percent_add    = 1 + (0.20 + 0.30) = 1.50  -> 120 * 1.50 = 180
        // percent_mult   = (1 + 0.25) * (1 - 0.20) = 1.00 -> 180 * 1.00 = 180
        // flat           = 180 + 15 = 195
        let summary = stat.modifier_summary();
        assert_approx(summary.base, 100.0, 1e-5);
        assert_approx(summary.base_mod_sum, 20.0, 1e-5);
        assert_approx(summary.effective_base, 120.0, 1e-5);
        assert_approx(summary.percent_add_sum, 0.50, 1e-5);
        assert_approx(summary.percent_mult_product, 1.00, 1e-5);
        assert_approx(summary.flat_sum, 15.0, 1e-5);
        assert_approx(summary.unclamped, 195.0, 1e-5);
        assert_approx(stat.value(), 195.0, 1e-5);
    }

    #[test]
    fn min_max_clamping_and_unclamped_value() {
        let mut stat = Stat::new(50.0).with_min(0.0).with_max(100.0);
        let buff = stat.add_modifier(ModifierKind::Flat, 80.0);
        assert_approx(stat.unclamped_value(), 130.0, 1e-5);
        assert_approx(stat.value(), 100.0, 1e-5);

        stat.remove_modifier(buff);
        stat.add_modifier(ModifierKind::Flat, -999.0);
        assert_approx(stat.unclamped_value(), -949.0, 1e-5);
        assert_approx(stat.value(), 0.0, 1e-5);

        // Removing the upper bound exposes the new maximum immediately.
        stat.clear_modifiers();
        stat.add_modifier(ModifierKind::Flat, 200.0);
        assert_approx(stat.value(), 100.0, 1e-5);
        stat.set_max(None);
        assert_approx(stat.value(), 250.0, 1e-5);
    }

    #[test]
    fn inverted_bounds_do_not_panic() {
        let stat = Stat::new(50.0).with_bounds(Some(80.0), Some(40.0));
        // max(80.0) -> 80.0, then min(40.0) -> 40.0
        assert_approx(stat.value(), 40.0, 1e-5);
    }

    #[test]
    fn dirty_caching_tracks_recomputes_accurately() {
        let mut stat = Stat::new(10.0);
        assert!(stat.is_dirty());
        assert_eq!(stat.recompute_count(), 0);

        assert_approx(stat.value(), 10.0, 1e-5);
        assert!(!stat.is_dirty());
        assert_eq!(stat.recompute_count(), 1);

        // Repeated reads hit the cache.
        assert_approx(stat.value(), 10.0, 1e-5);
        assert_approx(stat.value(), 10.0, 1e-5);
        assert_eq!(stat.recompute_count(), 1);

        // Setting the same base value keeps the cache clean.
        stat.set_base(10.0);
        assert!(!stat.is_dirty());
        assert_approx(stat.value(), 10.0, 1e-5);
        assert_eq!(stat.recompute_count(), 1);

        // Changing base invalidates the cache.
        stat.set_base(25.0);
        assert!(stat.is_dirty());
        assert_approx(stat.value(), 25.0, 1e-5);
        assert_eq!(stat.recompute_count(), 2);

        // Adding a modifier invalidates the cache.
        let id = stat.add_modifier(ModifierKind::Flat, 5.0);
        assert!(stat.is_dirty());
        assert_approx(stat.value(), 30.0, 1e-5);
        assert_eq!(stat.recompute_count(), 3);

        // Removing a non-existent modifier keeps the cache clean.
        assert!(stat.remove_modifier(ModifierId(999)).is_none());
        assert!(!stat.is_dirty());
        assert_eq!(stat.recompute_count(), 3);

        // Removing an existing modifier invalidates the cache.
        assert!(stat.remove_modifier(id).is_some());
        assert!(stat.is_dirty());
        assert_approx(stat.value(), 25.0, 1e-5);
        assert_eq!(stat.recompute_count(), 4);

        // modifier_summary and effective_base do not disturb cache or recompute_count.
        let _ = stat.effective_base();
        let _ = stat.modifier_summary();
        assert_eq!(stat.recompute_count(), 4);

        // Manual invalidation forces a recompute on next read.
        stat.mark_dirty();
        assert!(stat.is_dirty());
        assert_approx(stat.value(), 25.0, 1e-5);
        assert_eq!(stat.recompute_count(), 5);
    }

    #[test]
    fn modifier_id_never_reused_after_removal() {
        let mut stat = Stat::new(1.0);
        let id1 = stat.add_modifier(ModifierKind::Flat, 1.0);
        let id2 = stat.add_modifier(ModifierKind::Flat, 2.0);
        stat.remove_modifier(id1);
        let id3 = stat.add_modifier(ModifierKind::Flat, 3.0);
        assert_ne!(id1, id2);
        assert_ne!(id2, id3);
        assert_ne!(id1, id3);
        assert!(id3 > id2);
    }

    #[test]
    fn remove_by_source_and_stat_block_operations() {
        let mut block = StatBlock::new();
        block.insert("attack", Stat::new(20.0).with_min(0.0));
        block.insert("speed", Stat::new(5.0).with_bounds(Some(0.0), Some(12.0)));
        block.set_base("hp", 100.0);

        block.add_modifier_from("attack", ModifierKind::Base, 10.0, "iron_sword");
        block.add_modifier_from("speed", ModifierKind::PercentAdd, -0.1, "iron_sword");
        block.add_modifier_from("attack", ModifierKind::PercentAdd, 0.5, "berserk");

        // attack: (20 + 10) * 1.5 = 45
        // speed:  5 * 0.9 = 4.5
        // hp:     100
        let snap = block.snapshot();
        assert_approx(snap["attack"], 45.0, 1e-5);
        assert_approx(snap["speed"], 4.5, 1e-5);
        assert_approx(snap["hp"], 100.0, 1e-5);

        // Unequipping iron_sword removes modifiers from both stats.
        assert_eq!(block.remove_by_source("iron_sword"), 2);
        assert_approx(block.value("attack").unwrap(), 30.0, 1e-5);
        assert_approx(block.value("speed").unwrap(), 5.0, 1e-5);

        // Removing an absent source is a no-op.
        assert_eq!(block.remove_by_source("iron_sword"), 0);

        // Adding a modifier to a missing stat returns None.
        assert!(
            block
                .add_modifier("mana", ModifierKind::Flat, 10.0)
                .is_none()
        );
        assert_eq!(block.clear_modifiers(), 1);
        assert_approx(block.value("attack").unwrap(), 20.0, 1e-5);

        let names: Vec<&str> = block.names().collect();
        assert_eq!(names, vec!["attack", "hp", "speed"]);
    }

    #[test]
    fn negative_and_zero_modifiers_behave_as_expected() {
        let mut stat = Stat::new(100.0).with_min(0.0);
        stat.add_modifier(ModifierKind::PercentAdd, -1.5);
        // 100 * (1 - 1.5) = -50 -> clamped to 0
        assert_approx(stat.unclamped_value(), -50.0, 1e-5);
        assert_approx(stat.value(), 0.0, 1e-5);

        stat.clear_modifiers();
        stat.add_modifier(ModifierKind::PercentMult, -1.0);
        // 100 * 0 = 0
        assert_approx(stat.value(), 0.0, 1e-5);
    }

    #[test]
    fn serde_round_trip_preserves_state_and_skips_cache() {
        let mut block = StatBlock::new();
        block.insert("str", Stat::new(12.0).with_bounds(Some(1.0), Some(99.0)));
        block.add_modifier_from("str", ModifierKind::Base, 3.0, "ring");
        block.add_modifier_from("str", ModifierKind::PercentAdd, 0.2, "aura");
        // Populate cache before serializing.
        assert_approx(block.value("str").unwrap(), 18.0, 1e-5);

        let json = serde_json::to_string(&block).expect("serialize StatBlock");
        assert!(!json.contains("cached_value"));
        assert!(!json.contains("recompute_count"));

        let mut restored: StatBlock = serde_json::from_str(&json).expect("deserialize StatBlock");
        assert_eq!(restored, block);

        let str_stat = restored.get("str").unwrap();
        assert!(str_stat.is_dirty());
        assert_eq!(str_stat.recompute_count(), 0);
        assert_approx(str_stat.value(), 18.0, 1e-5);
        assert_eq!(str_stat.recompute_count(), 1);

        // Next allocated modifier id does not collide with deserialized ids.
        let new_id = restored
            .add_modifier("str", ModifierKind::Flat, 2.0)
            .unwrap();
        assert!(new_id.0 >= 3);
        assert_approx(restored.value("str").unwrap(), 20.0, 1e-5);
    }

    #[test]
    fn modifier_kind_priority_matches_pipeline_order() {
        assert!(ModifierKind::Base.priority() < ModifierKind::PercentAdd.priority());
        assert!(ModifierKind::PercentAdd.priority() < ModifierKind::PercentMult.priority());
        assert!(ModifierKind::PercentMult.priority() < ModifierKind::Flat.priority());
    }
}
