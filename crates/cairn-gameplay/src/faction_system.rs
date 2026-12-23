//! Faction reputation matrix, disposition tiers, clamped deltas, and change events.
//!
//! [`FactionSystem`] tracks an asymmetric reputation matrix between registered
//! factions, classifies standings into [`DispositionTier`] buckets using
//! configurable [`DispositionThresholds`], clamps all mutations to
//! [`ReputationBounds`], and records [`ReputationChangeEvent`] entries whenever
//! an effective standing changes.
//!
//! # Example
//! ```
//! use cairn_gameplay::faction_system::{DispositionTier, FactionDescriptor, FactionId, FactionSystem};
//!
//! let mut factions = FactionSystem::new();
//! let guild = FactionId::new(1);
//! let raiders = FactionId::new(2);
//!
//! factions.register_faction(FactionDescriptor::new(guild, "Guild")).unwrap();
//! factions.register_faction(FactionDescriptor::new(raiders, "Raiders")).unwrap();
//!
//! let event = factions.adjust_reputation_with_reason(guild, raiders, -40.0, "raid").unwrap();
//! assert!(event.is_some());
//! assert!(factions.is_hostile(guild, raiders));
//! assert_eq!(factions.disposition(guild, raiders), DispositionTier::Hostile);
//! ```

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Lightweight identifier for a faction within a [`FactionSystem`].
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default,
)]
pub struct FactionId(pub u32);

impl FactionId {
    /// Creates a new [`FactionId`] wrapping the given raw integer.
    #[must_use]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Returns the underlying raw integer value.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl fmt::Display for FactionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Faction({})", self.0)
    }
}

/// Metadata and default standing behavior for a registered faction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FactionDescriptor {
    /// Unique identifier for this faction.
    pub id: FactionId,
    /// Human-readable display name.
    pub name: String,
    /// Optional flavor or design description.
    pub description: String,
    /// Default standing toward other factions when no explicit relation is stored.
    pub default_standing: f32,
    /// Default standing toward itself when no explicit relation is stored.
    pub self_standing: f32,
    /// Whether this faction should be hidden from player-facing UI lists.
    pub is_hidden: bool,
}

impl FactionDescriptor {
    /// Creates a new faction descriptor with neutral (`0.0`) standing toward
    /// others and allied (`100.0`) standing toward itself.
    #[must_use]
    pub fn new(id: FactionId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            description: String::new(),
            default_standing: 0.0,
            self_standing: 100.0,
            is_hidden: false,
        }
    }

    /// Sets the faction description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Sets the default standing toward other factions.
    #[must_use]
    pub const fn with_default_standing(mut self, standing: f32) -> Self {
        self.default_standing = standing;
        self
    }

    /// Sets the default standing toward itself.
    #[must_use]
    pub const fn with_self_standing(mut self, standing: f32) -> Self {
        self.self_standing = standing;
        self
    }

    /// Marks whether this faction is hidden from player-facing lists.
    #[must_use]
    pub const fn with_hidden(mut self, hidden: bool) -> Self {
        self.is_hidden = hidden;
        self
    }
}

/// Qualitative standing bucket derived from a numeric reputation value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DispositionTier {
    /// Actively attacked on sight and permanently distrusted.
    Hated,
    /// Actively hostile and eligible for combat.
    Hostile,
    /// Wary or antagonistic, but not immediately aggressive.
    Unfriendly,
    /// Neither friend nor foe.
    Neutral,
    /// Cooperative and well-disposed.
    Friendly,
    /// Highly trusted and favored.
    Honored,
    /// Sworn ally with mutual support.
    Allied,
}

impl DispositionTier {
    /// Returns `true` for [`DispositionTier::Hated`] and [`DispositionTier::Hostile`].
    #[must_use]
    pub const fn is_hostile(self) -> bool {
        matches!(self, Self::Hated | Self::Hostile)
    }

    /// Returns `true` for [`DispositionTier::Hated`], [`DispositionTier::Hostile`],
    /// or [`DispositionTier::Unfriendly`].
    #[must_use]
    pub const fn is_unfriendly_or_worse(self) -> bool {
        matches!(self, Self::Hated | Self::Hostile | Self::Unfriendly)
    }

    /// Returns `true` when the tier is [`DispositionTier::Neutral`].
    #[must_use]
    pub const fn is_neutral(self) -> bool {
        matches!(self, Self::Neutral)
    }

    /// Returns `true` for [`DispositionTier::Friendly`], [`DispositionTier::Honored`],
    /// or [`DispositionTier::Allied`].
    #[must_use]
    pub const fn is_friendly_or_better(self) -> bool {
        matches!(self, Self::Friendly | Self::Honored | Self::Allied)
    }

    /// Returns `true` when the tier is [`DispositionTier::Allied`].
    #[must_use]
    pub const fn is_ally(self) -> bool {
        matches!(self, Self::Allied)
    }

    /// Returns a static display label for this tier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hated => "Hated",
            Self::Hostile => "Hostile",
            Self::Unfriendly => "Unfriendly",
            Self::Neutral => "Neutral",
            Self::Friendly => "Friendly",
            Self::Honored => "Honored",
            Self::Allied => "Allied",
        }
    }
}

impl fmt::Display for DispositionTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Numeric boundary thresholds used to map reputation scores to [`DispositionTier`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DispositionThresholds {
    /// Values `<= hated_max` map to [`DispositionTier::Hated`].
    pub hated_max: f32,
    /// Values in `(hated_max, hostile_max]` map to [`DispositionTier::Hostile`].
    pub hostile_max: f32,
    /// Values in `(hostile_max, unfriendly_max]` map to [`DispositionTier::Unfriendly`].
    pub unfriendly_max: f32,
    /// Values in `[friendly_min, honored_min)` map to [`DispositionTier::Friendly`].
    pub friendly_min: f32,
    /// Values in `[honored_min, allied_min)` map to [`DispositionTier::Honored`].
    pub honored_min: f32,
    /// Values `>= allied_min` map to [`DispositionTier::Allied`].
    pub allied_min: f32,
}

impl Default for DispositionThresholds {
    fn default() -> Self {
        Self {
            hated_max: -75.0,
            hostile_max: -25.0,
            unfriendly_max: -5.0,
            friendly_min: 25.0,
            honored_min: 50.0,
            allied_min: 75.0,
        }
    }
}

impl DispositionThresholds {
    /// Returns `true` if all thresholds are finite and strictly ordered.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let vals = [
            self.hated_max,
            self.hostile_max,
            self.unfriendly_max,
            self.friendly_min,
            self.honored_min,
            self.allied_min,
        ];
        if !vals.iter().all(|v| v.is_finite()) {
            return false;
        }
        vals.windows(2).all(|w| w[0] < w[1])
    }

    /// Classifies a numeric reputation score into a [`DispositionTier`].
    #[must_use]
    pub fn classify(&self, value: f32) -> DispositionTier {
        if value.is_nan() {
            return DispositionTier::Neutral;
        }
        if value <= self.hated_max {
            DispositionTier::Hated
        } else if value <= self.hostile_max {
            DispositionTier::Hostile
        } else if value <= self.unfriendly_max {
            DispositionTier::Unfriendly
        } else if value < self.friendly_min {
            DispositionTier::Neutral
        } else if value < self.honored_min {
            DispositionTier::Friendly
        } else if value < self.allied_min {
            DispositionTier::Honored
        } else {
            DispositionTier::Allied
        }
    }
}

/// Inclusive minimum and maximum bounds for numeric reputation values.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReputationBounds {
    /// Minimum allowed reputation score.
    pub min: f32,
    /// Maximum allowed reputation score.
    pub max: f32,
}

impl Default for ReputationBounds {
    fn default() -> Self {
        Self {
            min: -100.0,
            max: 100.0,
        }
    }
}

impl ReputationBounds {
    /// Creates new reputation bounds, swapping endpoints if `min > max`.
    #[must_use]
    pub fn new(min: f32, max: f32) -> Self {
        if min <= max {
            Self { min, max }
        } else {
            Self { min: max, max: min }
        }
    }

    /// Clamps `value` into `[self.min, self.max]`.
    ///
    /// `NaN` inputs are mapped to `0.0` before clamping.
    #[must_use]
    pub fn clamp(&self, value: f32) -> f32 {
        let safe = if value.is_nan() { 0.0 } else { value };
        safe.clamp(self.min, self.max)
    }
}

/// Event emitted whenever a faction pair's effective reputation changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReputationChangeEvent {
    /// Faction whose opinion changed.
    pub source: FactionId,
    /// Faction being evaluated.
    pub target: FactionId,
    /// Reputation before the change.
    pub previous_value: f32,
    /// Reputation after clamping and applying the change.
    pub new_value: f32,
    /// Delta originally requested (or `new_value - previous_value` for direct sets).
    pub requested_delta: f32,
    /// Actual effective change (`new_value - previous_value`).
    pub applied_delta: f32,
    /// Disposition tier before the change.
    pub previous_tier: DispositionTier,
    /// Disposition tier after the change.
    pub new_tier: DispositionTier,
    /// `true` when `previous_tier != new_tier`.
    pub tier_changed: bool,
    /// `true` when the raw target value was clamped to [`ReputationBounds`].
    pub clamped: bool,
    /// Optional human-readable reason or gameplay tag for the change.
    pub reason: Option<String>,
}

impl ReputationChangeEvent {
    /// Returns `true` if this change transitioned the relation into a hostile tier.
    #[must_use]
    pub const fn became_hostile(&self) -> bool {
        !self.previous_tier.is_hostile() && self.new_tier.is_hostile()
    }

    /// Returns `true` if this change transitioned the relation into [`DispositionTier::Allied`].
    #[must_use]
    pub const fn became_ally(&self) -> bool {
        !self.previous_tier.is_ally() && self.new_tier.is_ally()
    }

    /// Returns `true` if reputation increased.
    #[must_use]
    pub fn is_improvement(&self) -> bool {
        self.applied_delta > 0.0
    }
}

/// Errors returned by [`FactionSystem`] operations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FactionSystemError {
    /// Referenced faction has not been registered.
    UnknownFaction(FactionId),
    /// Attempted to register a faction ID that already exists.
    DuplicateFaction(FactionId),
    /// Provided [`DispositionThresholds`] are non-finite or not strictly ascending.
    InvalidThresholds,
}

impl fmt::Display for FactionSystemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFaction(id) => write!(f, "unknown faction: {id}"),
            Self::DuplicateFaction(id) => write!(f, "duplicate faction: {id}"),
            Self::InvalidThresholds => {
                f.write_str("disposition thresholds must be finite and strictly ascending")
            }
        }
    }
}

impl std::error::Error for FactionSystemError {}

/// Asymmetric faction reputation matrix with disposition queries and event tracking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FactionSystem {
    factions: BTreeMap<FactionId, FactionDescriptor>,
    /// Explicit directional overrides: `relations[source][target] = standing`.
    relations: BTreeMap<FactionId, BTreeMap<FactionId, f32>>,
    bounds: ReputationBounds,
    thresholds: DispositionThresholds,
    next_id: u32,
    #[serde(default)]
    event_queue: Vec<ReputationChangeEvent>,
}

impl Default for FactionSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FactionSystem {
    /// Creates an empty [`FactionSystem`] with default bounds (`[-100, 100]`)
    /// and default [`DispositionThresholds`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            factions: BTreeMap::new(),
            relations: BTreeMap::new(),
            bounds: ReputationBounds::default(),
            thresholds: DispositionThresholds::default(),
            next_id: 1,
            event_queue: Vec::new(),
        }
    }

    /// Creates an empty [`FactionSystem`] with custom bounds and thresholds.
    pub fn with_config(
        bounds: ReputationBounds,
        thresholds: DispositionThresholds,
    ) -> Result<Self, FactionSystemError> {
        if !thresholds.is_valid() {
            return Err(FactionSystemError::InvalidThresholds);
        }
        Ok(Self {
            factions: BTreeMap::new(),
            relations: BTreeMap::new(),
            bounds: ReputationBounds::new(bounds.min, bounds.max),
            thresholds,
            next_id: 1,
            event_queue: Vec::new(),
        })
    }

    /// Returns the active [`ReputationBounds`].
    #[must_use]
    pub const fn bounds(&self) -> ReputationBounds {
        self.bounds
    }

    /// Updates the active [`ReputationBounds`] and re-clamps all stored relations.
    pub fn set_bounds(&mut self, bounds: ReputationBounds) {
        self.bounds = ReputationBounds::new(bounds.min, bounds.max);
        for targets in self.relations.values_mut() {
            for value in targets.values_mut() {
                *value = self.bounds.clamp(*value);
            }
        }
    }

    /// Returns the active [`DispositionThresholds`].
    #[must_use]
    pub const fn thresholds(&self) -> DispositionThresholds {
        self.thresholds
    }

    /// Updates the active [`DispositionThresholds`].
    pub fn set_thresholds(
        &mut self,
        thresholds: DispositionThresholds,
    ) -> Result<(), FactionSystemError> {
        if !thresholds.is_valid() {
            return Err(FactionSystemError::InvalidThresholds);
        }
        self.thresholds = thresholds;
        Ok(())
    }

    /// Registers a new faction descriptor.
    pub fn register_faction(
        &mut self,
        descriptor: FactionDescriptor,
    ) -> Result<(), FactionSystemError> {
        if self.factions.contains_key(&descriptor.id) {
            return Err(FactionSystemError::DuplicateFaction(descriptor.id));
        }
        if descriptor.id.0 >= self.next_id {
            self.next_id = descriptor.id.0.saturating_add(1);
        }
        self.factions.insert(descriptor.id, descriptor);
        Ok(())
    }

    /// Registers a faction with an auto-assigned [`FactionId`] and returns it.
    pub fn register_faction_by_name(&mut self, name: impl Into<String>) -> FactionId {
        while self.factions.contains_key(&FactionId(self.next_id)) {
            self.next_id = self.next_id.saturating_add(1);
        }
        let id = FactionId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.factions.insert(id, FactionDescriptor::new(id, name));
        id
    }

    /// Removes a faction and all stored relations referencing it.
    pub fn unregister_faction(&mut self, id: FactionId) -> Option<FactionDescriptor> {
        let removed = self.factions.remove(&id)?;
        self.relations.remove(&id);
        for targets in self.relations.values_mut() {
            targets.remove(&id);
        }
        self.relations.retain(|_, targets| !targets.is_empty());
        Some(removed)
    }

    /// Returns `true` if `id` is registered.
    #[must_use]
    pub fn contains(&self, id: FactionId) -> bool {
        self.factions.contains_key(&id)
    }

    /// Returns the descriptor for `id`, if registered.
    #[must_use]
    pub fn get_faction(&self, id: FactionId) -> Option<&FactionDescriptor> {
        self.factions.get(&id)
    }

    /// Returns the number of registered factions.
    #[must_use]
    pub fn faction_count(&self) -> usize {
        self.factions.len()
    }

    /// Iterates over all registered faction descriptors in [`FactionId`] order.
    pub fn factions(&self) -> impl Iterator<Item = &FactionDescriptor> {
        self.factions.values()
    }

    /// Iterates over all registered [`FactionId`] values in ascending order.
    pub fn faction_ids(&self) -> impl Iterator<Item = FactionId> + '_ {
        self.factions.keys().copied()
    }

    /// Returns `source`'s effective reputation toward `target`.
    ///
    /// Falls back to `source`'s `self_standing` (when `source == target`),
    /// `source`'s `default_standing` (when registered), or `0.0` (when unregistered),
    /// always clamped to [`ReputationBounds`].
    #[must_use]
    pub fn reputation(&self, source: FactionId, target: FactionId) -> f32 {
        if let Some(value) = self.relations.get(&source).and_then(|m| m.get(&target)) {
            return self.bounds.clamp(*value);
        }
        self.default_reputation(source, target)
    }

    fn default_reputation(&self, source: FactionId, target: FactionId) -> f32 {
        if let Some(desc) = self.factions.get(&source) {
            let fallback = if source == target {
                desc.self_standing
            } else {
                desc.default_standing
            };
            self.bounds.clamp(fallback)
        } else {
            self.bounds.clamp(0.0)
        }
    }

    /// Checked version of [`Self::reputation`] requiring both factions to be registered.
    pub fn try_reputation(
        &self,
        source: FactionId,
        target: FactionId,
    ) -> Result<f32, FactionSystemError> {
        self.ensure_registered(source)?;
        self.ensure_registered(target)?;
        Ok(self.reputation(source, target))
    }

    /// Returns `source`'s [`DispositionTier`] toward `target`.
    #[must_use]
    pub fn disposition(&self, source: FactionId, target: FactionId) -> DispositionTier {
        self.thresholds.classify(self.reputation(source, target))
    }

    /// Checked version of [`Self::disposition`] requiring both factions to be registered.
    pub fn try_disposition(
        &self,
        source: FactionId,
        target: FactionId,
    ) -> Result<DispositionTier, FactionSystemError> {
        let rep = self.try_reputation(source, target)?;
        Ok(self.thresholds.classify(rep))
    }

    /// Returns `true` if `source` considers `target` hostile (`Hated` or `Hostile`).
    #[must_use]
    pub fn is_hostile(&self, source: FactionId, target: FactionId) -> bool {
        self.disposition(source, target).is_hostile()
    }

    /// Returns `true` if both factions consider each other hostile.
    #[must_use]
    pub fn is_mutually_hostile(&self, a: FactionId, b: FactionId) -> bool {
        self.is_hostile(a, b) && self.is_hostile(b, a)
    }

    /// Returns `true` if `source` considers `target` an ally (`Allied`).
    #[must_use]
    pub fn is_ally(&self, source: FactionId, target: FactionId) -> bool {
        self.disposition(source, target).is_ally()
    }

    /// Returns `true` if both factions consider each other allied.
    #[must_use]
    pub fn is_mutually_allied(&self, a: FactionId, b: FactionId) -> bool {
        self.is_ally(a, b) && self.is_ally(b, a)
    }

    /// Returns `true` if `source` is `Friendly`, `Honored`, or `Allied` with `target`.
    #[must_use]
    pub fn is_friendly(&self, source: FactionId, target: FactionId) -> bool {
        self.disposition(source, target).is_friendly_or_better()
    }

    /// Returns `true` if `source` is `Neutral` toward `target`.
    #[must_use]
    pub fn is_neutral(&self, source: FactionId, target: FactionId) -> bool {
        self.disposition(source, target).is_neutral()
    }

    /// Returns `true` if `attacker` may attack `target` (hostile and distinct factions).
    #[must_use]
    pub fn can_attack(&self, attacker: FactionId, target: FactionId) -> bool {
        attacker != target && self.is_hostile(attacker, target)
    }

    /// Returns all registered factions that are hostile toward `target`.
    #[must_use]
    pub fn hostile_factions_to(&self, target: FactionId) -> Vec<FactionId> {
        self.factions
            .keys()
            .copied()
            .filter(|&src| src != target && self.is_hostile(src, target))
            .collect()
    }

    /// Returns all registered factions toward which `source` is hostile.
    #[must_use]
    pub fn hostile_targets_of(&self, source: FactionId) -> Vec<FactionId> {
        self.factions
            .keys()
            .copied()
            .filter(|&dst| dst != source && self.is_hostile(source, dst))
            .collect()
    }

    /// Returns all other registered factions that `source` considers [`DispositionTier::Allied`].
    #[must_use]
    pub fn allies_of(&self, source: FactionId) -> Vec<FactionId> {
        self.factions
            .keys()
            .copied()
            .filter(|&other| other != source && self.is_ally(source, other))
            .collect()
    }

    /// Returns all other registered factions with a mutual [`DispositionTier::Allied`] bond.
    #[must_use]
    pub fn mutual_allies_of(&self, source: FactionId) -> Vec<FactionId> {
        self.factions
            .keys()
            .copied()
            .filter(|&other| other != source && self.is_mutually_allied(source, other))
            .collect()
    }

    /// Returns a deterministic snapshot of `(source, target, reputation)` for all
    /// pairs of registered factions.
    #[must_use]
    pub fn standing_matrix(&self) -> Vec<(FactionId, FactionId, f32)> {
        let mut out = Vec::with_capacity(self.factions.len() * self.factions.len());
        for &src in self.factions.keys() {
            for &dst in self.factions.keys() {
                out.push((src, dst, self.reputation(src, dst)));
            }
        }
        out
    }

    /// Sets `source`'s reputation toward `target` (clamped to bounds).
    ///
    /// Returns `Ok(Some(event))` when the effective reputation changed, or
    /// `Ok(None)` if it stayed effectively unchanged.
    pub fn set_reputation(
        &mut self,
        source: FactionId,
        target: FactionId,
        value: f32,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        self.apply_absolute(source, target, value, None)
    }

    /// Same as [`Self::set_reputation`], attaching a reason label to any emitted event.
    pub fn set_reputation_with_reason(
        &mut self,
        source: FactionId,
        target: FactionId,
        value: f32,
        reason: impl Into<String>,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        self.apply_absolute(source, target, value, Some(reason.into()))
    }

    /// Sets reputation symmetrically for both `(a, b)` and `(b, a)`.
    ///
    /// If `a == b`, applies the update once.
    pub fn set_symmetric_reputation(
        &mut self,
        a: FactionId,
        b: FactionId,
        value: f32,
        reason: Option<&str>,
    ) -> Result<Vec<ReputationChangeEvent>, FactionSystemError> {
        let mut events = Vec::new();
        if let Some(ev) = self.apply_absolute(a, b, value, reason.map(str::to_owned))? {
            events.push(ev);
        }
        if a != b
            && let Some(ev) = self.apply_absolute(b, a, value, reason.map(str::to_owned))?
        {
            events.push(ev);
        }
        Ok(events)
    }

    /// Applies a clamped relative delta to `source`'s reputation toward `target`.
    ///
    /// Returns `Ok(Some(event))` when the effective reputation changed, or
    /// `Ok(None)` when already at a bound or given a zero/`NaN` delta.
    pub fn adjust_reputation(
        &mut self,
        source: FactionId,
        target: FactionId,
        delta: f32,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        self.apply_delta(source, target, delta, None)
    }

    /// Same as [`Self::adjust_reputation`], attaching a reason label to any emitted event.
    pub fn adjust_reputation_with_reason(
        &mut self,
        source: FactionId,
        target: FactionId,
        delta: f32,
        reason: impl Into<String>,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        self.apply_delta(source, target, delta, Some(reason.into()))
    }

    /// Applies a clamped relative delta symmetrically to `(a, b)` and `(b, a)`.
    ///
    /// If `a == b`, applies the delta once.
    pub fn adjust_symmetric_reputation(
        &mut self,
        a: FactionId,
        b: FactionId,
        delta: f32,
        reason: Option<&str>,
    ) -> Result<Vec<ReputationChangeEvent>, FactionSystemError> {
        let mut events = Vec::new();
        if let Some(ev) = self.apply_delta(a, b, delta, reason.map(str::to_owned))? {
            events.push(ev);
        }
        if a != b
            && let Some(ev) = self.apply_delta(b, a, delta, reason.map(str::to_owned))?
        {
            events.push(ev);
        }
        Ok(events)
    }

    /// Moves one directional standing toward the source faction's default by at most
    /// `max_change` points. For a self-relation the destination is its self standing.
    /// Reaching the clamped default clears the override as in [`Self::reset_relation`].
    /// Effective changes carry the same `"reset"` reason. Non-positive or NaN steps
    /// leave the relation untouched. Positive infinity completes the reset immediately.
    pub fn relax_reputation(
        &mut self,
        source: FactionId,
        target: FactionId,
        max_change: f32,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        let current = self.try_reputation(source, target)?;
        if max_change.is_nan() || max_change <= 0.0 {
            return Ok(None);
        }
        let baseline = self.default_reputation(source, target);
        let next = if current < baseline {
            (current + max_change).min(baseline)
        } else {
            (current - max_change).max(baseline)
        };
        if next == baseline {
            return self.reset_relation(source, target);
        }
        self.apply_absolute(source, target, next, Some("reset".to_owned()))
    }

    /// Removes any explicit override for `(source, target)`, reverting to the
    /// faction's default standing. Emits an event if the effective value changed.
    pub fn reset_relation(
        &mut self,
        source: FactionId,
        target: FactionId,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        self.ensure_registered(source)?;
        self.ensure_registered(target)?;
        let previous_value = self.reputation(source, target);
        if let Some(targets) = self.relations.get_mut(&source) {
            targets.remove(&target);
            if targets.is_empty() {
                self.relations.remove(&source);
            }
        }
        let new_value = self.reputation(source, target);
        Ok(self.record_change_if_effective(
            source,
            target,
            previous_value,
            new_value,
            new_value - previous_value,
            false,
            Some("reset".to_owned()),
        ))
    }

    /// Clears all explicit relation overrides across the entire matrix.
    pub fn reset_all_relations(&mut self) {
        self.relations.clear();
    }

    /// Returns a slice of pending change events that have not yet been drained.
    #[must_use]
    pub fn pending_events(&self) -> &[ReputationChangeEvent] {
        &self.event_queue
    }

    /// Returns the number of queued change events.
    #[must_use]
    pub fn pending_event_count(&self) -> usize {
        self.event_queue.len()
    }

    /// Drains and returns all queued [`ReputationChangeEvent`] items in order.
    pub fn drain_events(&mut self) -> Vec<ReputationChangeEvent> {
        std::mem::take(&mut self.event_queue)
    }

    /// Clears all queued change events without returning them.
    pub fn clear_events(&mut self) {
        self.event_queue.clear();
    }

    fn ensure_registered(&self, id: FactionId) -> Result<(), FactionSystemError> {
        if self.factions.contains_key(&id) {
            Ok(())
        } else {
            Err(FactionSystemError::UnknownFaction(id))
        }
    }

    fn apply_absolute(
        &mut self,
        source: FactionId,
        target: FactionId,
        raw_value: f32,
        reason: Option<String>,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        self.ensure_registered(source)?;
        self.ensure_registered(target)?;

        let previous_value = self.reputation(source, target);
        let new_value = self.bounds.clamp(raw_value);
        let clamped = raw_value.is_nan() || (new_value - raw_value).abs() > f32::EPSILON;

        self.relations
            .entry(source)
            .or_default()
            .insert(target, new_value);

        let requested_delta = if raw_value.is_nan() {
            new_value - previous_value
        } else {
            raw_value - previous_value
        };

        Ok(self.record_change_if_effective(
            source,
            target,
            previous_value,
            new_value,
            requested_delta,
            clamped,
            reason,
        ))
    }

    fn apply_delta(
        &mut self,
        source: FactionId,
        target: FactionId,
        delta: f32,
        reason: Option<String>,
    ) -> Result<Option<ReputationChangeEvent>, FactionSystemError> {
        self.ensure_registered(source)?;
        self.ensure_registered(target)?;

        if delta.is_nan() {
            return Ok(None);
        }

        let previous_value = self.reputation(source, target);
        let raw_target = previous_value + delta;
        let new_value = self.bounds.clamp(raw_target);
        let clamped = !raw_target.is_finite() || (new_value - raw_target).abs() > f32::EPSILON;

        self.relations
            .entry(source)
            .or_default()
            .insert(target, new_value);

        Ok(self.record_change_if_effective(
            source,
            target,
            previous_value,
            new_value,
            delta,
            clamped,
            reason,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn record_change_if_effective(
        &mut self,
        source: FactionId,
        target: FactionId,
        previous_value: f32,
        new_value: f32,
        requested_delta: f32,
        clamped: bool,
        reason: Option<String>,
    ) -> Option<ReputationChangeEvent> {
        let applied_delta = new_value - previous_value;
        if applied_delta.abs() <= f32::EPSILON {
            return None;
        }
        let previous_tier = self.thresholds.classify(previous_value);
        let new_tier = self.thresholds.classify(new_value);
        let event = ReputationChangeEvent {
            source,
            target,
            previous_value,
            new_value,
            requested_delta,
            applied_delta,
            previous_tier,
            new_tier,
            tier_changed: previous_tier != new_tier,
            clamped,
            reason,
        };
        self.event_queue.push(event.clone());
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn setup_three_factions() -> (FactionSystem, FactionId, FactionId, FactionId) {
        let mut sys = FactionSystem::new();
        let guild = sys.register_faction_by_name("Merchants Guild");
        let raiders = sys.register_faction_by_name("Ash Raiders");
        let wardens = sys.register_faction_by_name("Iron Wardens");
        (sys, guild, raiders, wardens)
    }

    #[test]
    fn register_and_unregister_factions() {
        let mut sys = FactionSystem::new();
        let a = FactionId::new(10);
        let b = FactionId::new(20);

        sys.register_faction(
            FactionDescriptor::new(a, "Order")
                .with_description("Keepers of peace")
                .with_default_standing(10.0)
                .with_self_standing(90.0),
        )
        .unwrap();
        assert_eq!(
            sys.register_faction(FactionDescriptor::new(a, "Dup")),
            Err(FactionSystemError::DuplicateFaction(a))
        );

        let c = sys.register_faction_by_name("Nomads");
        assert!(c.raw() > a.raw());

        sys.register_faction(FactionDescriptor::new(b, "Bandits"))
            .unwrap();
        assert_eq!(sys.faction_count(), 3);
        assert!(approx_eq(sys.reputation(a, a), 90.0));
        assert!(approx_eq(sys.reputation(a, b), 10.0));

        sys.set_reputation(a, b, -80.0).unwrap();
        sys.set_reputation(b, a, -60.0).unwrap();

        let removed = sys.unregister_faction(b).unwrap();
        assert_eq!(removed.name, "Bandits");
        assert!(!sys.contains(b));
        assert_eq!(sys.faction_count(), 2);
        assert_eq!(
            sys.try_reputation(a, b),
            Err(FactionSystemError::UnknownFaction(b))
        );
    }

    #[test]
    fn disposition_tiers_and_threshold_validation() {
        let thresholds = DispositionThresholds::default();
        assert!(thresholds.is_valid());

        assert_eq!(thresholds.classify(-100.0), DispositionTier::Hated);
        assert_eq!(thresholds.classify(-75.0), DispositionTier::Hated);
        assert_eq!(thresholds.classify(-50.0), DispositionTier::Hostile);
        assert_eq!(thresholds.classify(-25.0), DispositionTier::Hostile);
        assert_eq!(thresholds.classify(-10.0), DispositionTier::Unfriendly);
        assert_eq!(thresholds.classify(-5.0), DispositionTier::Unfriendly);
        assert_eq!(thresholds.classify(0.0), DispositionTier::Neutral);
        assert_eq!(thresholds.classify(24.9), DispositionTier::Neutral);
        assert_eq!(thresholds.classify(25.0), DispositionTier::Friendly);
        assert_eq!(thresholds.classify(50.0), DispositionTier::Honored);
        assert_eq!(thresholds.classify(75.0), DispositionTier::Allied);
        assert_eq!(thresholds.classify(100.0), DispositionTier::Allied);
        assert_eq!(thresholds.classify(f32::NAN), DispositionTier::Neutral);

        let invalid = DispositionThresholds {
            hostile_max: -80.0,
            ..thresholds
        };
        assert!(!invalid.is_valid());
        assert_eq!(
            FactionSystem::with_config(ReputationBounds::default(), invalid),
            Err(FactionSystemError::InvalidThresholds)
        );
    }

    #[test]
    fn asymmetric_hostility_and_ally_queries() {
        let (mut sys, guild, raiders, wardens) = setup_three_factions();

        sys.set_reputation(guild, raiders, -60.0).unwrap();
        sys.set_reputation(raiders, guild, 10.0).unwrap();
        sys.set_symmetric_reputation(guild, wardens, 85.0, Some("pact"))
            .unwrap();

        assert!(sys.is_hostile(guild, raiders));
        assert!(!sys.is_hostile(raiders, guild));
        assert!(!sys.is_mutually_hostile(guild, raiders));
        assert!(sys.can_attack(guild, raiders));
        assert!(!sys.can_attack(guild, guild));

        assert!(sys.is_mutually_allied(guild, wardens));
        assert!(sys.is_friendly(guild, wardens));
        assert!(sys.is_neutral(raiders, guild));

        assert_eq!(sys.hostile_targets_of(guild), vec![raiders]);
        assert_eq!(sys.hostile_factions_to(raiders), vec![guild]);
        assert_eq!(sys.allies_of(guild), vec![wardens]);
        assert_eq!(sys.mutual_allies_of(wardens), vec![guild]);

        sys.set_reputation(raiders, guild, -90.0).unwrap();
        assert!(sys.is_mutually_hostile(guild, raiders));
    }

    #[test]
    fn clamped_deltas_and_event_emission() {
        let (mut sys, guild, raiders, _) = setup_three_factions();

        // Zero and NaN deltas emit nothing.
        assert!(
            sys.adjust_reputation(guild, raiders, 0.0)
                .unwrap()
                .is_none()
        );
        assert!(
            sys.adjust_reputation(guild, raiders, f32::NAN)
                .unwrap()
                .is_none()
        );
        assert_eq!(sys.pending_event_count(), 0);

        // Delta crossing into Allied.
        let ev1 = sys
            .adjust_reputation_with_reason(guild, raiders, 80.0, "truce")
            .unwrap()
            .unwrap();
        assert!(approx_eq(ev1.previous_value, 0.0));
        assert!(approx_eq(ev1.new_value, 80.0));
        assert!(approx_eq(ev1.requested_delta, 80.0));
        assert!(approx_eq(ev1.applied_delta, 80.0));
        assert_eq!(ev1.previous_tier, DispositionTier::Neutral);
        assert_eq!(ev1.new_tier, DispositionTier::Allied);
        assert!(ev1.tier_changed);
        assert!(ev1.became_ally());
        assert!(ev1.is_improvement());
        assert!(!ev1.clamped);
        assert_eq!(ev1.reason.as_deref(), Some("truce"));

        // Delta exceeding upper bound clamps.
        let ev2 = sys
            .adjust_reputation(guild, raiders, 50.0)
            .unwrap()
            .unwrap();
        assert!(approx_eq(ev2.new_value, 100.0));
        assert!(approx_eq(ev2.requested_delta, 50.0));
        assert!(approx_eq(ev2.applied_delta, 20.0));
        assert!(ev2.clamped);
        assert!(!ev2.tier_changed);

        // Already at cap emits no event.
        assert!(
            sys.adjust_reputation(guild, raiders, 10.0)
                .unwrap()
                .is_none()
        );

        // Negative delta swinging to hostile.
        let ev3 = sys
            .adjust_reputation(guild, raiders, -250.0)
            .unwrap()
            .unwrap();
        assert!(approx_eq(ev3.new_value, -100.0));
        assert!(ev3.clamped);
        assert!(ev3.became_hostile());
        assert!(!ev3.is_improvement());

        let drained = sys.drain_events();
        assert_eq!(drained.len(), 3);
        assert_eq!(sys.pending_event_count(), 0);
    }

    #[test]
    fn reset_and_bounds_update() {
        let (mut sys, guild, raiders, _) = setup_three_factions();
        sys.set_reputation(guild, raiders, 90.0).unwrap();
        sys.set_bounds(ReputationBounds::new(-50.0, 50.0));
        assert!(approx_eq(sys.reputation(guild, raiders), 50.0));

        let reset_ev = sys.reset_relation(guild, raiders).unwrap().unwrap();
        assert!(approx_eq(reset_ev.previous_value, 50.0));
        assert!(approx_eq(reset_ev.new_value, 0.0));
        assert_eq!(reset_ev.reason.as_deref(), Some("reset"));

        // Resetting again produces no change event.
        assert!(sys.reset_relation(guild, raiders).unwrap().is_none());
    }

    #[test]
    fn gradual_reset_uses_directional_defaults_and_emits_changes_in_order() {
        let mut sys = FactionSystem::new();
        let a = FactionId::new(1);
        sys.register_faction(
            FactionDescriptor::new(a, "Guild")
                .with_default_standing(140.0)
                .with_self_standing(10.0),
        )
        .unwrap();
        let b = sys.register_faction_by_name("Couriers");
        sys.set_reputation(a, b, -10.0).unwrap();
        sys.set_reputation(a, a, 50.0).unwrap();
        sys.clear_events();

        let first = sys.relax_reputation(a, b, 15.0).unwrap().unwrap();
        assert_eq!((first.previous_value, first.new_value), (-10.0, 5.0));
        assert_eq!(first.new_tier, DispositionTier::Neutral);
        assert!(first.tier_changed);
        assert_eq!(first.reason.as_deref(), Some("reset"));
        assert_eq!(sys.reputation(b, a), 0.0);
        let last = sys.relax_reputation(a, b, 150.0).unwrap().unwrap();
        assert_eq!(last.new_value, 100.0);
        sys.set_bounds(ReputationBounds::new(-100.0, 150.0));
        assert_eq!(sys.reputation(a, b), 140.0);

        assert!(sys.relax_reputation(a, b, 1.0).unwrap().is_none());
        let self_change = sys.relax_reputation(a, a, 5.0).unwrap().unwrap();
        assert_eq!(self_change.new_value, 45.0);
        let self_reset = sys.relax_reputation(a, a, f32::INFINITY).unwrap().unwrap();
        assert_eq!(self_reset.new_value, 10.0);
        assert!(!sys.relations.contains_key(&a));
        assert_eq!(
            sys.drain_events(),
            vec![first, last, self_change, self_reset]
        );
    }

    #[test]
    fn gradual_reset_validates_factions_and_ignores_invalid_steps() {
        let (mut sys, source, target, _) = setup_three_factions();
        sys.set_reputation(source, target, 25.0).unwrap();
        sys.clear_events();
        for step in [0.0, -1.0, f32::NAN] {
            assert!(
                sys.relax_reputation(source, target, step)
                    .unwrap()
                    .is_none()
            );
        }
        let unknown = FactionId::new(99);
        assert_eq!(
            sys.relax_reputation(source, unknown, 0.0),
            Err(FactionSystemError::UnknownFaction(unknown))
        );
        assert_eq!(sys.reputation(source, target), 25.0);
        assert!(sys.pending_events().is_empty());
    }

    #[test]
    fn serde_json_round_trip() {
        let (mut sys, guild, raiders, wardens) = setup_three_factions();
        sys.set_reputation_with_reason(guild, raiders, -45.0, "ambush")
            .unwrap();
        sys.set_symmetric_reputation(guild, wardens, 80.0, Some("alliance"))
            .unwrap();

        let json = serde_json::to_string(&sys).unwrap();
        let restored: FactionSystem = serde_json::from_str(&json).unwrap();

        assert_eq!(restored.faction_count(), 3);
        assert!(approx_eq(restored.reputation(guild, raiders), -45.0));
        assert!(restored.is_hostile(guild, raiders));
        assert!(restored.is_mutually_allied(guild, wardens));
        assert_eq!(restored.pending_event_count(), sys.pending_event_count());
        assert_eq!(restored.standing_matrix().len(), 9);
    }
}
