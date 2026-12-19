//! ECS component for breakable/destructible entities with durability, impact force
//! thresholding, shatter state transitions, and debris spawn descriptors.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Structural integrity state of a [`BreakableComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ShatterState {
    /// Undamaged or above the cracked durability ratio.
    #[default]
    Intact,
    /// Damaged to or below `cracked_ratio`, but still intact.
    Cracked,
    /// Durability depleted and broken into debris.
    Shattered,
}

/// Authored descriptor for a single debris piece emitted when shattering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebrisSpawnDesc {
    /// Asset/prefab identifier for the debris mesh or entity.
    pub prefab_id: String,
    /// Local-space offset relative to the breakable entity's world origin.
    pub local_offset: Vec3,
    /// Base linear velocity impulse applied on spawn (world space).
    pub velocity_bias: Vec3,
    /// Base angular velocity in radians/second applied on spawn.
    pub angular_velocity_bias: Vec3,
    /// Scale multiplier applied to the spawned debris entity.
    pub scale: Vec3,
    /// Mass of the debris piece in kilograms.
    pub mass: f32,
    /// Lifetime in seconds before despawning (`<= 0.0` means persistent).
    pub lifetime_secs: f32,
    /// Fraction in `[0.0, 1.0]` of the parent entity's velocity inherited on spawn.
    pub inherit_velocity: f32,
}

impl Default for DebrisSpawnDesc {
    fn default() -> Self {
        Self {
            prefab_id: String::new(),
            local_offset: Vec3::ZERO,
            velocity_bias: Vec3::ZERO,
            angular_velocity_bias: Vec3::ZERO,
            scale: Vec3::ONE,
            mass: 1.0,
            lifetime_secs: 8.0,
            inherit_velocity: 1.0,
        }
    }
}

impl DebrisSpawnDesc {
    /// Creates a new debris descriptor with the given prefab identifier and default physics values.
    pub fn with_prefab(prefab_id: impl Into<String>) -> Self {
        Self {
            prefab_id: prefab_id.into(),
            ..Self::default()
        }
    }

    /// Returns `true` if all vector and scalar values are finite, scale is positive, and mass is positive.
    pub fn is_valid(&self) -> bool {
        self.local_offset.is_finite()
            && self.velocity_bias.is_finite()
            && self.angular_velocity_bias.is_finite()
            && self.scale.is_finite()
            && self.scale.x > 0.0
            && self.scale.y > 0.0
            && self.scale.z > 0.0
            && self.mass.is_finite()
            && self.mass > 0.0
            && self.lifetime_secs.is_finite()
            && self.inherit_velocity.is_finite()
    }
}

/// Concrete world-space spawn instruction generated when a [`BreakableComponent`] shatters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DebrisSpawnInstance {
    /// Asset/prefab identifier for the debris piece.
    pub prefab_id: String,
    /// World-space spawn position.
    pub world_position: Vec3,
    /// Initial world-space linear velocity.
    pub linear_velocity: Vec3,
    /// Initial world-space angular velocity (rad/s).
    pub angular_velocity: Vec3,
    /// Scale multiplier applied to the spawned debris entity.
    pub scale: Vec3,
    /// Mass of the debris piece in kilograms.
    pub mass: f32,
    /// Lifetime in seconds before despawning (`<= 0.0` means persistent).
    pub lifetime_secs: f32,
}

/// Result returned by impact, damage, or shatter operations on a [`BreakableComponent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImpactOutcome {
    /// Damage actually subtracted from durability during this call.
    pub damage_applied: f32,
    /// `true` if the impact was ignored because its force was below `min_impact_force` or invalid.
    pub ignored_below_threshold: bool,
    /// State prior to the operation.
    pub previous_state: ShatterState,
    /// State after the operation.
    pub current_state: ShatterState,
    /// `true` if this specific call caused the transition into [`ShatterState::Shattered`].
    pub just_shattered: bool,
    /// World-space debris spawn instructions (non-empty only when `just_shattered` is `true`).
    pub debris: Vec<DebrisSpawnInstance>,
}

/// Component describing a breakable prop or structure.
///
/// Impacts whose force magnitude is strictly below [`Self::min_impact_force`] are ignored.
/// When an impact is accepted, its full force is subtracted from [`Self::durability`].
/// Once durability reaches `0.0`, the component transitions to [`ShatterState::Shattered`]
/// and emits [`DebrisSpawnInstance`] entries derived from [`Self::debris`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreakableComponent {
    /// Remaining durability (`>= 0.0`).
    pub durability: f32,
    /// Maximum/initial durability (`>= 0.0`).
    pub max_durability: f32,
    /// Minimum impact force required to deal damage (`>= 0.0`).
    pub min_impact_force: f32,
    /// Normalized durability ratio in `[0.0, 1.0]` at or below which state becomes [`ShatterState::Cracked`].
    pub cracked_ratio: f32,
    /// Current structural state.
    pub state: ShatterState,
    /// Debris templates spawned when the entity shatters.
    pub debris: Vec<DebrisSpawnDesc>,
    /// Additional outward/directional speed multiplier applied to debris upon shatter.
    pub impact_scatter_speed: f32,
    /// Total number of times this component has transitioned to [`ShatterState::Shattered`].
    pub shatter_count: u32,
    /// Magnitude of the last accepted impact force.
    pub last_impact_force: f32,
    /// World-space point of the last accepted impact, if any.
    pub last_impact_point: Option<Vec3>,
    /// Normalized direction of the last accepted impact (or [`Vec3::ZERO`]).
    pub last_impact_direction: Vec3,
    /// Seconds elapsed since entering [`ShatterState::Shattered`].
    pub time_since_shatter: f32,
}

impl Default for BreakableComponent {
    fn default() -> Self {
        Self {
            durability: 100.0,
            max_durability: 100.0,
            min_impact_force: 10.0,
            cracked_ratio: 0.5,
            state: ShatterState::Intact,
            debris: Vec::new(),
            impact_scatter_speed: 3.0,
            shatter_count: 0,
            last_impact_force: 0.0,
            last_impact_point: None,
            last_impact_direction: Vec3::ZERO,
            time_since_shatter: 0.0,
        }
    }
}

impl BreakableComponent {
    /// Creates a new intact breakable component with sanitized `max_durability` and `min_impact_force`.
    pub fn new(max_durability: f32, min_impact_force: f32) -> Self {
        let max_durability = sanitize_non_negative(max_durability);
        let min_impact_force = sanitize_non_negative(min_impact_force);
        let state = if max_durability <= 0.0 {
            ShatterState::Shattered
        } else {
            ShatterState::Intact
        };
        Self {
            durability: max_durability,
            max_durability,
            min_impact_force,
            state,
            ..Self::default()
        }
    }

    /// Builder method to configure [`Self::cracked_ratio`], clamped to `[0.0, 1.0]`.
    pub fn with_cracked_ratio(mut self, ratio: f32) -> Self {
        self.cracked_ratio = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.5
        };
        self
    }

    /// Builder method to configure [`Self::impact_scatter_speed`].
    pub fn with_impact_scatter_speed(mut self, speed: f32) -> Self {
        self.impact_scatter_speed = sanitize_non_negative(speed);
        self
    }

    /// Builder method to set the debris spawn descriptor list.
    pub fn with_debris(mut self, debris: Vec<DebrisSpawnDesc>) -> Self {
        self.debris = debris;
        self
    }

    /// Appends a debris descriptor to [`Self::debris`].
    pub fn add_debris(&mut self, desc: DebrisSpawnDesc) {
        self.debris.push(desc);
    }

    /// Returns remaining durability normalized to `[0.0, 1.0]`.
    pub fn durability_ratio(&self) -> f32 {
        if !self.max_durability.is_finite() || self.max_durability <= 0.0 {
            return 0.0;
        }
        if !self.durability.is_finite() || self.durability <= 0.0 {
            return 0.0;
        }
        (self.durability / self.max_durability).clamp(0.0, 1.0)
    }

    /// Returns `true` if [`Self::state`] is [`ShatterState::Intact`].
    pub fn is_intact(&self) -> bool {
        self.state == ShatterState::Intact
    }

    /// Returns `true` if [`Self::state`] is [`ShatterState::Cracked`].
    pub fn is_cracked(&self) -> bool {
        self.state == ShatterState::Cracked
    }

    /// Returns `true` if [`Self::state`] is [`ShatterState::Shattered`].
    pub fn is_shattered(&self) -> bool {
        self.state == ShatterState::Shattered
    }

    /// Applies a physical impact to the component.
    ///
    /// Impacts that are non-finite, non-positive, or strictly below [`Self::min_impact_force`]
    /// are ignored. Already-shattered components absorb no further damage and emit no debris.
    pub fn apply_impact(
        &mut self,
        force: f32,
        world_origin: Vec3,
        impact_point: Vec3,
        impact_direction: Vec3,
        parent_velocity: Vec3,
    ) -> ImpactOutcome {
        let previous_state = self.state;
        if self.state == ShatterState::Shattered {
            return ImpactOutcome {
                damage_applied: 0.0,
                ignored_below_threshold: false,
                previous_state,
                current_state: self.state,
                just_shattered: false,
                debris: Vec::new(),
            };
        }

        let threshold = sanitize_non_negative(self.min_impact_force);
        if !force.is_finite() || force <= 0.0 || force < threshold {
            return ImpactOutcome {
                damage_applied: 0.0,
                ignored_below_threshold: true,
                previous_state,
                current_state: self.state,
                just_shattered: false,
                debris: Vec::new(),
            };
        }

        let safe_dir = sanitize_vec3(impact_direction).normalize_or_zero();
        let safe_point = sanitize_vec3(impact_point);
        self.last_impact_force = force;
        self.last_impact_point = Some(safe_point);
        self.last_impact_direction = safe_dir;

        self.subtract_durability(
            force,
            previous_state,
            world_origin,
            safe_point,
            safe_dir,
            parent_velocity,
        )
    }

    /// Applies direct damage, bypassing [`Self::min_impact_force`].
    ///
    /// Useful for scripted destruction, fire, or decay damage.
    pub fn apply_damage(
        &mut self,
        damage: f32,
        world_origin: Vec3,
        parent_velocity: Vec3,
    ) -> ImpactOutcome {
        let previous_state = self.state;
        if self.state == ShatterState::Shattered || !damage.is_finite() || damage <= 0.0 {
            return ImpactOutcome {
                damage_applied: 0.0,
                ignored_below_threshold: false,
                previous_state,
                current_state: self.state,
                just_shattered: false,
                debris: Vec::new(),
            };
        }

        let safe_origin = sanitize_vec3(world_origin);
        self.last_impact_force = damage;
        self.last_impact_point = Some(safe_origin);
        self.last_impact_direction = Vec3::ZERO;

        self.subtract_durability(
            damage,
            previous_state,
            safe_origin,
            safe_origin,
            Vec3::ZERO,
            parent_velocity,
        )
    }

    /// Immediately shatters the component regardless of remaining durability or threshold.
    ///
    /// Returns an empty debris list if already shattered.
    pub fn force_shatter(
        &mut self,
        world_origin: Vec3,
        impact_point: Vec3,
        impact_direction: Vec3,
        parent_velocity: Vec3,
    ) -> ImpactOutcome {
        let previous_state = self.state;
        if self.state == ShatterState::Shattered {
            return ImpactOutcome {
                damage_applied: 0.0,
                ignored_below_threshold: false,
                previous_state,
                current_state: self.state,
                just_shattered: false,
                debris: Vec::new(),
            };
        }

        let safe_dir = sanitize_vec3(impact_direction).normalize_or_zero();
        let safe_point = sanitize_vec3(impact_point);
        let remaining = sanitize_non_negative(self.durability);
        self.last_impact_point = Some(safe_point);
        self.last_impact_direction = safe_dir;

        self.subtract_durability(
            remaining.max(0.0),
            previous_state,
            world_origin,
            safe_point,
            safe_dir,
            parent_velocity,
        )
    }

    /// Restores durability up to [`Self::max_durability`] if the component is not already shattered.
    ///
    /// Negative or non-finite repair amounts are ignored.
    pub fn repair(&mut self, amount: f32) {
        if self.state == ShatterState::Shattered || !amount.is_finite() || amount <= 0.0 {
            return;
        }
        let max_d = sanitize_non_negative(self.max_durability);
        self.durability = (sanitize_non_negative(self.durability) + amount).min(max_d);
        self.state = self.compute_non_shattered_state();
    }

    /// Resets durability and state back to intact (preserving [`Self::shatter_count`]).
    pub fn reset(&mut self) {
        let max_d = sanitize_non_negative(self.max_durability);
        self.durability = max_d;
        self.state = if max_d <= 0.0 {
            ShatterState::Shattered
        } else {
            ShatterState::Intact
        };
        self.last_impact_force = 0.0;
        self.last_impact_point = None;
        self.last_impact_direction = Vec3::ZERO;
        self.time_since_shatter = 0.0;
    }

    /// Advances internal timers. Increments [`Self::time_since_shatter`] when shattered.
    pub fn tick(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if self.state == ShatterState::Shattered {
            self.time_since_shatter += dt;
        }
    }

    /// Builds world-space [`DebrisSpawnInstance`] entries from [`Self::debris`].
    pub fn build_debris_instances(
        &self,
        world_origin: Vec3,
        impact_point: Vec3,
        impact_direction: Vec3,
        parent_velocity: Vec3,
    ) -> Vec<DebrisSpawnInstance> {
        let safe_origin = sanitize_vec3(world_origin);
        let safe_impact = sanitize_vec3(impact_point);
        let safe_dir = sanitize_vec3(impact_direction).normalize_or_zero();
        let safe_parent_vel = sanitize_vec3(parent_velocity);
        let scatter_speed = sanitize_non_negative(self.impact_scatter_speed);

        self.debris
            .iter()
            .map(|desc| {
                let offset = sanitize_vec3(desc.local_offset);
                let world_position = safe_origin + offset;
                let outward = (world_position - safe_impact).normalize_or_zero();
                let inherit = if desc.inherit_velocity.is_finite() {
                    desc.inherit_velocity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let bias = sanitize_vec3(desc.velocity_bias);
                let scatter_dir = (outward + safe_dir).normalize_or_zero();
                let linear_velocity =
                    safe_parent_vel * inherit + bias + scatter_dir * scatter_speed;

                DebrisSpawnInstance {
                    prefab_id: desc.prefab_id.clone(),
                    world_position,
                    linear_velocity,
                    angular_velocity: sanitize_vec3(desc.angular_velocity_bias),
                    scale: sanitize_vec3(desc.scale),
                    mass: sanitize_non_negative(desc.mass),
                    lifetime_secs: if desc.lifetime_secs.is_finite() {
                        desc.lifetime_secs
                    } else {
                        0.0
                    },
                }
            })
            .collect()
    }

    fn subtract_durability(
        &mut self,
        amount: f32,
        previous_state: ShatterState,
        world_origin: Vec3,
        impact_point: Vec3,
        impact_direction: Vec3,
        parent_velocity: Vec3,
    ) -> ImpactOutcome {
        let before = sanitize_non_negative(self.durability);
        let after = (before - amount).max(0.0);
        let applied = before - after;
        self.durability = after;

        if after <= 0.0 {
            self.state = ShatterState::Shattered;
            self.shatter_count = self.shatter_count.saturating_add(1);
            self.time_since_shatter = 0.0;
            let debris = self.build_debris_instances(
                world_origin,
                impact_point,
                impact_direction,
                parent_velocity,
            );
            ImpactOutcome {
                damage_applied: applied,
                ignored_below_threshold: false,
                previous_state,
                current_state: self.state,
                just_shattered: true,
                debris,
            }
        } else {
            self.state = self.compute_non_shattered_state();
            ImpactOutcome {
                damage_applied: applied,
                ignored_below_threshold: false,
                previous_state,
                current_state: self.state,
                just_shattered: false,
                debris: Vec::new(),
            }
        }
    }

    fn compute_non_shattered_state(&self) -> ShatterState {
        let ratio = self.durability_ratio();
        let cracked = if self.cracked_ratio.is_finite() {
            self.cracked_ratio.clamp(0.0, 1.0)
        } else {
            0.5
        };
        if ratio <= 0.0 {
            ShatterState::Shattered
        } else if ratio <= cracked {
            ShatterState::Cracked
        } else {
            ShatterState::Intact
        }
    }
}

#[inline]
fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn sanitize_vec3(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_breakable() -> BreakableComponent {
        BreakableComponent::new(100.0, 20.0)
            .with_cracked_ratio(0.5)
            .with_impact_scatter_speed(4.0)
            .with_debris(vec![
                DebrisSpawnDesc {
                    prefab_id: "crate_plank_a".into(),
                    local_offset: Vec3::new(0.5, 0.0, 0.0),
                    velocity_bias: Vec3::new(0.0, 2.0, 0.0),
                    angular_velocity_bias: Vec3::new(1.0, 0.0, 0.0),
                    scale: Vec3::ONE,
                    mass: 2.0,
                    lifetime_secs: 6.0,
                    inherit_velocity: 0.5,
                },
                DebrisSpawnDesc {
                    prefab_id: "crate_plank_b".into(),
                    local_offset: Vec3::new(-0.5, 0.0, 0.0),
                    velocity_bias: Vec3::ZERO,
                    angular_velocity_bias: Vec3::new(0.0, 2.0, 0.0),
                    scale: Vec3::splat(0.75),
                    mass: 1.5,
                    lifetime_secs: 4.0,
                    inherit_velocity: 1.0,
                },
            ])
    }

    #[test]
    fn default_component_is_intact_and_valid() {
        let comp = BreakableComponent::default();
        assert!(comp.is_intact());
        assert!(!comp.is_cracked());
        assert!(!comp.is_shattered());
        assert!((comp.durability_ratio() - 1.0).abs() < 1e-6);
        assert_eq!(comp.shatter_count, 0);
        assert!(comp.last_impact_point.is_none());
    }

    #[test]
    fn impact_below_threshold_is_ignored() {
        let mut comp = sample_breakable();
        let outcome = comp.apply_impact(
            19.99,
            Vec3::ZERO,
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::X,
            Vec3::ZERO,
        );
        assert!(outcome.ignored_below_threshold);
        assert_eq!(outcome.damage_applied, 0.0);
        assert_eq!(outcome.previous_state, ShatterState::Intact);
        assert_eq!(outcome.current_state, ShatterState::Intact);
        assert!(!outcome.just_shattered);
        assert!(outcome.debris.is_empty());
        assert_eq!(comp.durability, 100.0);
        assert!(comp.last_impact_point.is_none());
    }

    #[test]
    fn non_finite_and_negative_impacts_are_ignored() {
        let mut comp = sample_breakable();
        for bad_force in [0.0, -50.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let outcome =
                comp.apply_impact(bad_force, Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::ZERO);
            assert!(outcome.ignored_below_threshold);
            assert_eq!(outcome.damage_applied, 0.0);
            assert_eq!(comp.durability, 100.0);
        }
    }

    #[test]
    fn impact_at_threshold_transitions_to_cracked_then_shattered() {
        let mut comp = sample_breakable();
        let origin = Vec3::new(10.0, 0.0, 0.0);

        let first = comp.apply_impact(50.0, origin, origin, Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO);
        assert!(!first.ignored_below_threshold);
        assert!((first.damage_applied - 50.0).abs() < 1e-6);
        assert_eq!(first.previous_state, ShatterState::Intact);
        assert_eq!(first.current_state, ShatterState::Cracked);
        assert!(!first.just_shattered);
        assert!(first.debris.is_empty());
        assert!(comp.is_cracked());
        assert!((comp.last_impact_direction - Vec3::X).length() < 1e-6);

        let second = comp.apply_impact(
            75.0,
            origin,
            origin,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
        );
        assert!(!second.ignored_below_threshold);
        assert!((second.damage_applied - 50.0).abs() < 1e-6);
        assert_eq!(second.previous_state, ShatterState::Cracked);
        assert_eq!(second.current_state, ShatterState::Shattered);
        assert!(second.just_shattered);
        assert_eq!(second.debris.len(), 2);
        assert_eq!(comp.durability, 0.0);
        assert_eq!(comp.shatter_count, 1);

        // Plank A inherits 0.5 of parent velocity (0, 0, 1) + bias (0, 2, 0) + scatter (4, 0, 0).
        let plank_a = &second.debris[0];
        assert_eq!(plank_a.prefab_id, "crate_plank_a");
        assert!((plank_a.world_position - Vec3::new(10.5, 0.0, 0.0)).length() < 1e-5);
        assert!((plank_a.linear_velocity - Vec3::new(4.0, 2.0, 1.0)).length() < 1e-5);

        // Further impacts after shatter do nothing and emit no duplicate debris.
        let third = comp.apply_impact(100.0, origin, origin, Vec3::X, Vec3::ZERO);
        assert_eq!(third.damage_applied, 0.0);
        assert!(!third.just_shattered);
        assert!(third.debris.is_empty());
        assert_eq!(comp.shatter_count, 1);
    }

    #[test]
    fn direct_damage_bypasses_threshold() {
        let mut comp = BreakableComponent::new(30.0, 500.0);
        let outcome = comp.apply_damage(10.0, Vec3::ZERO, Vec3::ZERO);
        assert!(!outcome.ignored_below_threshold);
        assert!((outcome.damage_applied - 10.0).abs() < 1e-6);
        assert_eq!(comp.durability, 20.0);
    }

    #[test]
    fn force_shatter_works_once() {
        let mut comp = sample_breakable();
        let first = comp.force_shatter(Vec3::ZERO, Vec3::ZERO, Vec3::Y, Vec3::ZERO);
        assert!(first.just_shattered);
        assert_eq!(first.debris.len(), 2);
        assert!(comp.is_shattered());
        assert_eq!(comp.durability, 0.0);

        let second = comp.force_shatter(Vec3::ZERO, Vec3::ZERO, Vec3::Y, Vec3::ZERO);
        assert!(!second.just_shattered);
        assert!(second.debris.is_empty());
        assert_eq!(comp.shatter_count, 1);
    }

    #[test]
    fn repair_and_reset_behavior() {
        let mut comp = sample_breakable();
        comp.apply_damage(60.0, Vec3::ZERO, Vec3::ZERO);
        assert!(comp.is_cracked());

        comp.repair(25.0);
        assert_eq!(comp.durability, 65.0);
        assert!(comp.is_intact());

        // Repair clamps to max_durability and ignores negative/NaN.
        comp.repair(-10.0);
        comp.repair(f32::NAN);
        comp.repair(999.0);
        assert_eq!(comp.durability, 100.0);

        // Shattered components cannot be repaired; only reset restores them.
        comp.force_shatter(Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::ZERO);
        comp.tick(2.5);
        assert!((comp.time_since_shatter - 2.5).abs() < 1e-6);
        comp.repair(50.0);
        assert!(comp.is_shattered());
        assert_eq!(comp.durability, 0.0);

        comp.reset();
        assert!(comp.is_intact());
        assert_eq!(comp.durability, 100.0);
        assert_eq!(comp.time_since_shatter, 0.0);
        assert_eq!(comp.shatter_count, 1);
    }

    #[test]
    fn zero_max_durability_starts_shattered() {
        let comp = BreakableComponent::new(0.0, 5.0);
        assert!(comp.is_shattered());
        assert_eq!(comp.durability_ratio(), 0.0);
    }

    #[test]
    fn serde_round_trip_preserves_state() {
        let mut comp = sample_breakable();
        comp.apply_impact(
            60.0,
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::Z,
            Vec3::ZERO,
        );
        let json = serde_json::to_string(&comp).expect("serialize breakable component");
        let restored: BreakableComponent =
            serde_json::from_str(&json).expect("deserialize breakable component");
        assert_eq!(comp, restored);
    }

    #[test]
    fn debris_desc_validation() {
        let valid = DebrisSpawnDesc::with_prefab("shard");
        assert!(valid.is_valid());

        let mut bad_mass = valid.clone();
        bad_mass.mass = 0.0;
        assert!(!bad_mass.is_valid());

        let mut bad_scale = valid.clone();
        bad_scale.scale = Vec3::new(1.0, -1.0, 1.0);
        assert!(!bad_scale.is_valid());

        let mut nan_offset = valid;
        nan_offset.local_offset = Vec3::new(f32::NAN, 0.0, 0.0);
        assert!(!nan_offset.is_valid());
    }
}
