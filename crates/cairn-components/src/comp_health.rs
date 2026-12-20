//! Health, shield, armor mitigation, invulnerability frames, and regeneration component.
//!
//! Designed as a standalone, serializable ECS component for Cairnengine. All mutation
//! methods sanitize non-finite and negative inputs and record structured [`HealthEvent`]s
//! that gameplay systems (audio, VFX, UI, combat logs) can drain each tick.

use serde::{Deserialize, Serialize};

/// Sanitizes a floating-point value to a finite non-negative number.
#[inline]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Classification of incoming damage, controlling interactions with mitigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DamageKind {
    /// Standard physical damage mitigated by armor.
    #[default]
    Physical,
    /// Elemental or magical damage mitigated by armor unless ignored.
    Elemental,
    /// True damage that bypasses armor mitigation by default.
    True,
}

/// Formula used to mitigate incoming damage from the component's `armor` value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ArmorModel {
    /// No armor mitigation is applied.
    None,
    /// Subtracts `armor` as a flat amount from incoming damage (clamped at zero).
    Flat,
    /// Reduces incoming damage by `armor` treated as a fraction in `[0.0, 1.0]`.
    Percentage,
    /// Hyperbolic rating curve: `raw * (scale / (scale + armor))`.
    ///
    /// For example, with `scale = 100.0`, an armor rating of `100.0` halves damage.
    Rating {
        /// Scaling constant controlling diminishing returns (must be positive).
        scale: f32,
    },
}

impl Default for ArmorModel {
    fn default() -> Self {
        Self::Rating { scale: 100.0 }
    }
}

/// Detailed description of a damage instance applied to a [`HealthComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DamageRequest {
    /// Raw pre-mitigation damage amount.
    pub amount: f32,
    /// Kind of damage being dealt.
    pub kind: DamageKind,
    /// If true, armor mitigation is skipped even for non-true damage.
    pub ignore_armor: bool,
    /// If true, damage bypasses the shield and hits HP directly.
    pub ignore_shield: bool,
    /// If true, damage ignores active invulnerability frames and lock state.
    pub ignore_invulnerability: bool,
    /// Optional identifier of the entity or system that caused the damage.
    pub source_id: Option<u64>,
}

impl DamageRequest {
    /// Creates a standard damage request of the given `amount` and `kind`.
    #[inline]
    pub fn new(amount: f32, kind: DamageKind) -> Self {
        Self {
            amount,
            kind,
            ignore_armor: matches!(kind, DamageKind::True),
            ignore_shield: false,
            ignore_invulnerability: false,
            source_id: None,
        }
    }

    /// Creates a physical damage request.
    #[inline]
    pub fn physical(amount: f32) -> Self {
        Self::new(amount, DamageKind::Physical)
    }

    /// Creates an elemental damage request.
    #[inline]
    pub fn elemental(amount: f32) -> Self {
        Self::new(amount, DamageKind::Elemental)
    }

    /// Creates a true damage request that ignores armor mitigation.
    #[inline]
    pub fn true_damage(amount: f32) -> Self {
        Self::new(amount, DamageKind::True)
    }

    /// Sets the damage source identifier.
    #[inline]
    pub fn with_source(mut self, source_id: u64) -> Self {
        self.source_id = Some(source_id);
        self
    }

    /// Configures whether armor mitigation is bypassed.
    #[inline]
    pub fn with_ignore_armor(mut self, ignore: bool) -> Self {
        self.ignore_armor = ignore;
        self
    }

    /// Configures whether shields are bypassed.
    #[inline]
    pub fn with_ignore_shield(mut self, ignore: bool) -> Self {
        self.ignore_shield = ignore;
        self
    }

    /// Configures whether invulnerability frames are bypassed.
    #[inline]
    pub fn with_ignore_invulnerability(mut self, ignore: bool) -> Self {
        self.ignore_invulnerability = ignore;
        self
    }
}

impl Default for DamageRequest {
    fn default() -> Self {
        Self::physical(0.0)
    }
}

/// Immediate summary returned by [`HealthComponent::apply_damage`].
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct DamageOutcome {
    /// Sanitized raw damage requested.
    pub raw: f32,
    /// Damage remaining after armor mitigation.
    pub mitigated: f32,
    /// Damage absorbed by the shield pool.
    pub shield_absorbed: f32,
    /// Damage subtracted from HP.
    pub hp_lost: f32,
    /// True if the hit was blocked by invulnerability.
    pub blocked_by_invulnerability: bool,
    /// True if this hit depleted the shield from > 0 to 0.
    pub broke_shield: bool,
    /// True if this hit transitioned the component from alive to dead.
    pub killed: bool,
}

/// Structured events emitted by [`HealthComponent`] mutations and ticks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HealthEvent {
    /// Damage was processed and applied to shield and/or HP.
    Damaged {
        raw: f32,
        mitigated: f32,
        shield_absorbed: f32,
        hp_lost: f32,
        kind: DamageKind,
        remaining_hp: f32,
        remaining_shield: f32,
        source_id: Option<u64>,
    },
    /// Damage was prevented by invulnerability frames or manual invulnerability lock.
    BlockedInvulnerable {
        raw: f32,
        kind: DamageKind,
        source_id: Option<u64>,
    },
    /// HP was restored through healing.
    Healed {
        requested: f32,
        applied: f32,
        overheal: f32,
        remaining_hp: f32,
        source_id: Option<u64>,
    },
    /// Shield points were restored directly.
    ShieldRestored {
        requested: f32,
        applied: f32,
        remaining_shield: f32,
    },
    /// Shield was depleted from above zero to zero.
    ShieldBroken { source_id: Option<u64> },
    /// HP reached zero and the entity transitioned to the dead state.
    Died {
        killing_blow: f32,
        kind: DamageKind,
        source_id: Option<u64>,
    },
    /// A dead entity was revived with positive HP.
    Revived { hp: f32 },
    /// Passive regeneration restored HP and/or shield during [`HealthComponent::tick`].
    Regenerated { hp_gained: f32, shield_gained: f32 },
    /// Timed invulnerability frames expired during [`HealthComponent::tick`].
    InvulnerabilityEnded,
}

/// Component tracking entity health, shield, armor mitigation, invulnerability frames,
/// regeneration timers/rates, and pending combat events.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthComponent {
    /// Current hit points in `[0.0, max_hp]`.
    pub hp: f32,
    /// Maximum hit points.
    pub max_hp: f32,
    /// Current shield points in `[0.0, max_shield]`.
    pub shield: f32,
    /// Maximum shield points.
    pub max_shield: f32,
    /// Armor value interpreted according to [`Self::armor_model`].
    pub armor: f32,
    /// Mitigation formula applied to incoming damage.
    pub armor_model: ArmorModel,
    /// Remaining duration (seconds) of timed invulnerability frames.
    pub invulnerable_timer: f32,
    /// Automatic invulnerability frame duration (seconds) granted after taking HP damage.
    pub hit_invuln_duration: f32,
    /// Manual invulnerability toggle (e.g. cutscenes, spawn protection, god mode).
    pub invulnerable_locked: bool,
    /// Passive HP regeneration rate (HP per second).
    pub regen_rate: f32,
    /// Delay (seconds) after taking damage before HP regeneration resumes.
    pub regen_delay: f32,
    /// Remaining delay (seconds) before HP regeneration resumes.
    pub regen_cooldown: f32,
    /// Passive shield regeneration rate (shield per second).
    pub shield_regen_rate: f32,
    /// Delay (seconds) after taking damage before shield regeneration resumes.
    pub shield_regen_delay: f32,
    /// Remaining delay (seconds) before shield regeneration resumes.
    pub shield_regen_cooldown: f32,
    /// Whether the entity is currently alive.
    pub alive: bool,
    /// Queued events produced since the last [`Self::drain_events`] call.
    #[serde(skip)]
    events: Vec<HealthEvent>,
}

impl Default for HealthComponent {
    fn default() -> Self {
        Self::new(100.0)
    }
}

impl HealthComponent {
    /// Creates a new alive [`HealthComponent`] initialized at full `max_hp`.
    pub fn new(max_hp: f32) -> Self {
        let max_hp = sanitize_non_negative(max_hp);
        Self {
            hp: max_hp,
            max_hp,
            shield: 0.0,
            max_shield: 0.0,
            armor: 0.0,
            armor_model: ArmorModel::default(),
            invulnerable_timer: 0.0,
            hit_invuln_duration: 0.0,
            invulnerable_locked: false,
            regen_rate: 0.0,
            regen_delay: 0.0,
            regen_cooldown: 0.0,
            shield_regen_rate: 0.0,
            shield_regen_delay: 0.0,
            shield_regen_cooldown: 0.0,
            alive: max_hp > 0.0,
            events: Vec::new(),
        }
    }

    /// Configures the shield pool, starting at full shield.
    pub fn with_shield(mut self, max_shield: f32) -> Self {
        let max_shield = sanitize_non_negative(max_shield);
        self.max_shield = max_shield;
        self.shield = max_shield;
        self
    }

    /// Configures armor value and mitigation model.
    pub fn with_armor(mut self, armor: f32, model: ArmorModel) -> Self {
        self.armor = sanitize_non_negative(armor);
        self.armor_model = model;
        self
    }

    /// Configures HP regeneration rate (per second) and post-hit delay (seconds).
    pub fn with_regen(mut self, rate: f32, delay: f32) -> Self {
        self.regen_rate = sanitize_non_negative(rate);
        self.regen_delay = sanitize_non_negative(delay);
        self
    }

    /// Configures shield regeneration rate (per second) and post-hit delay (seconds).
    pub fn with_shield_regen(mut self, rate: f32, delay: f32) -> Self {
        self.shield_regen_rate = sanitize_non_negative(rate);
        self.shield_regen_delay = sanitize_non_negative(delay);
        self
    }

    /// Configures automatic invulnerability frames (seconds) triggered on taking HP damage.
    pub fn with_hit_invulnerability(mut self, duration: f32) -> Self {
        self.hit_invuln_duration = sanitize_non_negative(duration);
        self
    }

    /// Returns `true` if the entity is currently alive.
    #[inline]
    pub fn is_alive(&self) -> bool {
        self.alive
    }

    /// Returns `true` if the entity is currently dead.
    #[inline]
    pub fn is_dead(&self) -> bool {
        !self.alive
    }

    /// Returns `true` if HP is at or above `max_hp`.
    #[inline]
    pub fn is_full_hp(&self) -> bool {
        self.hp >= self.max_hp
    }

    /// Returns `true` if timed i-frames or manual invulnerability lock are active.
    #[inline]
    pub fn is_invulnerable(&self) -> bool {
        self.invulnerable_locked || self.invulnerable_timer > 0.0
    }

    /// Returns current HP as a normalized ratio in `[0.0, 1.0]`.
    #[inline]
    pub fn hp_ratio(&self) -> f32 {
        if self.max_hp > 0.0 {
            (self.hp / self.max_hp).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Returns current shield as a normalized ratio in `[0.0, 1.0]`.
    #[inline]
    pub fn shield_ratio(&self) -> f32 {
        if self.max_shield > 0.0 {
            (self.shield / self.max_shield).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Returns combined current HP and shield.
    #[inline]
    pub fn effective_hp(&self) -> f32 {
        self.hp + self.shield
    }

    /// Returns combined maximum HP and shield.
    #[inline]
    pub fn effective_max_hp(&self) -> f32 {
        self.max_hp + self.max_shield
    }

    /// Returns `true` if HP regeneration is currently eligible to apply on the next tick.
    #[inline]
    pub fn is_regenerating_hp(&self) -> bool {
        self.alive && self.regen_rate > 0.0 && self.regen_cooldown <= 0.0 && self.hp < self.max_hp
    }

    /// Returns `true` if shield regeneration is currently eligible to apply on the next tick.
    #[inline]
    pub fn is_regenerating_shield(&self) -> bool {
        self.alive
            && self.shield_regen_rate > 0.0
            && self.shield_regen_cooldown <= 0.0
            && self.shield < self.max_shield
    }

    /// Computes mitigated damage for a raw amount, kind, and armor-bypass flag.
    pub fn compute_mitigated_damage(&self, raw: f32, kind: DamageKind, ignore_armor: bool) -> f32 {
        let raw = sanitize_non_negative(raw);
        if raw == 0.0 || ignore_armor || matches!(kind, DamageKind::True) {
            return raw;
        }

        let armor = sanitize_non_negative(self.armor);
        match self.armor_model {
            ArmorModel::None => raw,
            ArmorModel::Flat => (raw - armor).max(0.0),
            ArmorModel::Percentage => {
                let reduction = armor.clamp(0.0, 1.0);
                raw * (1.0 - reduction)
            }
            ArmorModel::Rating { scale } => {
                let safe_scale = if scale.is_finite() && scale > 0.0 {
                    scale
                } else {
                    100.0
                };
                raw * (safe_scale / (safe_scale + armor))
            }
        }
    }

    /// Applies a simple physical damage amount.
    #[inline]
    pub fn take_damage(&mut self, amount: f32) -> DamageOutcome {
        self.apply_damage(DamageRequest::physical(amount))
    }

    /// Processes a [`DamageRequest`], applying invulnerability checks, armor mitigation,
    /// shield absorption, HP reduction, regen delay resets, hit i-frames, and death transitions.
    pub fn apply_damage(&mut self, request: DamageRequest) -> DamageOutcome {
        let raw = sanitize_non_negative(request.amount);
        if !self.alive || raw == 0.0 {
            return DamageOutcome {
                raw,
                ..DamageOutcome::default()
            };
        }

        if !request.ignore_invulnerability && self.is_invulnerable() {
            self.events.push(HealthEvent::BlockedInvulnerable {
                raw,
                kind: request.kind,
                source_id: request.source_id,
            });
            return DamageOutcome {
                raw,
                blocked_by_invulnerability: true,
                ..DamageOutcome::default()
            };
        }

        let mitigated = self.compute_mitigated_damage(raw, request.kind, request.ignore_armor);
        let prev_shield = self.shield;
        let mut remaining = mitigated;
        let mut shield_absorbed = 0.0;

        if !request.ignore_shield && self.shield > 0.0 && remaining > 0.0 {
            shield_absorbed = self.shield.min(remaining);
            self.shield = (self.shield - shield_absorbed).max(0.0);
            remaining -= shield_absorbed;
        }

        let broke_shield = prev_shield > 0.0 && self.shield <= 0.0;
        let hp_lost = self.hp.min(remaining);
        self.hp = (self.hp - hp_lost).max(0.0);

        if mitigated > 0.0 {
            self.regen_cooldown = self.regen_delay;
            self.shield_regen_cooldown = self.shield_regen_delay;
        }

        let mut killed = false;
        if self.hp <= 0.0 {
            self.alive = false;
            self.invulnerable_timer = 0.0;
            self.regen_cooldown = 0.0;
            self.shield_regen_cooldown = 0.0;
            killed = true;
        } else if hp_lost > 0.0 && self.hit_invuln_duration > 0.0 {
            self.grant_invulnerability(self.hit_invuln_duration);
        }

        if shield_absorbed > 0.0 || hp_lost > 0.0 || mitigated == 0.0 {
            self.events.push(HealthEvent::Damaged {
                raw,
                mitigated,
                shield_absorbed,
                hp_lost,
                kind: request.kind,
                remaining_hp: self.hp,
                remaining_shield: self.shield,
                source_id: request.source_id,
            });
        }

        if broke_shield {
            self.events.push(HealthEvent::ShieldBroken {
                source_id: request.source_id,
            });
        }

        if killed {
            self.events.push(HealthEvent::Died {
                killing_blow: hp_lost,
                kind: request.kind,
                source_id: request.source_id,
            });
        }

        DamageOutcome {
            raw,
            mitigated,
            shield_absorbed,
            hp_lost,
            blocked_by_invulnerability: false,
            broke_shield,
            killed,
        }
    }

    /// Heals the entity by `amount`, returning the actual HP restored.
    ///
    /// Does nothing if the entity is dead or `amount` is non-positive/non-finite.
    #[inline]
    pub fn heal(&mut self, amount: f32) -> f32 {
        self.heal_from(amount, None)
    }

    /// Heals the entity by `amount` with an optional source identifier.
    ///
    /// Emits [`HealthEvent::Healed`] whenever `requested > 0.0` and the entity is alive.
    pub fn heal_from(&mut self, amount: f32, source_id: Option<u64>) -> f32 {
        let requested = sanitize_non_negative(amount);
        if !self.alive || requested == 0.0 {
            return 0.0;
        }

        let missing = (self.max_hp - self.hp).max(0.0);
        let applied = requested.min(missing);
        let overheal = requested - applied;
        self.hp = (self.hp + applied).min(self.max_hp);

        self.events.push(HealthEvent::Healed {
            requested,
            applied,
            overheal,
            remaining_hp: self.hp,
            source_id,
        });

        applied
    }

    /// Restores shield points up to `max_shield`, returning the amount actually restored.
    pub fn restore_shield(&mut self, amount: f32) -> f32 {
        let requested = sanitize_non_negative(amount);
        if !self.alive || requested == 0.0 || self.max_shield <= 0.0 {
            return 0.0;
        }

        let missing = (self.max_shield - self.shield).max(0.0);
        let applied = requested.min(missing);
        self.shield = (self.shield + applied).min(self.max_shield);

        self.events.push(HealthEvent::ShieldRestored {
            requested,
            applied,
            remaining_shield: self.shield,
        });

        applied
    }

    /// Updates `max_hp`, optionally scaling current HP to preserve the previous ratio.
    pub fn set_max_hp(&mut self, max_hp: f32, keep_ratio: bool) {
        let new_max = sanitize_non_negative(max_hp);
        if keep_ratio && self.max_hp > 0.0 {
            let ratio = self.hp_ratio();
            self.hp = (new_max * ratio).clamp(0.0, new_max);
        } else {
            self.hp = self.hp.min(new_max);
        }
        self.max_hp = new_max;
        if self.alive && self.hp <= 0.0 {
            self.alive = false;
            self.invulnerable_timer = 0.0;
            self.events.push(HealthEvent::Died {
                killing_blow: 0.0,
                kind: DamageKind::True,
                source_id: None,
            });
        }
    }

    /// Updates `max_shield`, optionally scaling current shield to preserve the previous ratio.
    pub fn set_max_shield(&mut self, max_shield: f32, keep_ratio: bool) {
        let new_max = sanitize_non_negative(max_shield);
        if keep_ratio && self.max_shield > 0.0 {
            let ratio = self.shield_ratio();
            self.shield = (new_max * ratio).clamp(0.0, new_max);
        } else {
            self.shield = self.shield.min(new_max);
        }
        self.max_shield = new_max;
    }

    /// Grants timed invulnerability frames for at least `duration` seconds.
    pub fn grant_invulnerability(&mut self, duration: f32) {
        let duration = sanitize_non_negative(duration);
        if duration > self.invulnerable_timer {
            self.invulnerable_timer = duration;
        }
    }

    /// Clears timed invulnerability frames immediately (does not affect manual lock).
    #[inline]
    pub fn clear_invulnerability(&mut self) {
        self.invulnerable_timer = 0.0;
    }

    /// Sets or clears manual invulnerability lock.
    #[inline]
    pub fn set_invulnerable_locked(&mut self, locked: bool) {
        self.invulnerable_locked = locked;
    }

    /// Immediately kills the entity regardless of invulnerability, armor, or shield.
    pub fn kill(&mut self, source_id: Option<u64>) {
        if !self.alive {
            return;
        }
        let killing_blow = self.hp;
        self.hp = 0.0;
        self.shield = 0.0;
        self.alive = false;
        self.invulnerable_timer = 0.0;
        self.regen_cooldown = 0.0;
        self.shield_regen_cooldown = 0.0;
        self.events.push(HealthEvent::Died {
            killing_blow,
            kind: DamageKind::True,
            source_id,
        });
    }

    /// Revives a dead entity with `hp` (clamped to `max_hp`).
    ///
    /// Returns `true` if the entity transitioned from dead to alive.
    pub fn revive(&mut self, hp: f32) -> bool {
        let requested = sanitize_non_negative(hp);
        if self.alive || requested <= 0.0 || self.max_hp <= 0.0 {
            return false;
        }
        self.alive = true;
        self.hp = requested.min(self.max_hp);
        self.invulnerable_timer = 0.0;
        self.regen_cooldown = 0.0;
        self.shield_regen_cooldown = 0.0;
        self.events.push(HealthEvent::Revived { hp: self.hp });
        true
    }

    /// Advances invulnerability timers, regeneration cooldowns, and passive regeneration.
    pub fn tick(&mut self, dt: f32) {
        let dt = sanitize_non_negative(dt);
        if dt == 0.0 || !self.alive {
            return;
        }

        if self.invulnerable_timer > 0.0 {
            self.invulnerable_timer = (self.invulnerable_timer - dt).max(0.0);
            if self.invulnerable_timer == 0.0 {
                self.events.push(HealthEvent::InvulnerabilityEnded);
            }
        }

        let mut hp_gained = 0.0;
        if self.regen_rate > 0.0 && self.hp < self.max_hp {
            let active_dt = if self.regen_cooldown > 0.0 {
                let remaining_dt = (dt - self.regen_cooldown).max(0.0);
                self.regen_cooldown = (self.regen_cooldown - dt).max(0.0);
                remaining_dt
            } else {
                dt
            };
            if active_dt > 0.0 {
                let missing = self.max_hp - self.hp;
                hp_gained = (self.regen_rate * active_dt).min(missing);
                self.hp = (self.hp + hp_gained).min(self.max_hp);
            }
        } else if self.regen_cooldown > 0.0 {
            self.regen_cooldown = (self.regen_cooldown - dt).max(0.0);
        }

        let mut shield_gained = 0.0;
        if self.shield_regen_rate > 0.0 && self.shield < self.max_shield {
            let active_dt = if self.shield_regen_cooldown > 0.0 {
                let remaining_dt = (dt - self.shield_regen_cooldown).max(0.0);
                self.shield_regen_cooldown = (self.shield_regen_cooldown - dt).max(0.0);
                remaining_dt
            } else {
                dt
            };
            if active_dt > 0.0 {
                let missing = self.max_shield - self.shield;
                shield_gained = (self.shield_regen_rate * active_dt).min(missing);
                self.shield = (self.shield + shield_gained).min(self.max_shield);
            }
        } else if self.shield_regen_cooldown > 0.0 {
            self.shield_regen_cooldown = (self.shield_regen_cooldown - dt).max(0.0);
        }

        if hp_gained > 0.0 || shield_gained > 0.0 {
            self.events.push(HealthEvent::Regenerated {
                hp_gained,
                shield_gained,
            });
        }
    }

    /// Returns a read-only slice of pending events without draining them.
    #[inline]
    pub fn events(&self) -> &[HealthEvent] {
        &self.events
    }

    /// Drains and returns all pending events emitted since the previous drain.
    #[inline]
    pub fn drain_events(&mut self) -> Vec<HealthEvent> {
        std::mem::take(&mut self.events)
    }

    /// Discards all pending events.
    #[inline]
    pub fn clear_events(&mut self) {
        self.events.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() <= EPS
    }

    #[test]
    fn default_and_new_initialize_correctly() {
        let def = HealthComponent::default();
        assert!(approx_eq(def.hp, 100.0));
        assert!(approx_eq(def.max_hp, 100.0));
        assert!(def.is_alive());
        assert!(def.is_full_hp());
        assert!(!def.is_invulnerable());
        assert!(approx_eq(def.hp_ratio(), 1.0));
        assert!(approx_eq(def.shield_ratio(), 0.0));

        let zero = HealthComponent::new(0.0);
        assert!(zero.is_dead());
        assert!(approx_eq(zero.hp_ratio(), 0.0));

        let bad = HealthComponent::new(f32::NAN);
        assert!(bad.is_dead());
        assert!(approx_eq(bad.max_hp, 0.0));
    }

    #[test]
    fn armor_mitigation_models() {
        let mut h =
            HealthComponent::new(200.0).with_armor(100.0, ArmorModel::Rating { scale: 100.0 });
        assert!(approx_eq(
            h.compute_mitigated_damage(40.0, DamageKind::Physical, false),
            20.0
        ));
        assert!(approx_eq(
            h.compute_mitigated_damage(40.0, DamageKind::True, false),
            40.0
        ));
        assert!(approx_eq(
            h.compute_mitigated_damage(40.0, DamageKind::Physical, true),
            40.0
        ));

        h.armor_model = ArmorModel::Flat;
        h.armor = 15.0;
        assert!(approx_eq(
            h.compute_mitigated_damage(40.0, DamageKind::Physical, false),
            25.0
        ));
        assert!(approx_eq(
            h.compute_mitigated_damage(10.0, DamageKind::Physical, false),
            0.0
        ));

        h.armor_model = ArmorModel::Percentage;
        h.armor = 0.25;
        assert!(approx_eq(
            h.compute_mitigated_damage(80.0, DamageKind::Physical, false),
            60.0
        ));
        h.armor = 5.0; // clamped to 1.0
        assert!(approx_eq(
            h.compute_mitigated_damage(80.0, DamageKind::Physical, false),
            0.0
        ));

        h.armor_model = ArmorModel::None;
        assert!(approx_eq(
            h.compute_mitigated_damage(80.0, DamageKind::Physical, false),
            80.0
        ));
    }

    #[test]
    fn rating_model_handles_non_positive_scale() {
        let h = HealthComponent::new(100.0).with_armor(100.0, ArmorModel::Rating { scale: 0.0 });
        assert!(approx_eq(
            h.compute_mitigated_damage(50.0, DamageKind::Physical, false),
            25.0
        ));
    }

    #[test]
    fn shield_absorbs_before_hp_and_emits_broken_event() {
        let mut h = HealthComponent::new(100.0).with_shield(30.0);
        let out = h.apply_damage(DamageRequest::physical(50.0).with_source(7));
        assert!(approx_eq(out.shield_absorbed, 30.0));
        assert!(approx_eq(out.hp_lost, 20.0));
        assert!(out.broke_shield);
        assert!(!out.killed);
        assert!(approx_eq(h.shield, 0.0));
        assert!(approx_eq(h.hp, 80.0));

        let events = h.drain_events();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[0],
            HealthEvent::Damaged {
                shield_absorbed,
                hp_lost,
                source_id: Some(7),
                ..
            } if approx_eq(shield_absorbed, 30.0) && approx_eq(hp_lost, 20.0)
        ));
        assert_eq!(events[1], HealthEvent::ShieldBroken { source_id: Some(7) });
    }

    #[test]
    fn ignore_shield_hits_hp_directly() {
        let mut h = HealthComponent::new(100.0).with_shield(50.0);
        let out = h.apply_damage(DamageRequest::elemental(25.0).with_ignore_shield(true));
        assert!(approx_eq(out.shield_absorbed, 0.0));
        assert!(approx_eq(out.hp_lost, 25.0));
        assert!(approx_eq(h.shield, 50.0));
        assert!(approx_eq(h.hp, 75.0));
    }

    #[test]
    fn invulnerability_frames_and_lock() {
        let mut h = HealthComponent::new(100.0).with_hit_invulnerability(0.5);
        let first = h.take_damage(10.0);
        assert!(approx_eq(first.hp_lost, 10.0));
        assert!(h.is_invulnerable());

        let blocked = h.take_damage(20.0);
        assert!(blocked.blocked_by_invulnerability);
        assert!(approx_eq(h.hp, 90.0));

        let pierced =
            h.apply_damage(DamageRequest::physical(15.0).with_ignore_invulnerability(true));
        assert!(!pierced.blocked_by_invulnerability);
        assert!(approx_eq(h.hp, 75.0));

        h.tick(0.5);
        assert!(!h.is_invulnerable());
        assert!(h.events().contains(&HealthEvent::InvulnerabilityEnded));

        h.set_invulnerable_locked(true);
        assert!(h.is_invulnerable());
        h.clear_invulnerability();
        assert!(h.is_invulnerable());
        let locked_hit = h.take_damage(50.0);
        assert!(locked_hit.blocked_by_invulnerability);
        assert!(approx_eq(h.hp, 75.0));
    }

    #[test]
    fn regen_respects_delay_and_splits_partial_tick() {
        let mut h = HealthComponent::new(100.0)
            .with_shield(50.0)
            .with_regen(10.0, 2.0)
            .with_shield_regen(25.0, 1.0);

        h.take_damage(70.0); // shield 50 -> 0, hp 100 -> 80
        assert!(approx_eq(h.regen_cooldown, 2.0));
        assert!(approx_eq(h.shield_regen_cooldown, 1.0));
        h.clear_events();

        // First 1.0s: cooldowns tick down, no regen yet.
        h.tick(1.0);
        assert!(approx_eq(h.shield, 0.0));
        assert!(approx_eq(h.hp, 80.0));
        assert!(h.events().is_empty());

        // Next 1.5s: shield gets full 1.5s * 25 = 37.5; HP gets 0.5s * 10 = 5.0.
        h.tick(1.5);
        assert!(approx_eq(h.shield, 37.5));
        assert!(approx_eq(h.hp, 85.0));
        assert!(matches!(
            h.events().last(),
            Some(HealthEvent::Regenerated { hp_gained, shield_gained })
                if approx_eq(*hp_gained, 5.0) && approx_eq(*shield_gained, 37.5)
        ));

        // Taking a hit resets both cooldowns.
        h.take_damage(5.0);
        assert!(approx_eq(h.regen_cooldown, 2.0));
        assert!(approx_eq(h.shield_regen_cooldown, 1.0));
    }

    #[test]
    fn heal_and_overheal_and_restore_shield() {
        let mut h = HealthComponent::new(100.0).with_shield(40.0);
        h.take_damage(60.0); // shield -> 0, hp -> 80
        h.clear_events();

        let applied_hp = h.heal_from(35.0, Some(42));
        assert!(approx_eq(applied_hp, 20.0));
        assert!(approx_eq(h.hp, 100.0));
        assert!(matches!(
            h.drain_events().as_slice(),
            [HealthEvent::Healed {
                requested,
                applied,
                overheal,
                remaining_hp,
                source_id: Some(42),
            }] if approx_eq(*requested, 35.0)
                && approx_eq(*applied, 20.0)
                && approx_eq(*overheal, 15.0)
                && approx_eq(*remaining_hp, 100.0)
        ));

        let applied_shield = h.restore_shield(25.0);
        assert!(approx_eq(applied_shield, 25.0));
        assert!(approx_eq(h.shield, 25.0));
        assert!(matches!(
            h.events().last(),
            Some(HealthEvent::ShieldRestored { applied, remaining_shield, .. })
                if approx_eq(*applied, 25.0) && approx_eq(*remaining_shield, 25.0)
        ));
    }

    #[test]
    fn death_no_double_emit_and_revive() {
        let mut h = HealthComponent::new(50.0).with_regen(10.0, 0.0);
        let lethal = h.take_damage(80.0);
        assert!(lethal.killed);
        assert!(approx_eq(lethal.hp_lost, 50.0));
        assert!(h.is_dead());

        // Further damage, healing, and regen do nothing while dead.
        h.clear_events();
        let after = h.take_damage(20.0);
        assert!(!after.killed);
        assert!(approx_eq(after.hp_lost, 0.0));
        assert!(approx_eq(h.heal(30.0), 0.0));
        h.tick(5.0);
        assert!(approx_eq(h.hp, 0.0));
        assert!(h.events().is_empty());

        // Revive fails with 0 HP, succeeds with positive HP (clamped to max_hp).
        assert!(!h.revive(0.0));
        assert!(h.revive(120.0));
        assert!(h.is_alive());
        assert!(approx_eq(h.hp, 50.0));
        assert!(!h.revive(10.0));
        assert!(h.events().contains(&HealthEvent::Revived { hp: 50.0 }));
    }

    #[test]
    fn sanitizes_negative_and_non_finite_inputs() {
        let mut h = HealthComponent::new(100.0).with_shield(50.0);
        h.take_damage(-10.0);
        h.take_damage(f32::NAN);
        h.take_damage(f32::INFINITY);
        h.heal(-5.0);
        h.heal(f32::NAN);
        h.restore_shield(f32::NEG_INFINITY);
        h.tick(-1.0);
        h.tick(f32::NAN);
        assert!(approx_eq(h.hp, 100.0));
        assert!(approx_eq(h.shield, 50.0));
        assert!(h.events().is_empty());
    }

    #[test]
    fn serde_round_trip_preserves_state() {
        let mut h = HealthComponent::new(150.0)
            .with_shield(60.0)
            .with_armor(40.0, ArmorModel::Rating { scale: 120.0 })
            .with_regen(5.0, 3.0)
            .with_shield_regen(12.0, 1.5)
            .with_hit_invulnerability(0.25);
        h.take_damage(45.0);

        let json = serde_json::to_string(&h).expect("serialize HealthComponent");
        let restored: HealthComponent =
            serde_json::from_str(&json).expect("deserialize HealthComponent");

        assert!(approx_eq(restored.hp, h.hp));
        assert!(approx_eq(restored.max_hp, h.max_hp));
        assert!(approx_eq(restored.shield, h.shield));
        assert!(approx_eq(restored.max_shield, h.max_shield));
        assert!(approx_eq(restored.armor, h.armor));
        assert_eq!(restored.armor_model, h.armor_model);
        assert!(approx_eq(restored.invulnerable_timer, h.invulnerable_timer));
        assert!(approx_eq(restored.regen_cooldown, h.regen_cooldown));
        assert!(approx_eq(
            restored.shield_regen_cooldown,
            h.shield_regen_cooldown
        ));
        assert_eq!(restored.alive, h.alive);
        assert!(restored.events().is_empty());
    }
}
