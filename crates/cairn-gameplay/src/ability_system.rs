//! Lightweight Gameplay Ability System (GAS-lite).
//!
//! Provides hierarchical gameplay tags, resource pools and costs, ability
//! activation lifecycles (`Ready -> Windup -> Active -> Cooldown -> Ready`),
//! tag requirements/blocks, and stackable buff/debuff effects with stat
//! modifiers and periodic resource ticks.
//!
//! All data types are serializable via `serde` and emit pure [`AbilityEvent`]
//! values instead of holding closures, making the component easy to snapshot,
//! replicate, or replay.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A hierarchical, dot-separated gameplay tag (e.g. `"State.Debuff.Stunned"`).
///
/// Matching is segment-aware: a tag `"State.Debuff.Stunned"` matches queries
/// for `"State"`, `"State.Debuff"`, and `"State.Debuff.Stunned"`, but does not
/// match `"Stat"` or `"State.Debuff.Stun"`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GameplayTag(pub String);

impl GameplayTag {
    /// Creates a new gameplay tag.
    pub fn new(tag: impl Into<String>) -> Self {
        Self(tag.into())
    }

    /// Returns the raw tag string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns `true` if `self` matches `query` either exactly or as a child
    /// segment beneath `query`.
    pub fn matches(&self, query: &GameplayTag) -> bool {
        if self.0 == query.0 {
            return true;
        }
        self.0
            .strip_prefix(&query.0)
            .is_some_and(|rest| rest.starts_with('.'))
    }
}

impl From<&str> for GameplayTag {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for GameplayTag {
    fn from(value: String) -> Self {
        Self(value)
    }
}

/// An ordered set of unique [`GameplayTag`] values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagContainer {
    tags: BTreeSet<GameplayTag>,
}

impl TagContainer {
    /// Creates an empty tag container.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a tag container from any iterator of tag-like values.
    pub fn from_tags<I, T>(tags: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<GameplayTag>,
    {
        Self {
            tags: tags.into_iter().map(Into::into).collect(),
        }
    }

    /// Inserts a tag. Returns `true` if the tag was newly inserted.
    pub fn add(&mut self, tag: impl Into<GameplayTag>) -> bool {
        self.tags.insert(tag.into())
    }

    /// Removes an exact tag. Returns `true` if it was present.
    pub fn remove(&mut self, tag: &str) -> bool {
        self.tags.remove(&GameplayTag::new(tag))
    }

    /// Inserts all tags from `other`.
    pub fn extend_from(&mut self, other: &TagContainer) {
        for tag in &other.tags {
            self.tags.insert(tag.clone());
        }
    }

    /// Returns `true` if the exact tag is present.
    pub fn has_exact(&self, tag: &str) -> bool {
        self.tags.contains(&GameplayTag::new(tag))
    }

    /// Returns `true` if any contained tag matches `query` hierarchically.
    pub fn has_matching(&self, query: &GameplayTag) -> bool {
        self.tags.iter().any(|tag| tag.matches(query))
    }

    /// Returns `true` if every tag in `required` is matched by at least one
    /// tag in `self`.
    pub fn has_all(&self, required: &TagContainer) -> bool {
        required.tags.iter().all(|req| self.has_matching(req))
    }

    /// Returns `true` if at least one tag in `other` is matched by `self`.
    pub fn has_any(&self, other: &TagContainer) -> bool {
        other.tags.iter().any(|tag| self.has_matching(tag))
    }

    /// Returns all tags from `required` that are not matched by `self`.
    pub fn missing_tags(&self, required: &TagContainer) -> Vec<String> {
        required
            .tags
            .iter()
            .filter(|req| !self.has_matching(req))
            .map(|req| req.0.clone())
            .collect()
    }

    /// Returns all tags from `blocked` that are matched by `self`.
    pub fn matching_tags(&self, blocked: &TagContainer) -> Vec<String> {
        blocked
            .tags
            .iter()
            .filter(|blk| self.has_matching(blk))
            .map(|blk| blk.0.clone())
            .collect()
    }

    /// Returns `true` if the container holds no tags.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    /// Returns the number of exact tags in the container.
    pub fn len(&self) -> usize {
        self.tags.len()
    }

    /// Iterates over all exact tags in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = &GameplayTag> {
        self.tags.iter()
    }
}

/// A resource pool such as Mana, Stamina, or Energy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourcePool {
    /// Current resource amount, clamped to `[0.0, max]`.
    pub current: f32,
    /// Maximum capacity of the pool.
    pub max: f32,
    /// Passive regeneration per second.
    pub regen_per_sec: f32,
}

impl ResourcePool {
    /// Creates a full resource pool with the given maximum and regen rate.
    pub fn new(max: f32, regen_per_sec: f32) -> Self {
        let max = max.max(0.0);
        Self {
            current: max,
            max,
            regen_per_sec,
        }
    }

    /// Creates a resource pool with an explicit initial value.
    pub fn with_current(current: f32, max: f32, regen_per_sec: f32) -> Self {
        let max = max.max(0.0);
        Self {
            current: current.clamp(0.0, max),
            max,
            regen_per_sec,
        }
    }

    /// Returns `true` if the pool can cover `cost`.
    pub fn can_afford(&self, cost: f32) -> bool {
        self.current + f32::EPSILON >= cost.max(0.0)
    }

    /// Attempts to spend `cost`, returning `false` without mutating if funds
    /// are insufficient.
    pub fn spend(&mut self, cost: f32) -> bool {
        let cost = cost.max(0.0);
        if !self.can_afford(cost) {
            return false;
        }
        self.current = (self.current - cost).clamp(0.0, self.max);
        true
    }

    /// Restores or drains the pool by a signed `delta`, clamped to `[0.0, max]`.
    pub fn apply_delta(&mut self, delta: f32) {
        self.current = (self.current + delta).clamp(0.0, self.max);
    }

    /// Advances passive regeneration by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if dt > 0.0 && self.regen_per_sec != 0.0 {
            self.apply_delta(self.regen_per_sec * dt);
        }
    }
}

/// A resource cost required to activate an ability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceCost {
    /// Name of the resource pool (e.g. `"mana"`, `"stamina"`).
    pub resource: String,
    /// Non-negative amount deducted when the ability activates.
    pub amount: f32,
}

impl ResourceCost {
    /// Creates a new resource cost.
    pub fn new(resource: impl Into<String>, amount: f32) -> Self {
        Self {
            resource: resource.into(),
            amount: amount.max(0.0),
        }
    }
}

/// A signed resource change applied periodically by an active effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceDelta {
    /// Name of the target resource pool.
    pub resource: String,
    /// Positive to restore, negative to drain (per stack).
    pub amount: f32,
}

impl ResourceDelta {
    /// Creates a new signed resource delta.
    pub fn new(resource: impl Into<String>, amount: f32) -> Self {
        Self {
            resource: resource.into(),
            amount,
        }
    }
}

/// Operation used by a [`StatModifier`] when evaluating a stat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModifierOp {
    /// Adds `value * stacks` to the stat.
    Add,
    /// Multiplies the stat by `value.powi(stacks as i32)`.
    Multiply,
    /// Overrides the stat with `value` (last override wins).
    Override,
}

/// A modifier contributed by an active [`GameplayEffectDef`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatModifier {
    /// Name of the stat to modify (e.g. `"attack_power"`, `"move_speed"`).
    pub stat: String,
    /// How the modifier combines with the base value and other modifiers.
    pub op: ModifierOp,
    /// Numeric value per stack.
    pub value: f32,
}

impl StatModifier {
    /// Creates a new stat modifier.
    pub fn new(stat: impl Into<String>, op: ModifierOp, value: f32) -> Self {
        Self {
            stat: stat.into(),
            op,
            value,
        }
    }
}

/// Defines how re-applying an effect with the same `id` behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StackPolicy {
    /// Replaces the existing instance with 1 stack and refreshes its duration.
    Replace,
    /// Increments stacks up to `max_stacks` and refreshes the duration.
    RefreshDuration,
    /// Adds a separate effect instance, up to `max_stacks` total instances.
    Independent,
    /// Leaves the existing effect untouched if one is already active.
    IgnoreIfPresent,
}

/// Blueprint for a buff, debuff, or periodic status effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameplayEffectDef {
    /// Unique identifier for this effect type.
    pub id: String,
    /// Human-readable name.
    pub display_name: String,
    /// Duration in seconds, or `None` for permanent effects.
    pub duration: Option<f32>,
    /// Maximum stack count (clamped to at least 1).
    pub max_stacks: u32,
    /// Policy used when the same effect ID is applied again.
    pub stack_policy: StackPolicy,
    /// Tags granted to the owner while this effect is active.
    pub granted_tags: TagContainer,
    /// Stat modifiers contributed by this effect.
    pub modifiers: Vec<StatModifier>,
    /// Optional interval (in seconds) between periodic ticks.
    pub tick_interval: Option<f32>,
    /// Resource deltas applied on each periodic tick (scaled by `stacks`).
    pub periodic_resource_deltas: Vec<ResourceDelta>,
}

impl GameplayEffectDef {
    /// Creates a minimal effect definition with sensible defaults.
    pub fn new(
        id: impl Into<String>,
        display_name: impl Into<String>,
        duration: Option<f32>,
    ) -> Self {
        Self {
            id: id.into(),
            display_name: display_name.into(),
            duration: duration.map(|d| d.max(0.0)),
            max_stacks: 1,
            stack_policy: StackPolicy::RefreshDuration,
            granted_tags: TagContainer::new(),
            modifiers: Vec::new(),
            tick_interval: None,
            periodic_resource_deltas: Vec::new(),
        }
    }
}

/// Runtime state of an applied effect instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveEffect {
    /// Effect definition.
    pub def: GameplayEffectDef,
    /// Current stack count (always `>= 1`).
    pub stacks: u32,
    /// Remaining duration in seconds, or `None` if permanent.
    pub remaining: Option<f32>,
    /// Countdown until the next periodic tick.
    pub tick_timer: f32,
    /// Optional identifier for the caster or source.
    pub source: Option<String>,
}

/// Current activation lifecycle state of an ability instance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ActivationState {
    /// Available to attempt activation.
    Ready,
    /// Casting / telegraphing before the active phase starts.
    Windup {
        /// Remaining windup time in seconds.
        remaining: f32,
    },
    /// Actively executing.
    Active {
        /// Remaining active duration in seconds.
        remaining: f32,
    },
    /// Cooling down before returning to `Ready`.
    Cooldown {
        /// Remaining cooldown time in seconds.
        remaining: f32,
    },
}

impl ActivationState {
    /// Returns `true` if the ability is ready to be activated.
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    /// Returns `true` if the ability is in windup or active execution.
    pub fn is_in_progress(&self) -> bool {
        matches!(self, Self::Windup { .. } | Self::Active { .. })
    }

    /// Returns `true` if the ability is currently on cooldown.
    pub fn is_on_cooldown(&self) -> bool {
        matches!(self, Self::Cooldown { .. })
    }

    /// Returns the remaining duration of the current phase, if timed.
    pub fn remaining_time(&self) -> f32 {
        match *self {
            Self::Ready => 0.0,
            Self::Windup { remaining }
            | Self::Active { remaining }
            | Self::Cooldown { remaining } => remaining,
        }
    }
}

/// Blueprint for a gameplay ability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbilityDef {
    /// Unique ability identifier.
    pub id: String,
    /// Human-readable name.
    pub display_name: String,
    /// Resource costs deducted when activation starts.
    pub costs: Vec<ResourceCost>,
    /// Windup (cast) duration in seconds before entering `Active`.
    pub windup: f32,
    /// Active execution duration in seconds before entering `Cooldown`.
    pub active_duration: f32,
    /// Cooldown duration in seconds before returning to `Ready`.
    pub cooldown: f32,
    /// Tags the owner must possess (hierarchically) to activate.
    pub required_tags: TagContainer,
    /// Tags that prevent activation when possessed by the owner.
    pub blocked_tags: TagContainer,
    /// Tags granted to the owner while the ability is in `Windup` or `Active`.
    pub grants_tags_while_active: TagContainer,
    /// If `true`, gaining any tag in `blocked_tags` cancels windup/active.
    pub cancel_on_blocked_tag: bool,
    /// Effects automatically applied to the owner when the ability commits
    /// (immediately if `windup == 0.0`, otherwise when windup completes).
    pub on_activate_effects: Vec<GameplayEffectDef>,
    /// Tags granted only during cooldown. Other abilities can block on a shared
    /// tag such as `"Cooldown.Movement"` to share a recovery period.
    #[serde(default)]
    pub grants_tags_while_on_cooldown: TagContainer,
}

impl AbilityDef {
    /// Creates an ability definition with zero durations and no costs or tags.
    pub fn new(id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            display_name: display_name.into(),
            costs: Vec::new(),
            windup: 0.0,
            active_duration: 0.0,
            cooldown: 0.0,
            required_tags: TagContainer::new(),
            blocked_tags: TagContainer::new(),
            grants_tags_while_active: TagContainer::new(),
            cancel_on_blocked_tag: false,
            on_activate_effects: Vec::new(),
            grants_tags_while_on_cooldown: TagContainer::new(),
        }
    }
}

/// Runtime instance of a granted ability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbilityInstance {
    /// Static blueprint for this ability.
    pub def: AbilityDef,
    /// Current lifecycle state.
    pub state: ActivationState,
    /// Ability rank/level.
    pub level: u32,
    /// Total number of times this ability has been activated.
    pub activation_count: u64,
}

/// Reason an ability could not be activated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ActivationError {
    /// The ability ID has not been granted to this component.
    NotFound(String),
    /// The ability is already in windup or active.
    AlreadyActive,
    /// The ability is still cooling down.
    OnCooldown {
        /// Remaining cooldown in seconds.
        remaining: f32,
    },
    /// A required resource pool is missing.
    MissingResourcePool(String),
    /// The owner lacks enough of a required resource.
    InsufficientResource {
        /// Name of the resource.
        resource: String,
        /// Amount required.
        required: f32,
        /// Amount currently available.
        available: f32,
    },
    /// One or more required tags are missing.
    MissingRequiredTags(Vec<String>),
    /// One or more blocking tags are present.
    BlockedByTags(Vec<String>),
}

/// Event emitted by [`AbilitySystemComponent`] during state transitions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AbilityEvent {
    /// An ability entered its windup phase.
    AbilityWindupStarted {
        /// Ability identifier.
        ability_id: String,
    },
    /// An ability committed and entered its active phase (or instant cast).
    AbilityActivated {
        /// Ability identifier.
        ability_id: String,
    },
    /// An ability finished its active phase.
    AbilityEnded {
        /// Ability identifier.
        ability_id: String,
    },
    /// An in-progress ability was cancelled.
    AbilityCancelled {
        /// Ability identifier.
        ability_id: String,
        /// Human-readable cancellation reason.
        reason: String,
    },
    /// An ability finished cooling down and is `Ready` again.
    CooldownFinished {
        /// Ability identifier.
        ability_id: String,
    },
    /// A new effect instance was applied.
    EffectApplied {
        /// Effect identifier.
        effect_id: String,
        /// Initial stack count.
        stacks: u32,
    },
    /// An existing effect had its stack count or duration updated.
    EffectStacked {
        /// Effect identifier.
        effect_id: String,
        /// Updated stack count.
        stacks: u32,
    },
    /// An effect expired and was removed.
    EffectExpired {
        /// Effect identifier.
        effect_id: String,
    },
    /// An effect triggered its periodic tick.
    EffectTicked {
        /// Effect identifier.
        effect_id: String,
        /// Current stack count when ticked.
        stacks: u32,
    },
}

/// Gameplay Ability System component attached to an entity/actor.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AbilitySystemComponent {
    tags: TagContainer,
    resources: BTreeMap<String, ResourcePool>,
    abilities: BTreeMap<String, AbilityInstance>,
    effects: Vec<ActiveEffect>,
}

impl AbilitySystemComponent {
    /// Creates an empty ability system component.
    pub fn new() -> Self {
        Self::default()
    }

    // --- Tags ---

    /// Adds an innate gameplay tag.
    pub fn add_tag(&mut self, tag: impl Into<GameplayTag>) -> bool {
        self.tags.add(tag)
    }

    /// Removes an exact innate gameplay tag.
    pub fn remove_tag(&mut self, tag: &str) -> bool {
        self.tags.remove(tag)
    }

    /// Returns innate tags, tags granted by the current ability phases, and
    /// tags granted by active effects.
    pub fn effective_tags(&self) -> TagContainer {
        let mut combined = self.tags.clone();
        for instance in self.abilities.values() {
            match instance.state {
                ActivationState::Windup { .. } | ActivationState::Active { .. } => {
                    combined.extend_from(&instance.def.grants_tags_while_active);
                }
                ActivationState::Cooldown { .. } => {
                    combined.extend_from(&instance.def.grants_tags_while_on_cooldown);
                }
                ActivationState::Ready => {}
            }
        }
        for effect in &self.effects {
            combined.extend_from(&effect.def.granted_tags);
        }
        combined
    }

    /// Returns `true` if any effective tag matches `query` hierarchically.
    pub fn has_tag(&self, query: &str) -> bool {
        self.effective_tags().has_matching(&GameplayTag::new(query))
    }

    // --- Resources ---

    /// Inserts or replaces a named resource pool.
    pub fn set_resource(&mut self, name: impl Into<String>, pool: ResourcePool) {
        self.resources.insert(name.into(), pool);
    }

    /// Returns a reference to a named resource pool.
    pub fn resource(&self, name: &str) -> Option<&ResourcePool> {
        self.resources.get(name)
    }

    /// Returns a mutable reference to a named resource pool.
    pub fn resource_mut(&mut self, name: &str) -> Option<&mut ResourcePool> {
        self.resources.get_mut(name)
    }

    /// Applies a signed delta to a named resource pool if it exists.
    pub fn modify_resource(&mut self, name: &str, delta: f32) -> bool {
        if let Some(pool) = self.resources.get_mut(name) {
            pool.apply_delta(delta);
            true
        } else {
            false
        }
    }

    // --- Abilities ---

    /// Grants an ability to this component starting in [`ActivationState::Ready`].
    pub fn grant_ability(&mut self, def: AbilityDef, level: u32) {
        let id = def.id.clone();
        self.abilities.insert(
            id,
            AbilityInstance {
                def,
                state: ActivationState::Ready,
                level: level.max(1),
                activation_count: 0,
            },
        );
    }

    /// Removes a granted ability by ID. Returns the removed instance if present.
    pub fn remove_ability(&mut self, id: &str) -> Option<AbilityInstance> {
        self.abilities.remove(id)
    }

    /// Returns a reference to a granted ability instance.
    pub fn ability(&self, id: &str) -> Option<&AbilityInstance> {
        self.abilities.get(id)
    }

    /// Checks whether the given ability can currently be activated without
    /// mutating state.
    pub fn can_activate(&self, id: &str) -> Result<(), ActivationError> {
        let instance = self
            .abilities
            .get(id)
            .ok_or_else(|| ActivationError::NotFound(id.to_string()))?;

        match instance.state {
            ActivationState::Ready => {}
            ActivationState::Windup { .. } | ActivationState::Active { .. } => {
                return Err(ActivationError::AlreadyActive);
            }
            ActivationState::Cooldown { remaining } => {
                return Err(ActivationError::OnCooldown { remaining });
            }
        }

        let effective = self.effective_tags();
        let blocked = effective.matching_tags(&instance.def.blocked_tags);
        if !blocked.is_empty() {
            return Err(ActivationError::BlockedByTags(blocked));
        }

        let missing = effective.missing_tags(&instance.def.required_tags);
        if !missing.is_empty() {
            return Err(ActivationError::MissingRequiredTags(missing));
        }

        for cost in &instance.def.costs {
            let pool = self
                .resources
                .get(&cost.resource)
                .ok_or_else(|| ActivationError::MissingResourcePool(cost.resource.clone()))?;
            if !pool.can_afford(cost.amount) {
                return Err(ActivationError::InsufficientResource {
                    resource: cost.resource.clone(),
                    required: cost.amount,
                    available: pool.current,
                });
            }
        }

        Ok(())
    }

    /// Validates requirements, deducts costs, and starts the ability lifecycle.
    pub fn try_activate(&mut self, id: &str) -> Result<Vec<AbilityEvent>, ActivationError> {
        self.can_activate(id)?;

        let (costs, windup, active_duration, cooldown, on_activate_effects) = {
            let instance = self
                .abilities
                .get(id)
                .ok_or_else(|| ActivationError::NotFound(id.to_string()))?;
            (
                instance.def.costs.clone(),
                instance.def.windup.max(0.0),
                instance.def.active_duration.max(0.0),
                instance.def.cooldown.max(0.0),
                instance.def.on_activate_effects.clone(),
            )
        };

        for cost in &costs {
            if let Some(pool) = self.resources.get_mut(&cost.resource) {
                pool.spend(cost.amount);
            }
        }

        let mut events = Vec::new();
        let commit_now = windup <= 0.0;

        if let Some(instance) = self.abilities.get_mut(id) {
            if !commit_now {
                instance.state = ActivationState::Windup { remaining: windup };
                events.push(AbilityEvent::AbilityWindupStarted {
                    ability_id: id.to_string(),
                });
                return Ok(events);
            }

            instance.activation_count += 1;
            events.push(AbilityEvent::AbilityActivated {
                ability_id: id.to_string(),
            });

            if active_duration > 0.0 {
                instance.state = ActivationState::Active {
                    remaining: active_duration,
                };
            } else {
                events.push(AbilityEvent::AbilityEnded {
                    ability_id: id.to_string(),
                });
                if cooldown > 0.0 {
                    instance.state = ActivationState::Cooldown {
                        remaining: cooldown,
                    };
                } else {
                    instance.state = ActivationState::Ready;
                }
            }
        }

        for effect_def in on_activate_effects {
            events.extend(self.apply_effect(effect_def, Some(id.to_string())));
        }

        Ok(events)
    }

    /// Cancels an in-progress ability (`Windup` or `Active`), transitioning it
    /// to `Cooldown` (if configured) or `Ready`.
    pub fn cancel_ability(&mut self, id: &str, reason: impl Into<String>) -> Option<AbilityEvent> {
        let instance = self.abilities.get_mut(id)?;
        if !instance.state.is_in_progress() {
            return None;
        }
        let cooldown = instance.def.cooldown.max(0.0);
        instance.state = if cooldown > 0.0 {
            ActivationState::Cooldown {
                remaining: cooldown,
            }
        } else {
            ActivationState::Ready
        };
        Some(AbilityEvent::AbilityCancelled {
            ability_id: id.to_string(),
            reason: reason.into(),
        })
    }

    /// Resets an ability on cooldown directly back to [`ActivationState::Ready`].
    pub fn reset_cooldown(&mut self, id: &str) -> bool {
        if let Some(instance) = self.abilities.get_mut(id)
            && instance.state.is_on_cooldown()
        {
            instance.state = ActivationState::Ready;
            return true;
        }
        false
    }

    // --- Effects ---

    /// Applies a gameplay effect according to its [`StackPolicy`].
    pub fn apply_effect(
        &mut self,
        mut def: GameplayEffectDef,
        source: Option<String>,
    ) -> Vec<AbilityEvent> {
        def.max_stacks = def.max_stacks.max(1);
        def.duration = def.duration.map(|d| d.max(0.0));
        let mut events = Vec::new();

        match def.stack_policy {
            StackPolicy::Replace => {
                if let Some(existing) = self.effects.iter_mut().find(|e| e.def.id == def.id) {
                    existing.stacks = 1;
                    existing.remaining = def.duration;
                    existing.tick_timer = def.tick_interval.unwrap_or(0.0).max(0.0);
                    existing.source = source;
                    existing.def = def;
                    events.push(AbilityEvent::EffectStacked {
                        effect_id: existing.def.id.clone(),
                        stacks: existing.stacks,
                    });
                    return events;
                }
            }
            StackPolicy::RefreshDuration => {
                if let Some(existing) = self.effects.iter_mut().find(|e| e.def.id == def.id) {
                    existing.stacks = (existing.stacks + 1).min(def.max_stacks);
                    existing.remaining = def.duration;
                    if source.is_some() {
                        existing.source = source;
                    }
                    events.push(AbilityEvent::EffectStacked {
                        effect_id: existing.def.id.clone(),
                        stacks: existing.stacks,
                    });
                    return events;
                }
            }
            StackPolicy::IgnoreIfPresent => {
                if self.effects.iter().any(|e| e.def.id == def.id) {
                    return events;
                }
            }
            StackPolicy::Independent => {
                let count = self.effects.iter().filter(|e| e.def.id == def.id).count() as u32;
                if count >= def.max_stacks {
                    return events;
                }
            }
        }

        let effect_id = def.id.clone();
        let remaining = def.duration;
        let tick_timer = def.tick_interval.unwrap_or(0.0).max(0.0);
        self.effects.push(ActiveEffect {
            def,
            stacks: 1,
            remaining,
            tick_timer,
            source,
        });
        events.push(AbilityEvent::EffectApplied {
            effect_id,
            stacks: 1,
        });
        events
    }

    /// Removes all active effect instances with the given ID. Returns how many
    /// instances were removed.
    pub fn remove_effect(&mut self, id: &str) -> usize {
        let before = self.effects.len();
        self.effects.retain(|e| e.def.id != id);
        before - self.effects.len()
    }

    /// Removes all active effects that grant a tag matching `tag_query`.
    /// Returns how many instances were removed.
    pub fn purge_effects_by_tag(&mut self, tag_query: &str) -> usize {
        let query = GameplayTag::new(tag_query);
        let before = self.effects.len();
        self.effects
            .retain(|e| !e.def.granted_tags.has_matching(&query));
        before - self.effects.len()
    }

    /// Returns a slice of all currently active effects.
    pub fn active_effects(&self) -> &[ActiveEffect] {
        &self.effects
    }

    /// Returns the total stack count across all active instances of `id`.
    pub fn effect_stacks(&self, id: &str) -> u32 {
        self.effects
            .iter()
            .filter(|e| e.def.id == id)
            .map(|e| e.stacks)
            .sum()
    }

    /// Returns `true` if at least one instance of effect `id` is active.
    pub fn has_effect(&self, id: &str) -> bool {
        self.effects.iter().any(|e| e.def.id == id)
    }

    /// Evaluates a stat by applying all active effect modifiers matching `stat`:
    /// first `Add` (`+ value * stacks`), then `Multiply` (`* value.powi(stacks)`),
    /// and finally `Override` (last override wins).
    pub fn evaluate_stat(&self, stat: &str, base: f32) -> f32 {
        let mut add = 0.0_f32;
        let mut mul = 1.0_f32;
        let mut override_val: Option<f32> = None;

        for effect in &self.effects {
            for modifier in &effect.def.modifiers {
                if modifier.stat != stat {
                    continue;
                }
                match modifier.op {
                    ModifierOp::Add => add += modifier.value * effect.stacks as f32,
                    ModifierOp::Multiply => mul *= modifier.value.powi(effect.stacks as i32),
                    ModifierOp::Override => override_val = Some(modifier.value),
                }
            }
        }

        override_val.unwrap_or((base + add) * mul)
    }

    // --- Simulation ---

    /// Advances resources, ability lifecycles, and active effects by `dt`
    /// seconds, returning all emitted [`AbilityEvent`] values in order.
    pub fn tick(&mut self, dt: f32) -> Vec<AbilityEvent> {
        if dt <= 0.0 || !dt.is_finite() {
            return Vec::new();
        }

        let mut events = Vec::new();

        // 1. Regenerate resources.
        for pool in self.resources.values_mut() {
            pool.tick(dt);
        }

        // 2. Cancel in-progress abilities that gained a blocking tag.
        let effective = self.effective_tags();
        let to_cancel: Vec<String> = self
            .abilities
            .iter()
            .filter(|(_, inst)| {
                inst.def.cancel_on_blocked_tag
                    && inst.state.is_in_progress()
                    && effective.has_any(&inst.def.blocked_tags)
            })
            .map(|(id, _)| id.clone())
            .collect();

        for id in to_cancel {
            if let Some(evt) = self.cancel_ability(&id, "blocked_tag") {
                events.push(evt);
            }
        }

        // 3. Advance ability state machines.
        let mut pending_effects: Vec<(GameplayEffectDef, String)> = Vec::new();
        for (id, instance) in &mut self.abilities {
            match instance.state {
                ActivationState::Ready => {}
                ActivationState::Windup { remaining } => {
                    let next = remaining - dt;
                    if next <= 0.0 {
                        instance.activation_count += 1;
                        events.push(AbilityEvent::AbilityActivated {
                            ability_id: id.clone(),
                        });
                        for effect_def in &instance.def.on_activate_effects {
                            pending_effects.push((effect_def.clone(), id.clone()));
                        }

                        let active_duration = instance.def.active_duration.max(0.0);
                        let cooldown = instance.def.cooldown.max(0.0);
                        if active_duration > 0.0 {
                            instance.state = ActivationState::Active {
                                remaining: (active_duration + next).max(0.0),
                            };
                        } else {
                            events.push(AbilityEvent::AbilityEnded {
                                ability_id: id.clone(),
                            });
                            instance.state = if cooldown > 0.0 {
                                ActivationState::Cooldown {
                                    remaining: cooldown,
                                }
                            } else {
                                ActivationState::Ready
                            };
                        }
                    } else {
                        instance.state = ActivationState::Windup { remaining: next };
                    }
                }
                ActivationState::Active { remaining } => {
                    let next = remaining - dt;
                    if next <= 0.0 {
                        events.push(AbilityEvent::AbilityEnded {
                            ability_id: id.clone(),
                        });
                        let cooldown = instance.def.cooldown.max(0.0);
                        instance.state = if cooldown > 0.0 {
                            ActivationState::Cooldown {
                                remaining: cooldown,
                            }
                        } else {
                            ActivationState::Ready
                        };
                    } else {
                        instance.state = ActivationState::Active { remaining: next };
                    }
                }
                ActivationState::Cooldown { remaining } => {
                    let next = remaining - dt;
                    if next <= 0.0 {
                        instance.state = ActivationState::Ready;
                        events.push(AbilityEvent::CooldownFinished {
                            ability_id: id.clone(),
                        });
                    } else {
                        instance.state = ActivationState::Cooldown { remaining: next };
                    }
                }
            }
        }

        for (effect_def, source_id) in pending_effects {
            events.extend(self.apply_effect(effect_def, Some(source_id)));
        }

        // 4. Advance active effects (periodic ticks and expiration).
        let mut resource_deltas: Vec<(String, f32)> = Vec::new();
        let mut expired_indices = Vec::new();

        for (idx, effect) in self.effects.iter_mut().enumerate() {
            if let Some(interval) = effect.def.tick_interval
                && interval > 0.0
            {
                effect.tick_timer -= dt;
                while effect.tick_timer <= 0.0 {
                    effect.tick_timer += interval;
                    for delta in &effect.def.periodic_resource_deltas {
                        resource_deltas
                            .push((delta.resource.clone(), delta.amount * effect.stacks as f32));
                    }
                    events.push(AbilityEvent::EffectTicked {
                        effect_id: effect.def.id.clone(),
                        stacks: effect.stacks,
                    });
                }
            }

            if let Some(remaining) = &mut effect.remaining {
                *remaining -= dt;
                if *remaining <= 0.0 {
                    expired_indices.push(idx);
                }
            }
        }

        for (resource, delta) in resource_deltas {
            self.modify_resource(&resource, delta);
        }

        for idx in expired_indices.into_iter().rev() {
            let removed = self.effects.remove(idx);
            events.push(AbilityEvent::EffectExpired {
                effect_id: removed.def.id,
            });
        }

        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn hierarchical_tag_matching() {
        let mut tags = TagContainer::new();
        tags.add("State.Debuff.Stunned");

        assert!(tags.has_matching(&GameplayTag::new("State")));
        assert!(tags.has_matching(&GameplayTag::new("State.Debuff")));
        assert!(tags.has_matching(&GameplayTag::new("State.Debuff.Stunned")));
        assert!(!tags.has_matching(&GameplayTag::new("Stat")));
        assert!(!tags.has_matching(&GameplayTag::new("State.Debuff.Stun")));
    }

    #[test]
    fn activation_checks_costs_and_tags() {
        let mut asc = AbilitySystemComponent::new();
        asc.set_resource("mana", ResourcePool::with_current(15.0, 100.0, 5.0));

        let mut fireball = AbilityDef::new("fireball", "Fireball");
        fireball.costs.push(ResourceCost::new("mana", 25.0));
        fireball.cooldown = 3.0;
        fireball.required_tags = TagContainer::from_tags(["State.Weapon.Staff"]);
        fireball.blocked_tags = TagContainer::from_tags(["State.Debuff.Silenced"]);
        asc.grant_ability(fireball, 1);

        // Missing required tag first.
        assert_eq!(
            asc.try_activate("fireball"),
            Err(ActivationError::MissingRequiredTags(vec![
                "State.Weapon.Staff".to_string()
            ]))
        );

        // Add required tag, then block with silenced.
        asc.add_tag("State.Weapon.Staff");
        asc.add_tag("State.Debuff.Silenced");
        assert_eq!(
            asc.try_activate("fireball"),
            Err(ActivationError::BlockedByTags(vec![
                "State.Debuff.Silenced".to_string()
            ]))
        );

        // Unsilence -> insufficient mana.
        asc.remove_tag("State.Debuff.Silenced");
        assert_eq!(
            asc.try_activate("fireball"),
            Err(ActivationError::InsufficientResource {
                resource: "mana".to_string(),
                required: 25.0,
                available: 15.0,
            })
        );

        // Regen 2s (+10 mana = 25 mana) -> activates and enters cooldown.
        asc.tick(2.0);
        let events = asc.try_activate("fireball").expect("should activate");
        assert!(events.contains(&AbilityEvent::AbilityActivated {
            ability_id: "fireball".to_string()
        }));
        assert_approx(asc.resource("mana").expect("mana").current, 0.0);
        assert!(
            asc.ability("fireball")
                .expect("ability")
                .state
                .is_on_cooldown()
        );

        // Cannot re-activate while on cooldown.
        assert!(matches!(
            asc.try_activate("fireball"),
            Err(ActivationError::OnCooldown { .. })
        ));

        // Cooldown completes after 3s.
        let cd_events = asc.tick(3.0);
        assert!(cd_events.contains(&AbilityEvent::CooldownFinished {
            ability_id: "fireball".to_string()
        }));
        assert!(asc.ability("fireball").expect("ability").state.is_ready());
    }

    #[test]
    fn windup_active_cooldown_and_granted_tags() {
        let mut asc = AbilitySystemComponent::new();
        let mut slam = AbilityDef::new("slam", "Power Slam");
        slam.windup = 0.5;
        slam.active_duration = 0.4;
        slam.cooldown = 2.0;
        slam.grants_tags_while_active = TagContainer::from_tags(["State.Action.Casting"]);
        slam.blocked_tags = TagContainer::from_tags(["State.Debuff.Stunned"]);
        slam.cancel_on_blocked_tag = true;

        let mut buff = GameplayEffectDef::new("enrage", "Enrage", Some(5.0));
        buff.modifiers
            .push(StatModifier::new("damage", ModifierOp::Multiply, 1.25));
        slam.on_activate_effects.push(buff);
        asc.grant_ability(slam, 1);

        let start = asc.try_activate("slam").expect("windup starts");
        assert_eq!(
            start,
            vec![AbilityEvent::AbilityWindupStarted {
                ability_id: "slam".to_string()
            }]
        );
        assert!(asc.has_tag("State.Action.Casting"));
        assert!(!asc.has_effect("enrage"));

        // Finish windup -> commits ability and applies buff.
        let commit = asc.tick(0.6);
        assert!(commit.contains(&AbilityEvent::AbilityActivated {
            ability_id: "slam".to_string()
        }));
        assert!(asc.has_effect("enrage"));
        assert!(asc.has_tag("State.Action.Casting"));

        // Applying stun cancels active phase and removes granted tag.
        asc.add_tag("State.Debuff.Stunned");
        let cancel_events = asc.tick(0.1);
        assert!(cancel_events.contains(&AbilityEvent::AbilityCancelled {
            ability_id: "slam".to_string(),
            reason: "blocked_tag".to_string(),
        }));
        assert!(!asc.has_tag("State.Action.Casting"));
        assert!(asc.ability("slam").expect("slam").state.is_on_cooldown());
    }

    #[test]
    fn movement_cooldown_blocks_related_abilities_until_the_last_source_ends() {
        let mut asc = AbilitySystemComponent::new();
        let tag = "Cooldown.Movement";
        let mut sprint = AbilityDef::new("sprint", "Sprint");
        sprint.active_duration = 1.0;
        sprint.cooldown = 2.0;
        sprint.grants_tags_while_on_cooldown = TagContainer::from_tags([tag]);
        let mut glide = AbilityDef::new("glide", "Glide");
        glide.cooldown = 3.0;
        glide.grants_tags_while_on_cooldown = TagContainer::from_tags([tag]);
        let mut jump = AbilityDef::new("jump", "Jump");
        jump.blocked_tags = TagContainer::from_tags(["Cooldown"]);
        jump.costs.push(ResourceCost::new("stamina", 5.0));
        asc.set_resource("stamina", ResourcePool::new(10.0, 0.0));
        for def in [sprint, glide, jump] {
            asc.grant_ability(def, 1);
        }

        asc.try_activate("sprint").unwrap();
        assert!(asc.can_activate("jump").is_ok());
        asc.tick(1.0);
        asc.try_activate("glide").unwrap();
        assert!(asc.reset_cooldown("glide"));
        assert_eq!(
            asc.try_activate("jump"),
            Err(ActivationError::BlockedByTags(vec!["Cooldown".to_string()]))
        );
        assert_eq!(asc.resource("stamina").unwrap().current, 10.0);
        asc.tick(2.0);
        asc.try_activate("jump").unwrap();
        assert_eq!(asc.resource("stamina").unwrap().current, 5.0);
    }

    #[test]
    fn older_ability_definitions_default_to_empty_cooldown_tags() {
        let mut saved = serde_json::to_value(AbilityDef::new("vault", "Vault")).unwrap();
        saved
            .as_object_mut()
            .unwrap()
            .remove("grants_tags_while_on_cooldown");
        let def: AbilityDef = serde_json::from_value(saved).unwrap();
        assert!(def.grants_tags_while_on_cooldown.is_empty());
    }

    #[test]
    fn effect_stack_policies_and_stat_evaluation() {
        let mut asc = AbilitySystemComponent::new();

        let mut might = GameplayEffectDef::new("might", "Might", Some(4.0));
        might.max_stacks = 3;
        might.stack_policy = StackPolicy::RefreshDuration;
        might
            .modifiers
            .push(StatModifier::new("attack", ModifierOp::Add, 5.0));
        might
            .modifiers
            .push(StatModifier::new("attack", ModifierOp::Multiply, 1.1));

        // Stack up to 4 times; should cap at 3.
        for _ in 0..4 {
            asc.apply_effect(might.clone(), None);
        }
        assert_eq!(asc.effect_stacks("might"), 3);
        // (10 + 15) * 1.1^3 = 25 * 1.331 = 33.275
        assert_approx(asc.evaluate_stat("attack", 10.0), 33.275);

        // Override modifier takes precedence over add/multiply.
        let mut weaken = GameplayEffectDef::new("weaken", "Weaken", Some(2.0));
        weaken
            .modifiers
            .push(StatModifier::new("attack", ModifierOp::Override, 1.0));
        asc.apply_effect(weaken, None);
        assert_approx(asc.evaluate_stat("attack", 10.0), 1.0);

        // After weaken expires, might still has 2s left (since it was refreshed).
        let events = asc.tick(2.0);
        assert!(events.contains(&AbilityEvent::EffectExpired {
            effect_id: "weaken".to_string()
        }));
        assert_approx(asc.evaluate_stat("attack", 10.0), 33.275);

        // After another 2s, might expires.
        let events = asc.tick(2.0);
        assert!(events.contains(&AbilityEvent::EffectExpired {
            effect_id: "might".to_string()
        }));
        assert_approx(asc.evaluate_stat("attack", 10.0), 10.0);
    }

    #[test]
    fn independent_and_replace_and_ignore_policies() {
        let mut asc = AbilitySystemComponent::new();

        let mut bleed = GameplayEffectDef::new("bleed", "Bleed", Some(3.0));
        bleed.max_stacks = 2;
        bleed.stack_policy = StackPolicy::Independent;
        asc.apply_effect(bleed.clone(), Some("sword".to_string()));
        asc.apply_effect(bleed.clone(), Some("axe".to_string()));
        asc.apply_effect(bleed, Some("dagger".to_string()));
        assert_eq!(asc.active_effects().len(), 2);
        assert_eq!(asc.effect_stacks("bleed"), 2);

        let mut shield = GameplayEffectDef::new("shield", "Shield", Some(5.0));
        shield.stack_policy = StackPolicy::IgnoreIfPresent;
        asc.apply_effect(shield.clone(), None);
        let ignored = asc.apply_effect(shield, None);
        assert!(ignored.is_empty());

        let mut mark = GameplayEffectDef::new("mark", "Mark", Some(5.0));
        mark.stack_policy = StackPolicy::Replace;
        asc.apply_effect(mark.clone(), Some("a".to_string()));
        asc.tick(3.0);
        let replaced = asc.apply_effect(mark, Some("b".to_string()));
        assert_eq!(
            replaced,
            vec![AbilityEvent::EffectStacked {
                effect_id: "mark".to_string(),
                stacks: 1,
            }]
        );
        assert_eq!(asc.effect_stacks("mark"), 1);
    }

    #[test]
    fn periodic_effect_ticks_and_purge_by_tag() {
        let mut asc = AbilitySystemComponent::new();
        asc.set_resource("health", ResourcePool::with_current(50.0, 100.0, 0.0));

        let mut regen = GameplayEffectDef::new("regen", "Regeneration", Some(3.5));
        regen.max_stacks = 2;
        regen.stack_policy = StackPolicy::RefreshDuration;
        regen.granted_tags = TagContainer::from_tags(["State.Buff.HoT"]);
        regen.tick_interval = Some(1.0);
        regen
            .periodic_resource_deltas
            .push(ResourceDelta::new("health", 5.0));

        asc.apply_effect(regen.clone(), None);
        asc.apply_effect(regen, None);
        assert_eq!(asc.effect_stacks("regen"), 2);

        // At t = 2.0, two ticks of 5.0 * 2 stacks = +20 health.
        let events = asc.tick(2.0);
        let tick_count = events
            .iter()
            .filter(|e| matches!(e, AbilityEvent::EffectTicked { .. }))
            .count();
        assert_eq!(tick_count, 2);
        assert_approx(asc.resource("health").expect("health").current, 70.0);

        // Purge by parent tag removes the buff.
        assert_eq!(asc.purge_effects_by_tag("State.Buff"), 1);
        assert!(!asc.has_effect("regen"));
    }

    #[test]
    fn serde_roundtrip_preserves_state() {
        let mut asc = AbilitySystemComponent::new();
        asc.add_tag("Role.Mage");
        asc.set_resource("mana", ResourcePool::with_current(42.0, 100.0, 4.0));

        let mut blink = AbilityDef::new("blink", "Blink");
        blink.cooldown = 5.0;
        blink.costs.push(ResourceCost::new("mana", 10.0));
        asc.grant_ability(blink, 2);
        asc.try_activate("blink").expect("blink activates");

        let json = serde_json::to_string(&asc).expect("serialize");
        let restored: AbilitySystemComponent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(asc, restored);
    }

    #[test]
    fn zero_or_invalid_dt_is_ignored() {
        let mut asc = AbilitySystemComponent::new();
        asc.set_resource("mana", ResourcePool::with_current(10.0, 100.0, 10.0));

        assert!(asc.tick(0.0).is_empty());
        assert!(asc.tick(-1.0).is_empty());
        assert!(asc.tick(f32::NAN).is_empty());
        assert!(asc.tick(f32::INFINITY).is_empty());
        assert_approx(asc.resource("mana").expect("mana").current, 10.0);
    }
}
