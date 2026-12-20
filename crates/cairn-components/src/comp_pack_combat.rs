//! Combat gameplay component pack.
//!
//! Provides six standalone, serde-serializable ECS components for melee combat,
//! shields, armor mitigation, status effects, stackable stat buffs, and
//! area-of-effect damage zones.

use std::collections::BTreeMap;

use glam::Vec3;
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

/// Sanitizes a floating-point value to a finite number in `[0.0, 1.0]`.
#[inline]
fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// 1. MeleeWeaponComponent
// ---------------------------------------------------------------------------

/// Current phase of a melee weapon swing cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MeleeSwingPhase {
    /// Weapon is ready and not swinging.
    #[default]
    Idle,
    /// Anticipation phase before the hitbox activates.
    Windup,
    /// Hitbox is live and can deal damage.
    Active,
    /// Follow-through phase after the active window.
    Recovery,
}

/// Archetype of melee strike performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MeleeAttackType {
    /// Fast standard attack.
    #[default]
    Light,
    /// High-damage slower attack using `heavy_multiplier`.
    Heavy,
    /// Narrow forward lunge/thrust attack.
    Thrust,
    /// Wide sweeping arc attack.
    Sweep,
}

/// Melee weapon component managing swing phases, combo chaining, arc hit checks,
/// durability, and per-swing target deduplication.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeleeWeaponComponent {
    /// Base damage per light hit before combo or heavy multipliers.
    pub base_damage: f32,
    /// Damage multiplier applied when `attack_type` is [`MeleeAttackType::Heavy`].
    pub heavy_multiplier: f32,
    /// Reach distance in world units from the attacker origin.
    pub range: f32,
    /// Total horizontal swing arc width in degrees.
    pub arc_angle_deg: f32,
    /// Local-space offset from entity origin where the swing arc originates.
    pub swing_offset: Vec3,
    /// Duration of the windup phase in seconds.
    pub windup_duration: f32,
    /// Duration of the active hitbox phase in seconds.
    pub active_duration: f32,
    /// Duration of the recovery phase in seconds.
    pub recovery_duration: f32,
    /// Minimum cooldown after a swing finishes before starting another.
    pub cooldown: f32,
    /// Current combo step (0 when idle/reset, 1..=`max_combo` during a chain).
    pub combo_count: u32,
    /// Maximum combo chain length before wrapping back to 1.
    pub max_combo: u32,
    /// Time window after recovery during which the next swing advances the combo.
    pub combo_window: f32,
    /// Remaining seconds in the current combo window.
    pub combo_timer: f32,
    /// Additional fractional damage bonus per combo step above step 1.
    pub combo_damage_step: f32,
    /// Impulse strength applied to struck targets.
    pub knockback_force: f32,
    /// Stamina consumed per swing.
    pub stamina_cost: f32,
    /// Attack type of the current or most recent swing.
    pub attack_type: MeleeAttackType,
    /// Current phase of the swing state machine.
    pub phase: MeleeSwingPhase,
    /// Remaining time in the current phase in seconds.
    pub phase_timer: f32,
    /// Remaining post-swing cooldown in seconds.
    pub cooldown_remaining: f32,
    /// Current weapon durability.
    pub durability: f32,
    /// Maximum weapon durability.
    pub max_durability: f32,
    /// If true, a single swing can hit multiple targets.
    pub can_cleave: bool,
    /// Entity IDs already hit during the current active swing window.
    pub hit_targets_this_swing: Vec<u64>,
}

impl Default for MeleeWeaponComponent {
    fn default() -> Self {
        Self {
            base_damage: 25.0,
            heavy_multiplier: 1.75,
            range: 2.5,
            arc_angle_deg: 110.0,
            swing_offset: Vec3::new(0.0, 1.0, 0.0),
            windup_duration: 0.15,
            active_duration: 0.12,
            recovery_duration: 0.25,
            cooldown: 0.1,
            combo_count: 0,
            max_combo: 3,
            combo_window: 0.85,
            combo_timer: 0.0,
            combo_damage_step: 0.15,
            knockback_force: 6.0,
            stamina_cost: 12.0,
            attack_type: MeleeAttackType::Light,
            phase: MeleeSwingPhase::Idle,
            phase_timer: 0.0,
            cooldown_remaining: 0.0,
            durability: 100.0,
            max_durability: 100.0,
            can_cleave: true,
            hit_targets_this_swing: Vec::new(),
        }
    }
}

impl MeleeWeaponComponent {
    /// Returns `true` if the weapon is idle, off cooldown, and not broken.
    pub fn can_attack(&self) -> bool {
        self.phase == MeleeSwingPhase::Idle
            && self.cooldown_remaining <= 0.0
            && (self.max_durability <= 0.0 || self.durability > 0.0)
    }

    /// Starts a melee swing if ready, advancing the combo counter when inside the combo window.
    pub fn start_attack(&mut self, attack_type: MeleeAttackType) -> bool {
        if !self.can_attack() {
            return false;
        }
        self.attack_type = attack_type;
        self.hit_targets_this_swing.clear();

        if self.combo_timer > 0.0 && self.max_combo > 0 {
            self.combo_count = (self.combo_count % self.max_combo) + 1;
        } else {
            self.combo_count = 1;
        }
        self.combo_timer = 0.0;

        let windup = sanitize_non_negative(self.windup_duration);
        if windup > 0.0 {
            self.phase = MeleeSwingPhase::Windup;
            self.phase_timer = windup;
        } else {
            let active = sanitize_non_negative(self.active_duration);
            if active > 0.0 {
                self.phase = MeleeSwingPhase::Active;
                self.phase_timer = active;
            } else {
                self.phase = MeleeSwingPhase::Recovery;
                self.phase_timer = sanitize_non_negative(self.recovery_duration);
            }
        }
        true
    }

    /// Advances swing timers, phase transitions, cooldowns, and combo window decay.
    ///
    /// Returns the resulting [`MeleeSwingPhase`] after stepping by `dt` seconds.
    pub fn tick(&mut self, dt: f32) -> MeleeSwingPhase {
        let mut remaining_dt = sanitize_non_negative(dt);
        if remaining_dt == 0.0 {
            return self.phase;
        }

        if self.phase == MeleeSwingPhase::Idle {
            self.cooldown_remaining = (self.cooldown_remaining - remaining_dt).max(0.0);
            self.combo_timer = (self.combo_timer - remaining_dt).max(0.0);
            if self.combo_timer == 0.0 {
                self.combo_count = 0;
            }
            return self.phase;
        }

        while remaining_dt > 0.0 && self.phase != MeleeSwingPhase::Idle {
            if remaining_dt < self.phase_timer {
                self.phase_timer -= remaining_dt;
                remaining_dt = 0.0;
            } else {
                remaining_dt -= self.phase_timer.max(0.0);
                self.phase_timer = 0.0;
                match self.phase {
                    MeleeSwingPhase::Windup => {
                        let active = sanitize_non_negative(self.active_duration);
                        if active > 0.0 {
                            self.phase = MeleeSwingPhase::Active;
                            self.phase_timer = active;
                        } else {
                            self.phase = MeleeSwingPhase::Recovery;
                            self.phase_timer = sanitize_non_negative(self.recovery_duration);
                        }
                    }
                    MeleeSwingPhase::Active => {
                        let recovery = sanitize_non_negative(self.recovery_duration);
                        if recovery > 0.0 {
                            self.phase = MeleeSwingPhase::Recovery;
                            self.phase_timer = recovery;
                        } else {
                            self.finish_swing();
                        }
                    }
                    MeleeSwingPhase::Recovery => {
                        self.finish_swing();
                    }
                    MeleeSwingPhase::Idle => break,
                }
            }
        }

        if self.phase == MeleeSwingPhase::Idle && remaining_dt > 0.0 {
            self.cooldown_remaining = (self.cooldown_remaining - remaining_dt).max(0.0);
            self.combo_timer = (self.combo_timer - remaining_dt).max(0.0);
            if self.combo_timer == 0.0 {
                self.combo_count = 0;
            }
        }

        self.phase
    }

    fn finish_swing(&mut self) {
        self.phase = MeleeSwingPhase::Idle;
        self.phase_timer = 0.0;
        self.cooldown_remaining = sanitize_non_negative(self.cooldown);
        self.combo_timer = sanitize_non_negative(self.combo_window);
        self.hit_targets_this_swing.clear();
    }

    /// Computes effective damage for the current attack type and combo step.
    pub fn current_damage(&self) -> f32 {
        let base = sanitize_non_negative(self.base_damage);
        let type_mult = match self.attack_type {
            MeleeAttackType::Heavy => sanitize_non_negative(self.heavy_multiplier),
            MeleeAttackType::Light | MeleeAttackType::Thrust | MeleeAttackType::Sweep => 1.0,
        };
        let combo_steps = self.combo_count.saturating_sub(1) as f32;
        let combo_mult = 1.0 + combo_steps * sanitize_non_negative(self.combo_damage_step);
        base * type_mult * combo_mult
    }

    /// Returns `true` when the active hitbox window is live.
    #[inline]
    pub fn is_hitbox_active(&self) -> bool {
        self.phase == MeleeSwingPhase::Active
    }

    /// Records a hit on `target_id` during the active swing.
    ///
    /// Returns `true` if the hit is valid and newly registered, or `false` if the hitbox
    /// is inactive, the target was already struck, or cleaving is disabled after the first hit.
    pub fn register_hit(&mut self, target_id: u64) -> bool {
        if !self.is_hitbox_active() {
            return false;
        }
        if !self.can_cleave && !self.hit_targets_this_swing.is_empty() {
            return false;
        }
        if self.hit_targets_this_swing.contains(&target_id) {
            return false;
        }
        self.hit_targets_this_swing.push(target_id);
        if self.max_durability > 0.0 {
            self.durability = (self.durability - 1.0).max(0.0);
        }
        true
    }

    /// Checks whether `target_pos` lies within `range` and `arc_angle_deg` of `origin` along `forward`.
    pub fn is_in_arc(&self, origin: Vec3, forward: Vec3, target_pos: Vec3) -> bool {
        let to_target = target_pos - origin;
        let dist_sq = to_target.length_squared();
        let range = sanitize_non_negative(self.range);
        if dist_sq > range * range {
            return false;
        }
        if dist_sq <= 1e-6 {
            return true;
        }
        let fwd_len_sq = forward.length_squared();
        if fwd_len_sq <= 1e-6 {
            return false;
        }
        let fwd_norm = forward / fwd_len_sq.sqrt();
        let dir_norm = to_target / dist_sq.sqrt();
        let half_angle_rad = (self.arc_angle_deg.clamp(0.0, 360.0) * 0.5).to_radians();
        fwd_norm.dot(dir_norm) >= half_angle_rad.cos()
    }

    /// Restores weapon durability up to `max_durability`.
    pub fn repair(&mut self, amount: f32) {
        let add = sanitize_non_negative(amount);
        self.durability = (self.durability + add).min(sanitize_non_negative(self.max_durability));
    }

    /// Returns normalized durability in `[0.0, 1.0]`.
    pub fn durability_ratio(&self) -> f32 {
        let max = sanitize_non_negative(self.max_durability);
        if max <= 0.0 {
            return 1.0;
        }
        (self.durability / max).clamp(0.0, 1.0)
    }

    /// Immediately cancels an active swing back to [`MeleeSwingPhase::Idle`].
    pub fn cancel_swing(&mut self) {
        self.phase = MeleeSwingPhase::Idle;
        self.phase_timer = 0.0;
        self.hit_targets_this_swing.clear();
    }

    /// Resets the combo counter and combo window timer.
    pub fn reset_combo(&mut self) {
        self.combo_count = 0;
        self.combo_timer = 0.0;
    }
}

// ---------------------------------------------------------------------------
// 2. ShieldComponent
// ---------------------------------------------------------------------------

/// Classification of shield behavior and fantasy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ShieldType {
    /// Regenerating energy barrier.
    #[default]
    Energy,
    /// Standard physical shield held to block attacks.
    Physical,
    /// Light shield favoring parries with a narrower block arc.
    Buckler,
    /// Heavy shield with wide block arc and high absorption.
    Tower,
}

/// Outcome returned by [`ShieldComponent::absorb_damage`].
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ShieldAbsorbResult {
    /// Damage absorbed by the shield.
    pub absorbed: f32,
    /// Damage remaining to pass through to health/armor.
    pub overflow: f32,
    /// `true` if the hit occurred inside the active parry window.
    pub parried: bool,
    /// `true` if this hit depleted the shield and triggered guard break.
    pub broke: bool,
}

/// Shield component supporting active blocking arcs, parry windows, guard break stun,
/// delayed recharge, and damage absorption with optional overflow passthrough.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShieldComponent {
    /// Kind of shield.
    pub shield_type: ShieldType,
    /// Current shield charge or guard stamina.
    pub current: f32,
    /// Maximum shield capacity.
    pub max_capacity: f32,
    /// Charge regenerated per second once recharge delay expires.
    pub recharge_rate: f32,
    /// Delay in seconds after taking shield damage before recharging begins.
    pub recharge_delay: f32,
    /// Remaining seconds until recharge resumes.
    pub recharge_timer: f32,
    /// Total frontal block cone angle in degrees.
    pub block_angle_deg: f32,
    /// Fraction of incoming damage absorbed while blocking (in `[0.0, 1.0]`).
    pub block_efficiency: f32,
    /// Duration of the parry window triggered when raising the shield.
    pub parry_window: f32,
    /// Remaining parry window time in seconds.
    pub parry_timer: f32,
    /// Whether the shield is currently raised to block.
    pub is_blocking: bool,
    /// Whether the shield is currently broken/depleted.
    pub is_broken: bool,
    /// Stun duration applied when the shield breaks.
    pub break_stun_duration: f32,
    /// Remaining break stun duration in seconds.
    pub break_stun_remaining: f32,
    /// If true, damage exceeding remaining shield capacity passes through to health.
    pub overflow_passthrough: bool,
    /// Master enable toggle for the shield.
    pub enabled: bool,
}

impl Default for ShieldComponent {
    fn default() -> Self {
        Self {
            shield_type: ShieldType::Energy,
            current: 100.0,
            max_capacity: 100.0,
            recharge_rate: 15.0,
            recharge_delay: 3.0,
            recharge_timer: 0.0,
            block_angle_deg: 120.0,
            block_efficiency: 1.0,
            parry_window: 0.2,
            parry_timer: 0.0,
            is_blocking: false,
            is_broken: false,
            break_stun_duration: 1.5,
            break_stun_remaining: 0.0,
            overflow_passthrough: true,
            enabled: true,
        }
    }
}

impl ShieldComponent {
    /// Raises the shield to block and opens the parry window if not broken or disabled.
    pub fn raise_block(&mut self) -> bool {
        if !self.enabled || self.is_broken || self.current <= 0.0 {
            return false;
        }
        if !self.is_blocking {
            self.is_blocking = true;
            self.parry_timer = sanitize_non_negative(self.parry_window);
        }
        true
    }

    /// Lowers the shield and cancels any remaining parry window.
    pub fn lower_block(&mut self) {
        self.is_blocking = false;
        self.parry_timer = 0.0;
    }

    /// Attempts to absorb `incoming` damage arriving at `angle_deg` from the defender's front.
    ///
    /// For [`ShieldType::Energy`], absorption works passively even when not raised if the
    /// shield is enabled and unbroken. Physical/buckler/tower shields require active blocking.
    pub fn absorb_damage(&mut self, incoming: f32, angle_deg: f32) -> ShieldAbsorbResult {
        let raw = sanitize_non_negative(incoming);
        if raw == 0.0 || !self.enabled || self.is_broken || self.current <= 0.0 {
            return ShieldAbsorbResult {
                absorbed: 0.0,
                overflow: raw,
                parried: false,
                broke: false,
            };
        }

        let requires_block = self.shield_type != ShieldType::Energy;
        if requires_block && !self.is_blocking {
            return ShieldAbsorbResult {
                absorbed: 0.0,
                overflow: raw,
                parried: false,
                broke: false,
            };
        }

        let half_arc = self.block_angle_deg.clamp(0.0, 360.0) * 0.5;
        if (requires_block || self.is_blocking) && angle_deg.abs() > half_arc {
            return ShieldAbsorbResult {
                absorbed: 0.0,
                overflow: raw,
                parried: false,
                broke: false,
            };
        }

        if self.is_blocking && self.parry_timer > 0.0 {
            self.parry_timer = 0.0;
            return ShieldAbsorbResult {
                absorbed: raw,
                overflow: 0.0,
                parried: true,
                broke: false,
            };
        }

        let efficiency = if self.shield_type == ShieldType::Energy && !self.is_blocking {
            1.0
        } else {
            sanitize_unit(self.block_efficiency)
        };

        let target_absorb = raw * efficiency;
        let absorbed = target_absorb.min(self.current);
        let unabsorbed_by_eff = raw - target_absorb;
        let shortfall = (target_absorb - absorbed).max(0.0);

        self.current = (self.current - absorbed).max(0.0);
        self.recharge_timer = sanitize_non_negative(self.recharge_delay);

        let broke = self.current <= 0.0;
        if broke {
            self.is_broken = true;
            self.is_blocking = false;
            self.parry_timer = 0.0;
            self.break_stun_remaining = sanitize_non_negative(self.break_stun_duration);
        }

        let overflow = if self.overflow_passthrough {
            unabsorbed_by_eff + shortfall
        } else {
            unabsorbed_by_eff
        };

        ShieldAbsorbResult {
            absorbed,
            overflow,
            parried: false,
            broke,
        }
    }

    /// Advances parry timer, break stun timer, recharge delay, and shield regeneration.
    pub fn tick(&mut self, dt: f32) {
        let delta = sanitize_non_negative(dt);
        if delta == 0.0 {
            return;
        }

        if self.parry_timer > 0.0 {
            self.parry_timer = (self.parry_timer - delta).max(0.0);
        }

        if self.break_stun_remaining > 0.0 {
            self.break_stun_remaining = (self.break_stun_remaining - delta).max(0.0);
        }

        if self.recharge_timer > 0.0 {
            self.recharge_timer = (self.recharge_timer - delta).max(0.0);
            return;
        }

        let max_cap = sanitize_non_negative(self.max_capacity);
        if self.enabled && self.current < max_cap && self.recharge_rate > 0.0 {
            self.current =
                (self.current + sanitize_non_negative(self.recharge_rate) * delta).min(max_cap);
            if self.is_broken && self.current > 0.0 && self.break_stun_remaining <= 0.0 {
                self.is_broken = false;
            }
        }
    }

    /// Immediately restores shield charge up to `max_capacity`.
    pub fn restore(&mut self, amount: f32) {
        let max_cap = sanitize_non_negative(self.max_capacity);
        self.current = (self.current + sanitize_non_negative(amount)).min(max_cap);
        if self.current > 0.0 && self.break_stun_remaining <= 0.0 {
            self.is_broken = false;
        }
    }

    /// Returns normalized shield charge in `[0.0, 1.0]`.
    pub fn ratio(&self) -> f32 {
        let max_cap = sanitize_non_negative(self.max_capacity);
        if max_cap <= 0.0 {
            return 0.0;
        }
        (self.current / max_cap).clamp(0.0, 1.0)
    }

    /// Returns `true` if the shield is currently inside its parry window.
    #[inline]
    pub fn is_parry_active(&self) -> bool {
        self.is_blocking && self.parry_timer > 0.0
    }

    /// Returns `true` if the shield is actively regenerating charge.
    #[inline]
    pub fn is_recharging(&self) -> bool {
        self.enabled
            && self.recharge_timer <= 0.0
            && self.recharge_rate > 0.0
            && self.current < sanitize_non_negative(self.max_capacity)
    }
}

// ---------------------------------------------------------------------------
// 3. ArmorComponent
// ---------------------------------------------------------------------------

/// Formula used to mitigate incoming damage from total armor rating.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ArmorMitigationMode {
    /// Subtracts total rating directly from damage, clamped at zero.
    Flat,
    /// Treats total rating as a percentage fraction in `[0.0, 1.0]`.
    Percentage,
    /// Hyperbolic diminishing returns curve: `raw * (scale / (scale + rating))`.
    Rating {
        /// Positive scaling constant where `rating == scale` halves damage.
        scale: f32,
    },
}

impl Default for ArmorMitigationMode {
    fn default() -> Self {
        Self::Rating { scale: 100.0 }
    }
}

/// An individual equipped armor piece contributing rating, durability, and weight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmorSlot {
    /// Slot identifier (e.g. `"head"`, `"chest"`, `"legs"`).
    pub name: String,
    /// Armor rating contributed by this slot while unbroken.
    pub rating: f32,
    /// Current durability of this piece.
    pub durability: f32,
    /// Maximum durability of this piece.
    pub max_durability: f32,
    /// Encumbrance weight of this piece.
    pub weight: f32,
}

impl ArmorSlot {
    /// Returns `true` if this armor piece is broken and contributes no rating.
    #[inline]
    pub fn is_broken(&self) -> bool {
        self.max_durability > 0.0 && self.durability <= 0.0
    }
}

/// Armor component combining base rating, equipped slots, elemental resistances,
/// poise/stagger resistance, and durability wear.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmorComponent {
    /// Innate armor rating independent of equipped slots.
    pub base_rating: f32,
    /// Mitigation curve applied to incoming damage.
    pub mitigation_mode: ArmorMitigationMode,
    /// Physical damage resistance fraction.
    pub physical_resist: f32,
    /// Fire damage resistance fraction.
    pub fire_resist: f32,
    /// Ice/frost damage resistance fraction.
    pub ice_resist: f32,
    /// Lightning/shock damage resistance fraction.
    pub lightning_resist: f32,
    /// Poison/toxic damage resistance fraction.
    pub poison_resist: f32,
    /// Upper cap applied to any elemental/physical resistance (in `[0.0, 1.0]`).
    pub max_resist_cap: f32,
    /// Current poise remaining before the entity is staggered.
    pub poise: f32,
    /// Maximum poise capacity.
    pub max_poise: f32,
    /// Poise regenerated per second.
    pub poise_regen_rate: f32,
    /// Fraction of incoming damage converted into durability wear across slots.
    pub durability_loss_ratio: f32,
    /// Equipped armor slots.
    pub slots: Vec<ArmorSlot>,
}

impl Default for ArmorComponent {
    fn default() -> Self {
        Self {
            base_rating: 10.0,
            mitigation_mode: ArmorMitigationMode::default(),
            physical_resist: 0.0,
            fire_resist: 0.0,
            ice_resist: 0.0,
            lightning_resist: 0.0,
            poison_resist: 0.0,
            max_resist_cap: 0.85,
            poise: 50.0,
            max_poise: 50.0,
            poise_regen_rate: 12.0,
            durability_loss_ratio: 0.05,
            slots: Vec::new(),
        }
    }
}

impl ArmorComponent {
    /// Sums `base_rating` and the ratings of all unbroken equipped armor slots.
    pub fn total_rating(&self) -> f32 {
        let mut total = sanitize_non_negative(self.base_rating);
        for slot in &self.slots {
            if !slot.is_broken() {
                total += sanitize_non_negative(slot.rating);
            }
        }
        total
    }

    /// Returns total encumbrance weight of all equipped slots.
    pub fn total_weight(&self) -> f32 {
        self.slots
            .iter()
            .map(|slot| sanitize_non_negative(slot.weight))
            .sum()
    }

    /// Looks up the capped resistance fraction for `element_tag` (case-insensitive).
    ///
    /// Recognized tags: `"physical"`, `"fire"`, `"ice"`, `"lightning"`, `"poison"`.
    /// `"true"` damage always returns `0.0`.
    pub fn resistance_for(&self, element_tag: &str) -> f32 {
        let cap = sanitize_unit(self.max_resist_cap);
        let raw = match element_tag.to_ascii_lowercase().as_str() {
            "physical" => self.physical_resist,
            "fire" => self.fire_resist,
            "ice" | "frost" => self.ice_resist,
            "lightning" | "shock" => self.lightning_resist,
            "poison" | "toxic" => self.poison_resist,
            _ => 0.0,
        };
        if raw.is_finite() {
            raw.clamp(-1.0, cap)
        } else {
            0.0
        }
    }

    /// Computes mitigated damage after applying armor rating and elemental resistance.
    ///
    /// Damage tagged `"true"` bypasses all mitigation.
    pub fn mitigate_damage(&self, raw_damage: f32, element_tag: &str) -> f32 {
        let raw = sanitize_non_negative(raw_damage);
        if raw == 0.0 || element_tag.eq_ignore_ascii_case("true") {
            return raw;
        }

        let rating = self.total_rating();
        let after_armor = match self.mitigation_mode {
            ArmorMitigationMode::Flat => (raw - rating).max(0.0),
            ArmorMitigationMode::Percentage => raw * (1.0 - rating.clamp(0.0, 1.0)),
            ArmorMitigationMode::Rating { scale } => {
                let s = sanitize_non_negative(scale);
                if s <= 0.0 {
                    raw
                } else {
                    raw * (s / (s + rating))
                }
            }
        };

        let resist = self.resistance_for(element_tag);
        (after_armor * (1.0 - resist)).max(0.0)
    }

    /// Applies durability wear across all equipped slots based on incoming damage.
    pub fn apply_wear(&mut self, incoming_damage: f32) {
        let wear = sanitize_non_negative(incoming_damage)
            * sanitize_non_negative(self.durability_loss_ratio);
        if wear <= 0.0 {
            return;
        }
        for slot in &mut self.slots {
            if slot.max_durability > 0.0 && slot.durability > 0.0 {
                slot.durability = (slot.durability - wear).max(0.0);
            }
        }
    }

    /// Subtracts poise damage and returns `true` if poise breaks (stagger triggered).
    pub fn apply_poise_damage(&mut self, amount: f32) -> bool {
        let dmg = sanitize_non_negative(amount);
        if dmg <= 0.0 || self.max_poise <= 0.0 {
            return false;
        }
        let was_above_zero = self.poise > 0.0;
        self.poise = (self.poise - dmg).max(0.0);
        was_above_zero && self.poise <= 0.0
    }

    /// Regenerates poise over time.
    pub fn tick(&mut self, dt: f32) {
        let delta = sanitize_non_negative(dt);
        if delta == 0.0 || self.poise_regen_rate <= 0.0 {
            return;
        }
        let max_p = sanitize_non_negative(self.max_poise);
        self.poise = (self.poise + sanitize_non_negative(self.poise_regen_rate) * delta).min(max_p);
    }

    /// Equips or replaces an armor slot matching `slot.name`.
    pub fn equip_slot(&mut self, slot: ArmorSlot) {
        if let Some(existing) = self.slots.iter_mut().find(|s| s.name == slot.name) {
            *existing = slot;
        } else {
            self.slots.push(slot);
        }
    }

    /// Removes and returns an equipped armor slot by name.
    pub fn remove_slot(&mut self, name: &str) -> Option<ArmorSlot> {
        let idx = self.slots.iter().position(|s| s.name == name)?;
        Some(self.slots.remove(idx))
    }

    /// Repairs all equipped armor slots by up to `amount` durability each.
    pub fn repair_all(&mut self, amount: f32) {
        let add = sanitize_non_negative(amount);
        for slot in &mut self.slots {
            if slot.max_durability > 0.0 {
                slot.durability = (slot.durability + add).min(slot.max_durability);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 4. StatusEffectComponent
// ---------------------------------------------------------------------------

/// Archetypes of temporary combat status effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StatusKind {
    /// Periodic fire damage over time.
    #[default]
    Burn,
    /// Chilled/frozen movement reduction or lock.
    Freeze,
    /// Electrical stun or amplified damage debuff.
    Shock,
    /// Periodic toxic damage over time.
    Poison,
    /// Periodic physical bleed damage over time.
    Bleed,
    /// Prevents actions and movement temporarily.
    Stun,
    /// Reduces movement speed.
    Slow,
    /// Prevents casting abilities.
    Silence,
    /// Periodic healing over time.
    Regen,
    /// Increases movement/action speed.
    Haste,
}

/// Runtime state of a single active status effect on an entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveStatus {
    /// Unique identifier within the owning [`StatusEffectComponent`].
    pub id: u64,
    /// Kind of status effect.
    pub kind: StatusKind,
    /// Full configured duration in seconds.
    pub duration: f32,
    /// Remaining lifetime in seconds.
    pub remaining: f32,
    /// Seconds between periodic ticks (0 for continuous non-ticking effects).
    pub tick_interval: f32,
    /// Countdown until the next periodic tick.
    pub tick_timer: f32,
    /// Per-stack strength of the effect.
    pub magnitude: f32,
    /// Current stack count.
    pub stacks: u32,
    /// Maximum allowable stacks for this instance.
    pub max_stacks: u32,
    /// Optional source entity ID.
    pub source_id: Option<u64>,
    /// Whether this effect can be cleansed/dispelled.
    pub dispellable: bool,
}

/// Event emitted by [`StatusEffectComponent::tick`] when a status ticks or expires.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StatusTickEvent {
    /// ID of the active status instance.
    pub id: u64,
    /// Status archetype.
    pub kind: StatusKind,
    /// Total magnitude (`magnitude * stacks`) for this tick.
    pub magnitude: f32,
    /// Stack count at the time of the event.
    pub stacks: u32,
    /// `true` if the status expired on this update.
    pub expired: bool,
}

/// Component tracking active temporary status effects, periodic ticks, stacking,
/// and status immunities.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusEffectComponent {
    /// Currently active status instances.
    pub effects: Vec<ActiveStatus>,
    /// Status kinds that this entity is completely immune to.
    pub immunities: Vec<StatusKind>,
    /// Global multiplier applied to incoming effect durations (tenacity/vulnerability).
    pub duration_multiplier: f32,
    /// Maximum number of simultaneous active effect entries.
    pub max_active_effects: usize,
    /// Monotonic counter for assigning unique status IDs.
    pub next_effect_id: u64,
}

impl Default for StatusEffectComponent {
    fn default() -> Self {
        Self {
            effects: Vec::new(),
            immunities: Vec::new(),
            duration_multiplier: 1.0,
            max_active_effects: 32,
            next_effect_id: 1,
        }
    }
}

impl StatusEffectComponent {
    /// Applies or stacks a status effect.
    ///
    /// Returns the ID of the created or updated status, or `None` if immune or at capacity.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_effect(
        &mut self,
        kind: StatusKind,
        duration: f32,
        magnitude: f32,
        tick_interval: f32,
        max_stacks: u32,
        source_id: Option<u64>,
        dispellable: bool,
    ) -> Option<u64> {
        if self.is_immune(kind) {
            return None;
        }
        let scaled_duration =
            sanitize_non_negative(duration) * sanitize_non_negative(self.duration_multiplier);
        let mag = sanitize_non_negative(magnitude);
        let interval = sanitize_non_negative(tick_interval);
        let cap = max_stacks.max(1);

        if let Some(existing) = self
            .effects
            .iter_mut()
            .find(|e| e.kind == kind && e.source_id == source_id)
        {
            existing.stacks = existing.stacks.saturating_add(1).min(cap);
            existing.max_stacks = cap;
            existing.remaining = existing.remaining.max(scaled_duration);
            existing.duration = existing.duration.max(scaled_duration);
            existing.magnitude = existing.magnitude.max(mag);
            return Some(existing.id);
        }

        if self.effects.len() >= self.max_active_effects {
            return None;
        }

        let id = self.next_effect_id;
        self.next_effect_id = self.next_effect_id.saturating_add(1);
        self.effects.push(ActiveStatus {
            id,
            kind,
            duration: scaled_duration,
            remaining: scaled_duration,
            tick_interval: interval,
            tick_timer: interval,
            magnitude: mag,
            stacks: 1,
            max_stacks: cap,
            source_id,
            dispellable,
        });
        Some(id)
    }

    /// Removes a specific status effect by its unique ID.
    pub fn remove_effect(&mut self, id: u64) -> bool {
        if let Some(idx) = self.effects.iter().position(|e| e.id == id) {
            self.effects.remove(idx);
            true
        } else {
            false
        }
    }

    /// Dispels all dispellable effects, optionally filtered to a single [`StatusKind`].
    ///
    /// Returns the number of removed effects.
    pub fn dispel_all(&mut self, kind_filter: Option<StatusKind>) -> usize {
        let before = self.effects.len();
        self.effects.retain(|e| {
            if !e.dispellable {
                return true;
            }
            match kind_filter {
                Some(target) => e.kind != target,
                None => false,
            }
        });
        before - self.effects.len()
    }

    /// Returns `true` if at least one active effect of `kind` is present.
    pub fn has_status(&self, kind: StatusKind) -> bool {
        self.effects.iter().any(|e| e.kind == kind)
    }

    /// Returns `true` if this component is immune to `kind`.
    pub fn is_immune(&self, kind: StatusKind) -> bool {
        self.immunities.contains(&kind)
    }

    /// Grants immunity to `kind` (idempotent).
    pub fn add_immunity(&mut self, kind: StatusKind) {
        if !self.immunities.contains(&kind) {
            self.immunities.push(kind);
        }
    }

    /// Revokes immunity to `kind`. Returns `true` if it was previously present.
    pub fn remove_immunity(&mut self, kind: StatusKind) -> bool {
        if let Some(idx) = self.immunities.iter().position(|&k| k == kind) {
            self.immunities.remove(idx);
            true
        } else {
            false
        }
    }

    /// Sums `magnitude * stacks` across all active instances of `kind`.
    pub fn total_magnitude(&self, kind: StatusKind) -> f32 {
        self.effects
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.magnitude * e.stacks as f32)
            .sum()
    }

    /// Returns `true` if the entity is afflicted by hard crowd control (`Stun` or `Freeze`).
    pub fn is_crowd_controlled(&self) -> bool {
        self.effects
            .iter()
            .any(|e| matches!(e.kind, StatusKind::Stun | StatusKind::Freeze))
    }

    /// Advances all active status effects, emitting periodic tick and expiration events.
    pub fn tick(&mut self, dt: f32) -> Vec<StatusTickEvent> {
        let delta = sanitize_non_negative(dt);
        let mut events = Vec::new();
        if delta == 0.0 {
            return events;
        }

        let mut i = 0;
        while i < self.effects.len() {
            let effect = &mut self.effects[i];
            let step = delta.min(effect.remaining);
            effect.remaining = (effect.remaining - delta).max(0.0);

            if effect.tick_interval > 0.0 {
                effect.tick_timer -= step;
                while effect.tick_timer <= 0.0 {
                    events.push(StatusTickEvent {
                        id: effect.id,
                        kind: effect.kind,
                        magnitude: effect.magnitude * effect.stacks as f32,
                        stacks: effect.stacks,
                        expired: false,
                    });
                    effect.tick_timer += effect.tick_interval;
                }
            }

            if effect.remaining <= 0.0 {
                let expired = self.effects.remove(i);
                events.push(StatusTickEvent {
                    id: expired.id,
                    kind: expired.kind,
                    magnitude: 0.0,
                    stacks: expired.stacks,
                    expired: true,
                });
            } else {
                i += 1;
            }
        }

        events
    }

    /// Returns the number of currently active status effects.
    #[inline]
    pub fn active_count(&self) -> usize {
        self.effects.len()
    }
}

// ---------------------------------------------------------------------------
// 5. BuffStackComponent
// ---------------------------------------------------------------------------

/// Operation used when combining a buff entry into a base stat value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BuffOp {
    /// Adds `value_per_stack * stacks` to the stat.
    #[default]
    Add,
    /// Multiplies the stat by `1.0 + value_per_stack * stacks`.
    Multiply,
    /// Overrides the stat with `value_per_stack` (last active override wins).
    Override,
}

/// A single stackable stat buff or debuff entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuffEntry {
    /// Unique buff identifier key.
    pub key: String,
    /// Name of the stat affected (e.g. `"attack_damage"`, `"move_speed"`).
    pub stat_name: String,
    /// Mathematical operation applied to the stat.
    pub op: BuffOp,
    /// Contribution per stack.
    pub value_per_stack: f32,
    /// Current number of stacks.
    pub stacks: u32,
    /// Maximum number of stacks allowed.
    pub max_stacks: u32,
    /// Duration per refresh or stack decay in seconds.
    pub duration: f32,
    /// Remaining lifetime in seconds.
    pub remaining: f32,
    /// When `true`, expiration removes one stack and refreshes `remaining` instead of dropping all.
    pub decay_one_by_one: bool,
    /// Optional source entity ID for bulk removal.
    pub source_id: Option<u64>,
}

/// Component holding stackable stat buffs and debuffs with deterministic evaluation
/// order (`Add`, then `Multiply`, then `Override`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuffStackComponent {
    /// Active buff entries.
    pub buffs: Vec<BuffEntry>,
    /// Maximum number of distinct buff keys allowed simultaneously.
    pub max_entries: usize,
}

impl Default for BuffStackComponent {
    fn default() -> Self {
        Self {
            buffs: Vec::new(),
            max_entries: 64,
        }
    }
}

impl BuffStackComponent {
    /// Adds a new buff entry or merges stacks into an existing entry with the same `key`.
    ///
    /// Returns `true` if the entry was added or merged, `false` if rejected at capacity.
    pub fn add_buff(&mut self, mut entry: BuffEntry) -> bool {
        entry.max_stacks = entry.max_stacks.max(1);
        entry.stacks = entry.stacks.max(1).min(entry.max_stacks);
        entry.duration = sanitize_non_negative(entry.duration);
        entry.remaining = sanitize_non_negative(entry.remaining).max(entry.duration);

        if let Some(existing) = self.buffs.iter_mut().find(|b| b.key == entry.key) {
            existing.stacks = existing
                .stacks
                .saturating_add(entry.stacks)
                .min(existing.max_stacks);
            existing.remaining = existing.remaining.max(entry.duration);
            existing.duration = existing.duration.max(entry.duration);
            return true;
        }

        if self.buffs.len() >= self.max_entries {
            return false;
        }
        self.buffs.push(entry);
        true
    }

    /// Adds `stacks_to_add` to an existing buff entry and returns its new stack count.
    pub fn add_stack(&mut self, key: &str, stacks_to_add: u32, refresh_duration: bool) -> u32 {
        if let Some(existing) = self.buffs.iter_mut().find(|b| b.key == key) {
            existing.stacks = existing
                .stacks
                .saturating_add(stacks_to_add)
                .min(existing.max_stacks);
            if refresh_duration {
                existing.remaining = existing.duration;
            }
            existing.stacks
        } else {
            0
        }
    }

    /// Removes and returns a buff entry by `key`.
    pub fn remove_buff(&mut self, key: &str) -> Option<BuffEntry> {
        let idx = self.buffs.iter().position(|b| b.key == key)?;
        Some(self.buffs.remove(idx))
    }

    /// Returns a reference to the buff entry with `key`, if present.
    pub fn get_buff(&self, key: &str) -> Option<&BuffEntry> {
        self.buffs.iter().find(|b| b.key == key)
    }

    /// Returns the current stack count for `key`, or `0` if absent.
    pub fn stacks_of(&self, key: &str) -> u32 {
        self.get_buff(key).map(|b| b.stacks).unwrap_or(0)
    }

    /// Evaluates a stat value after applying all active buffs targeting `stat_name`.
    ///
    /// Application order is strictly: additive bonuses, then multiplicative factors
    /// (`1.0 + value_per_stack * stacks`), then any override value.
    pub fn evaluate_stat(&self, stat_name: &str, base_value: f32) -> f32 {
        let mut additive = 0.0f32;
        let mut multiplier = 1.0f32;
        let mut override_val: Option<f32> = None;

        for buff in &self.buffs {
            if buff.stat_name != stat_name || buff.stacks == 0 {
                continue;
            }
            let total = buff.value_per_stack * buff.stacks as f32;
            match buff.op {
                BuffOp::Add => additive += total,
                BuffOp::Multiply => multiplier *= 1.0 + total,
                BuffOp::Override => override_val = Some(buff.value_per_stack),
            }
        }

        if let Some(ov) = override_val {
            ov
        } else {
            (base_value + additive) * multiplier
        }
    }

    /// Advances all buff timers and returns the keys of buffs that fully expired.
    pub fn tick(&mut self, dt: f32) -> Vec<String> {
        let delta = sanitize_non_negative(dt);
        let mut expired_keys = Vec::new();
        if delta == 0.0 {
            return expired_keys;
        }

        let mut i = 0;
        while i < self.buffs.len() {
            let buff = &mut self.buffs[i];
            buff.remaining -= delta;
            if buff.remaining <= 0.0 {
                if buff.decay_one_by_one && buff.stacks > 1 {
                    buff.stacks -= 1;
                    buff.remaining = buff.duration;
                    i += 1;
                } else {
                    expired_keys.push(self.buffs.remove(i).key);
                }
            } else {
                i += 1;
            }
        }
        expired_keys
    }

    /// Removes all buffs originating from `source_id`. Returns the count removed.
    pub fn clear_by_source(&mut self, source_id: u64) -> usize {
        let before = self.buffs.len();
        self.buffs.retain(|b| b.source_id != Some(source_id));
        before - self.buffs.len()
    }

    /// Removes all active buffs.
    pub fn clear_all(&mut self) {
        self.buffs.clear();
    }

    /// Returns the number of active buff entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.buffs.len()
    }

    /// Returns `true` if there are no active buffs.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buffs.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 6. DamageZoneComponent
// ---------------------------------------------------------------------------

/// Geometric volume shape for a [`DamageZoneComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ZoneShape {
    /// Sphere centered at `center` with `radius`.
    #[default]
    Sphere,
    /// Axis-aligned box centered at `center` with `half_extents`.
    Box,
    /// Vertical cylinder centered at `center` with `radius` and total `height`.
    Cylinder,
}

/// Area-of-effect damage zone supporting sphere/box/cylinder containment checks,
/// distance falloff, tick cadence, team filtering, per-target hit caps, and lifetime.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DamageZoneComponent {
    /// Volume shape used for containment queries.
    pub shape: ZoneShape,
    /// World-space center of the damage zone.
    pub center: Vec3,
    /// Radius for [`ZoneShape::Sphere`] and [`ZoneShape::Cylinder`].
    pub radius: f32,
    /// Half-extents along X, Y, Z for [`ZoneShape::Box`].
    pub half_extents: Vec3,
    /// Total vertical height for [`ZoneShape::Cylinder`].
    pub height: f32,
    /// Damage dealt per tick pulse before distance falloff.
    pub damage_per_tick: f32,
    /// Seconds between damage pulses.
    pub tick_interval: f32,
    /// Countdown until the next damage pulse.
    pub tick_timer: f32,
    /// Damage type label (e.g. `"fire"`, `"poison"`, `"physical"`).
    pub damage_type: String,
    /// Whether the zone harms entities on the same team as `owner_team`.
    pub friendly_fire: bool,
    /// Team identifier owning this zone.
    pub owner_team: u32,
    /// Optional owning entity ID.
    pub owner_id: Option<u64>,
    /// Whether the zone is currently active and pulsing.
    pub active: bool,
    /// Optional lifetime in seconds (`None` means permanent).
    pub lifetime: Option<f32>,
    /// Elapsed active time in seconds.
    pub elapsed: f32,
    /// When `true`, damage scales down with distance from `center`.
    pub falloff_enabled: bool,
    /// Minimum damage multiplier at the outer edge when falloff is enabled.
    pub min_falloff_multiplier: f32,
    /// Optional cap on how many times a single target can be damaged by this zone.
    pub max_hits_per_target: Option<u32>,
    /// Per-target hit count map (ordered for deterministic serialization).
    pub hit_counts: BTreeMap<u64, u32>,
    /// Entity IDs currently tracked as inside the zone.
    pub occupants: Vec<u64>,
}

impl Default for DamageZoneComponent {
    fn default() -> Self {
        Self {
            shape: ZoneShape::Sphere,
            center: Vec3::ZERO,
            radius: 5.0,
            half_extents: Vec3::splat(3.0),
            height: 4.0,
            damage_per_tick: 10.0,
            tick_interval: 0.5,
            tick_timer: 0.5,
            damage_type: "fire".to_string(),
            friendly_fire: false,
            owner_team: 0,
            owner_id: None,
            active: true,
            lifetime: None,
            elapsed: 0.0,
            falloff_enabled: false,
            min_falloff_multiplier: 0.25,
            max_hits_per_target: None,
            hit_counts: BTreeMap::new(),
            occupants: Vec::new(),
        }
    }
}

impl DamageZoneComponent {
    /// Returns `true` if `point` lies inside the configured zone shape.
    pub fn contains_point(&self, point: Vec3) -> bool {
        let d = point - self.center;
        match self.shape {
            ZoneShape::Sphere => {
                let r = sanitize_non_negative(self.radius);
                d.length_squared() <= r * r
            }
            ZoneShape::Box => {
                d.x.abs() <= sanitize_non_negative(self.half_extents.x)
                    && d.y.abs() <= sanitize_non_negative(self.half_extents.y)
                    && d.z.abs() <= sanitize_non_negative(self.half_extents.z)
            }
            ZoneShape::Cylinder => {
                let r = sanitize_non_negative(self.radius);
                let half_h = sanitize_non_negative(self.height) * 0.5;
                let radial_sq = d.x * d.x + d.z * d.z;
                radial_sq <= r * r && d.y.abs() <= half_h
            }
        }
    }

    /// Computes the linear distance falloff multiplier in `[min_falloff_multiplier, 1.0]`.
    pub fn falloff_multiplier(&self, point: Vec3) -> f32 {
        if !self.falloff_enabled {
            return 1.0;
        }
        let min_m = sanitize_unit(self.min_falloff_multiplier);
        let d = point - self.center;
        let t = match self.shape {
            ZoneShape::Sphere => {
                let r = sanitize_non_negative(self.radius);
                if r <= 0.0 {
                    0.0
                } else {
                    (d.length() / r).clamp(0.0, 1.0)
                }
            }
            ZoneShape::Cylinder => {
                let r = sanitize_non_negative(self.radius);
                if r <= 0.0 {
                    0.0
                } else {
                    ((d.x * d.x + d.z * d.z).sqrt() / r).clamp(0.0, 1.0)
                }
            }
            ZoneShape::Box => {
                let hx = sanitize_non_negative(self.half_extents.x);
                let hy = sanitize_non_negative(self.half_extents.y);
                let hz = sanitize_non_negative(self.half_extents.z);
                let nx = if hx > 0.0 { d.x.abs() / hx } else { 0.0 };
                let ny = if hy > 0.0 { d.y.abs() / hy } else { 0.0 };
                let nz = if hz > 0.0 { d.z.abs() / hz } else { 0.0 };
                nx.max(ny).max(nz).clamp(0.0, 1.0)
            }
        };
        1.0 - (1.0 - min_m) * t
    }

    /// Computes the effective damage at `point` including distance falloff.
    pub fn compute_damage_at(&self, point: Vec3) -> f32 {
        sanitize_non_negative(self.damage_per_tick) * self.falloff_multiplier(point)
    }

    /// Tracks an entity entering the zone. Returns `true` if newly added.
    pub fn enter(&mut self, entity_id: u64) -> bool {
        if self.occupants.contains(&entity_id) {
            return false;
        }
        self.occupants.push(entity_id);
        true
    }

    /// Removes an entity leaving the zone. Returns `true` if it was present.
    pub fn exit(&mut self, entity_id: u64) -> bool {
        if let Some(idx) = self.occupants.iter().position(|&id| id == entity_id) {
            self.occupants.remove(idx);
            true
        } else {
            false
        }
    }

    /// Advances the zone elapsed time and tick timer.
    ///
    /// Returns `true` if a damage pulse triggered during this step.
    pub fn tick(&mut self, dt: f32) -> bool {
        let delta = sanitize_non_negative(dt);
        if delta == 0.0 || !self.active || self.is_expired() {
            return false;
        }

        self.elapsed += delta;
        if self.is_expired() {
            self.active = false;
            return false;
        }

        let interval = sanitize_non_negative(self.tick_interval);
        if interval <= 0.0 {
            return false;
        }

        self.tick_timer -= delta;
        if self.tick_timer <= 0.0 {
            self.tick_timer = interval;
            true
        } else {
            false
        }
    }

    /// Checks whether `entity_id` on `team` is eligible to be damaged by this zone.
    pub fn can_damage(&self, entity_id: u64, team: u32) -> bool {
        if !self.active || self.is_expired() {
            return false;
        }
        if !self.friendly_fire && team == self.owner_team && self.owner_id != None {
            return false;
        }
        if self.owner_id == Some(entity_id) && !self.friendly_fire {
            return false;
        }
        if let Some(cap) = self.max_hits_per_target {
            if self.hit_counts.get(&entity_id).copied().unwrap_or(0) >= cap {
                return false;
            }
        }
        true
    }

    /// Records a hit against `entity_id`. Returns `false` if the target reached `max_hits_per_target`.
    pub fn record_hit(&mut self, entity_id: u64) -> bool {
        let count = self.hit_counts.entry(entity_id).or_insert(0);
        if let Some(cap) = self.max_hits_per_target {
            if *count >= cap {
                return false;
            }
        }
        *count = count.saturating_add(1);
        true
    }

    /// Returns `true` if `lifetime` has been reached or exceeded.
    pub fn is_expired(&self) -> bool {
        match self.lifetime {
            Some(max_life) => self.elapsed >= sanitize_non_negative(max_life),
            None => false,
        }
    }

    /// Enables or disables the zone.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// Resets elapsed time, tick timer, hit counts, and tracked occupants.
    pub fn reset(&mut self) {
        self.elapsed = 0.0;
        self.tick_timer = sanitize_non_negative(self.tick_interval);
        self.hit_counts.clear();
        self.occupants.clear();
        self.active = true;
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn melee_swing_cycle_and_combo() {
        let mut w = MeleeWeaponComponent::default();
        assert!(w.can_attack());
        assert!(w.start_attack(MeleeAttackType::Light));
        assert_eq!(w.phase, MeleeSwingPhase::Windup);
        assert_eq!(w.combo_count, 1);

        // Advance into Active
        assert_eq!(w.tick(w.windup_duration), MeleeSwingPhase::Active);
        assert!(w.is_hitbox_active());
        assert!(w.register_hit(10));
        assert!(!w.register_hit(10)); // duplicate target rejected
        assert!(w.register_hit(11)); // cleave allowed

        // Finish swing
        assert_eq!(
            w.tick(w.active_duration + w.recovery_duration),
            MeleeSwingPhase::Idle
        );
        // Wait out cooldown while still inside combo window
        w.tick(w.cooldown);
        assert!(w.start_attack(MeleeAttackType::Heavy));
        assert_eq!(w.combo_count, 2);
        let expected = w.base_damage * w.heavy_multiplier * (1.0 + w.combo_damage_step);
        assert!((w.current_damage() - expected).abs() < 1e-4);

        // Arc check
        assert!(w.is_in_arc(Vec3::ZERO, Vec3::Z, Vec3::new(0.0, 0.0, 2.0)));
        assert!(!w.is_in_arc(Vec3::ZERO, Vec3::Z, Vec3::new(0.0, 0.0, -2.0)));
        assert!(!w.is_in_arc(Vec3::ZERO, Vec3::Z, Vec3::new(0.0, 0.0, 10.0)));
    }

    #[test]
    fn melee_serde_roundtrip() {
        let w = MeleeWeaponComponent::default();
        let json = serde_json::to_string(&w).unwrap();
        let back: MeleeWeaponComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(back.base_damage, w.base_damage);
        assert_eq!(back.max_combo, w.max_combo);
    }

    #[test]
    fn shield_parry_block_break_and_recharge() {
        let mut s = ShieldComponent {
            shield_type: ShieldType::Physical,
            current: 50.0,
            max_capacity: 50.0,
            recharge_rate: 20.0,
            recharge_delay: 1.0,
            block_angle_deg: 120.0,
            block_efficiency: 1.0,
            parry_window: 0.25,
            break_stun_duration: 1.0,
            ..Default::default()
        };

        // Physical shield requires raising block
        let r0 = s.absorb_damage(20.0, 0.0);
        assert_eq!(r0.absorbed, 0.0);
        assert_eq!(r0.overflow, 20.0);

        // Parry while inside parry window
        assert!(s.raise_block());
        assert!(s.is_parry_active());
        let rp = s.absorb_damage(30.0, 10.0);
        assert!(rp.parried);
        assert_eq!(rp.overflow, 0.0);
        assert_eq!(s.current, 50.0);

        // Behind block arc bypasses shield
        let rb = s.absorb_damage(15.0, 120.0);
        assert_eq!(rb.absorbed, 0.0);
        assert_eq!(rb.overflow, 15.0);

        // Break shield with heavy hit
        let rbrk = s.absorb_damage(70.0, 0.0);
        assert!(rbrk.broke);
        assert_eq!(rbrk.absorbed, 50.0);
        assert_eq!(rbrk.overflow, 20.0);
        assert!(s.is_broken);

        // Delay elapses then regenerates and clears break
        s.tick(1.0);
        s.tick(1.0);
        assert!((s.current - 20.0).abs() < 1e-4);
        assert!(!s.is_broken);
    }

    #[test]
    fn shield_serde_roundtrip() {
        let s = ShieldComponent::default();
        let json = serde_json::to_string(&s).unwrap();
        let back: ShieldComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(back.max_capacity, s.max_capacity);
        assert_eq!(back.shield_type, s.shield_type);
    }

    #[test]
    fn armor_mitigation_slots_and_poise() {
        let mut a = ArmorComponent {
            base_rating: 50.0,
            mitigation_mode: ArmorMitigationMode::Rating { scale: 100.0 },
            fire_resist: 0.5,
            max_resist_cap: 0.85,
            poise: 40.0,
            max_poise: 40.0,
            poise_regen_rate: 10.0,
            durability_loss_ratio: 0.1,
            ..Default::default()
        };
        a.equip_slot(ArmorSlot {
            name: "chest".to_string(),
            rating: 50.0,
            durability: 100.0,
            max_durability: 100.0,
            weight: 12.5,
        });
        assert_eq!(a.total_rating(), 100.0);
        assert_eq!(a.total_weight(), 12.5);

        // 100 rating at scale 100 halves damage; 50% fire resist halves again
        let fire_dmg = a.mitigate_damage(100.0, "fire");
        assert!((fire_dmg - 25.0).abs() < 1e-4);

        // True damage ignores armor and resistance
        assert_eq!(a.mitigate_damage(100.0, "true"), 100.0);

        // Poise break & regen
        assert!(!a.apply_poise_damage(20.0));
        assert!(a.apply_poise_damage(25.0));
        a.tick(2.0);
        assert!((a.poise - 20.0).abs() < 1e-4);

        // Wear and repair
        a.apply_wear(100.0);
        assert!((a.slots[0].durability - 90.0).abs() < 1e-4);
        a.repair_all(50.0);
        assert_eq!(a.slots[0].durability, 100.0);
    }

    #[test]
    fn armor_serde_roundtrip() {
        let a = ArmorComponent::default();
        let json = serde_json::to_string(&a).unwrap();
        let back: ArmorComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(back.base_rating, a.base_rating);
    }

    #[test]
    fn status_effect_stacking_tick_and_dispel() {
        let mut s = StatusEffectComponent::default();
        s.add_immunity(StatusKind::Freeze);
        assert!(
            s.apply_effect(StatusKind::Freeze, 3.0, 0.0, 0.0, 1, None, true)
                .is_none()
        );

        let id1 = s
            .apply_effect(StatusKind::Burn, 2.0, 5.0, 0.5, 3, Some(1), true)
            .unwrap();
        let id2 = s
            .apply_effect(StatusKind::Burn, 2.0, 5.0, 0.5, 3, Some(1), true)
            .unwrap();
        assert_eq!(id1, id2);
        assert_eq!(s.total_magnitude(StatusKind::Burn), 10.0);

        let events = s.tick(1.0);
        let tick_sum: f32 = events
            .iter()
            .filter(|e| !e.expired)
            .map(|e| e.magnitude)
            .sum();
        assert!((tick_sum - 20.0).abs() < 1e-4);

        // Non-dispellable stun survives dispel
        s.apply_effect(StatusKind::Stun, 1.5, 1.0, 0.0, 1, None, false);
        assert!(s.is_crowd_controlled());
        assert_eq!(s.dispel_all(None), 1);
        assert_eq!(s.active_count(), 1);
        assert!(s.has_status(StatusKind::Stun));
    }

    #[test]
    fn status_serde_roundtrip() {
        let mut s = StatusEffectComponent::default();
        s.apply_effect(StatusKind::Poison, 5.0, 3.0, 1.0, 5, Some(7), true);
        let json = serde_json::to_string(&s).unwrap();
        let back: StatusEffectComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(back.active_count(), 1);
    }

    #[test]
    fn buff_stack_eval_and_decay() {
        let mut b = BuffStackComponent::default();
        assert!(b.add_buff(BuffEntry {
            key: "rage".to_string(),
            stat_name: "damage".to_string(),
            op: BuffOp::Add,
            value_per_stack: 10.0,
            stacks: 2,
            max_stacks: 5,
            duration: 2.0,
            remaining: 2.0,
            decay_one_by_one: true,
            source_id: Some(1),
        }));
        assert!(b.add_buff(BuffEntry {
            key: "frenzy".to_string(),
            stat_name: "damage".to_string(),
            op: BuffOp::Multiply,
            value_per_stack: 0.25,
            stacks: 2,
            max_stacks: 3,
            duration: 1.0,
            remaining: 1.0,
            decay_one_by_one: false,
            source_id: Some(2),
        }));

        // (100 + 20) * (1 + 0.5) = 180
        assert!((b.evaluate_stat("damage", 100.0) - 180.0).abs() < 1e-4);

        let expired = b.tick(1.5);
        assert_eq!(expired, vec!["frenzy".to_string()]);
        assert_eq!(b.stacks_of("rage"), 2);

        // Decays one stack instead of expiring completely
        let expired2 = b.tick(0.6);
        assert!(expired2.is_empty());
        assert_eq!(b.stacks_of("rage"), 1);
    }

    #[test]
    fn buff_serde_roundtrip() {
        let mut b = BuffStackComponent::default();
        b.add_buff(BuffEntry {
            key: "haste".to_string(),
            stat_name: "speed".to_string(),
            op: BuffOp::Multiply,
            value_per_stack: 0.1,
            stacks: 1,
            max_stacks: 3,
            duration: 4.0,
            remaining: 4.0,
            decay_one_by_one: false,
            source_id: None,
        });
        let json = serde_json::to_string(&b).unwrap();
        let back: BuffStackComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(back.len(), 1);
    }

    #[test]
    fn damage_zone_shapes_falloff_and_caps() {
        let mut z = DamageZoneComponent {
            shape: ZoneShape::Cylinder,
            center: Vec3::ZERO,
            radius: 10.0,
            height: 4.0,
            damage_per_tick: 20.0,
            tick_interval: 0.5,
            tick_timer: 0.5,
            owner_team: 1,
            owner_id: Some(99),
            lifetime: Some(2.0),
            falloff_enabled: true,
            min_falloff_multiplier: 0.25,
            max_hits_per_target: Some(2),
            ..Default::default()
        };

        assert!(z.contains_point(Vec3::new(5.0, 1.0, 0.0)));
        assert!(!z.contains_point(Vec3::new(5.0, 3.0, 0.0)));
        assert!((z.compute_damage_at(Vec3::ZERO) - 20.0).abs() < 1e-4);
        assert!((z.compute_damage_at(Vec3::new(10.0, 0.0, 0.0)) - 5.0).abs() < 1e-4);

        assert!(!z.can_damage(99, 1));
        assert!(z.can_damage(42, 2));
        assert!(z.record_hit(42));
        assert!(z.record_hit(42));
        assert!(!z.record_hit(42));
        assert!(!z.can_damage(42, 2));

        assert!(z.tick(0.5));
        assert!(!z.tick(0.2));
        z.tick(1.5);
        assert!(z.is_expired());
        assert!(!z.active);
    }

    #[test]
    fn damage_zone_serde_roundtrip() {
        let mut z = DamageZoneComponent::default();
        z.record_hit(42);
        let json = serde_json::to_string(&z).unwrap();
        let back: DamageZoneComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(back.hit_counts.get(&42), Some(&1));
    }
}
