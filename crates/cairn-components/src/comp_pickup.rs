//! World pickup component with bob/spin animation, magnet pull, stack payload, and collection state.

use std::f32::consts::TAU;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Payload granted to a collector when a [`PickupComponent`] is picked up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickupPayload {
    /// Identifier of the collected item or resource.
    pub item_id: String,
    /// Number of units in the collected stack.
    pub quantity: u32,
}

/// Visual transform offset produced by the pickup's bob and spin animation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PickupVisualOffset {
    /// Vertical displacement in meters relative to the pickup's base position.
    pub bob_offset_y: f32,
    /// Yaw rotation angle in radians, normalized into `[0, TAU)`.
    pub spin_angle_rad: f32,
}

/// Result of advancing a [`PickupComponent`] by one simulation step.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PickupStepResult {
    /// Updated world position after any magnet pull movement.
    pub new_position: Vec3,
    /// Current bob and spin animation offset.
    pub visual: PickupVisualOffset,
    /// Whether the collector was within `magnet_radius` and actively pulling the pickup.
    pub magnet_active: bool,
    /// Whether the pickup is close enough to the collector to be collected.
    pub should_collect: bool,
    /// Whether a previously collected pickup respawned during this step.
    pub respawned: bool,
}

/// Component describing a collectible world item with idle animation and magnet pull behavior.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickupComponent {
    /// Identifier of the item or resource granted on collection.
    pub item_id: String,
    /// Number of units contained in this pickup stack.
    pub quantity: u32,
    /// Maximum allowed stack size when merging or setting quantities.
    pub max_stack: u32,
    /// Vertical half-amplitude of the sinusoidal bob animation in meters.
    pub bob_amplitude: f32,
    /// Frequency of the bob animation in cycles per second (Hz).
    pub bob_frequency: f32,
    /// Angular spin velocity around the vertical axis in radians per second.
    pub spin_speed_rad: f32,
    /// Accumulated animation time in seconds.
    pub anim_time: f32,
    /// Current spin angle in radians, wrapped into `[0, TAU)`.
    pub spin_angle_rad: f32,
    /// Distance in meters at which the pickup begins moving toward a collector.
    pub magnet_radius: f32,
    /// Linear pull speed in meters per second while magnetized.
    pub magnet_speed: f32,
    /// Distance in meters at which the pickup can be collected automatically.
    pub collect_radius: f32,
    /// Whether this pickup has already been collected.
    pub collected: bool,
    /// Optional respawn delay in seconds after collection (`None` means single-use).
    pub respawn_time: Option<f32>,
    /// Remaining time in seconds until respawn when `collected` is `true`.
    pub respawn_timer: f32,
}

impl Default for PickupComponent {
    fn default() -> Self {
        Self {
            item_id: String::new(),
            quantity: 1,
            max_stack: 99,
            bob_amplitude: 0.15,
            bob_frequency: 0.75,
            spin_speed_rad: 1.5,
            anim_time: 0.0,
            spin_angle_rad: 0.0,
            magnet_radius: 4.0,
            magnet_speed: 10.0,
            collect_radius: 0.5,
            collected: false,
            respawn_time: None,
            respawn_timer: 0.0,
        }
    }
}

impl PickupComponent {
    /// Creates a new pickup component for `item_id` with the given `quantity`.
    pub fn new(item_id: impl Into<String>, quantity: u32) -> Self {
        let mut comp = Self {
            item_id: item_id.into(),
            quantity,
            ..Self::default()
        };
        if quantity > comp.max_stack {
            comp.max_stack = quantity;
        }
        comp
    }

    /// Sets the maximum stack size, clamping to at least `1`.
    pub fn with_max_stack(mut self, max_stack: u32) -> Self {
        self.max_stack = max_stack.max(1);
        self.quantity = self.quantity.min(self.max_stack);
        self
    }

    /// Configures vertical bobbing amplitude (meters) and frequency (Hz).
    pub fn with_bob(mut self, amplitude: f32, frequency: f32) -> Self {
        self.bob_amplitude = sanitize_non_negative(amplitude);
        self.bob_frequency = sanitize_non_negative(frequency);
        self
    }

    /// Configures angular spin speed around the vertical axis in radians per second.
    pub fn with_spin(mut self, spin_speed_rad: f32) -> Self {
        self.spin_speed_rad = if spin_speed_rad.is_finite() {
            spin_speed_rad
        } else {
            0.0
        };
        self
    }

    /// Configures the magnet activation radius (meters) and pull speed (meters/second).
    pub fn with_magnet(mut self, radius: f32, speed: f32) -> Self {
        self.magnet_radius = sanitize_non_negative(radius);
        self.magnet_speed = sanitize_non_negative(speed);
        self
    }

    /// Configures the automatic collection radius in meters.
    pub fn with_collect_radius(mut self, collect_radius: f32) -> Self {
        self.collect_radius = sanitize_non_negative(collect_radius);
        self
    }

    /// Configures an optional respawn delay in seconds after collection.
    pub fn with_respawn(mut self, respawn_time: Option<f32>) -> Self {
        self.respawn_time = respawn_time.map(sanitize_non_negative);
        self
    }

    /// Returns `true` if the pickup has not been collected and has a non-zero stack.
    pub fn is_available(&self) -> bool {
        !self.collected && self.quantity > 0
    }

    /// Computes the current vertical bob offset in meters.
    pub fn bob_offset_y(&self) -> f32 {
        let phase = self.anim_time * self.bob_frequency * TAU;
        if !phase.is_finite() {
            return 0.0;
        }
        sanitize_non_negative(self.bob_amplitude) * phase.sin()
    }

    /// Returns the current bob and spin visual offset without advancing time.
    pub fn visual_offset(&self) -> PickupVisualOffset {
        PickupVisualOffset {
            bob_offset_y: self.bob_offset_y(),
            spin_angle_rad: self.spin_angle_rad,
        }
    }

    /// Advances the bob and spin animation by `dt` seconds and returns the new offset.
    pub fn tick_animation(&mut self, dt: f32) -> PickupVisualOffset {
        let step = sanitize_non_negative(dt);
        self.anim_time += step;
        let next_angle = self.spin_angle_rad + self.spin_speed_rad * step;
        self.spin_angle_rad = if next_angle.is_finite() {
            next_angle.rem_euclid(TAU)
        } else {
            0.0
        };
        self.visual_offset()
    }

    /// Computes one magnet-pull step toward `target_pos` without mutating component state.
    ///
    /// Returns `(new_position, magnet_active, should_collect)`.
    pub fn compute_magnet_step(
        &self,
        current_pos: Vec3,
        target_pos: Vec3,
        dt: f32,
    ) -> (Vec3, bool, bool) {
        if !self.is_available() {
            return (current_pos, false, false);
        }

        let step_dt = sanitize_non_negative(dt);
        let magnet_radius = sanitize_non_negative(self.magnet_radius);
        let magnet_speed = sanitize_non_negative(self.magnet_speed);
        let collect_radius = sanitize_non_negative(self.collect_radius);

        let delta = target_pos - current_pos;
        let distance = delta.length();
        if !distance.is_finite() {
            return (current_pos, false, false);
        }

        let in_magnet = distance <= magnet_radius;
        if distance <= collect_radius {
            return (target_pos, in_magnet, true);
        }

        if !in_magnet || magnet_speed <= 0.0 || step_dt <= 0.0 {
            return (current_pos, false, false);
        }

        let travel = magnet_speed * step_dt;
        if travel >= distance {
            return (target_pos, true, true);
        }

        let new_pos = current_pos + delta * (travel / distance);
        let remaining = (target_pos - new_pos).length();
        let should_collect = remaining <= collect_radius;
        (new_pos, true, should_collect)
    }

    /// Advances respawn state, idle animation, and optional magnet pull by `dt` seconds.
    pub fn update(
        &mut self,
        current_pos: Vec3,
        target_pos: Option<Vec3>,
        dt: f32,
    ) -> PickupStepResult {
        let step_dt = sanitize_non_negative(dt);
        let mut respawned = false;

        if self.collected {
            if self.respawn_time.is_some() {
                self.respawn_timer = (self.respawn_timer - step_dt).max(0.0);
                if self.respawn_timer <= 0.0 {
                    self.collected = false;
                    respawned = true;
                }
            }
            if self.collected {
                return PickupStepResult {
                    new_position: current_pos,
                    visual: self.visual_offset(),
                    magnet_active: false,
                    should_collect: false,
                    respawned: false,
                };
            }
        }

        let visual = self.tick_animation(step_dt);
        let (new_position, magnet_active, should_collect) = match target_pos {
            Some(target) => self.compute_magnet_step(current_pos, target, step_dt),
            None => (current_pos, false, false),
        };

        PickupStepResult {
            new_position,
            visual,
            magnet_active,
            should_collect,
            respawned,
        }
    }

    /// Marks the pickup as collected and returns its [`PickupPayload`], if available.
    pub fn collect(&mut self) -> Option<PickupPayload> {
        if !self.is_available() {
            return None;
        }
        self.collected = true;
        self.respawn_timer = self.respawn_time.map(sanitize_non_negative).unwrap_or(0.0);
        Some(PickupPayload {
            item_id: self.item_id.clone(),
            quantity: self.quantity,
        })
    }

    /// Resets collection and respawn timer state so the pickup is immediately available again.
    pub fn reset(&mut self) {
        self.collected = false;
        self.respawn_timer = 0.0;
    }

    /// Merges up to `amount` units into this stack without exceeding `max_stack`.
    ///
    /// Returns the leftover quantity that could not fit.
    pub fn merge_stack(&mut self, amount: u32) -> u32 {
        let cap = self.max_stack.max(1);
        let space = cap.saturating_sub(self.quantity);
        let added = amount.min(space);
        self.quantity += added;
        amount - added
    }

    /// Sets the stack quantity, clamped to `max_stack` (at least `1`).
    pub fn set_quantity(&mut self, quantity: u32) {
        self.quantity = quantity.min(self.max_stack.max(1));
    }
}

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn approx_eq(a: f32, b: f32) {
        assert!((a - b).abs() <= EPS, "expected {a} ≈ {b}");
    }

    #[test]
    fn default_and_builders_sanitize_values() {
        let pickup = PickupComponent::new("gold_coin", 5)
            .with_max_stack(3)
            .with_bob(-1.0, f32::NAN)
            .with_spin(f32::INFINITY)
            .with_magnet(-2.0, -5.0)
            .with_collect_radius(-0.5)
            .with_respawn(Some(-3.0));

        assert_eq!(pickup.item_id, "gold_coin");
        assert_eq!(pickup.quantity, 3);
        assert_eq!(pickup.max_stack, 3);
        assert_eq!(pickup.bob_amplitude, 0.0);
        assert_eq!(pickup.bob_frequency, 0.0);
        assert_eq!(pickup.spin_speed_rad, 0.0);
        assert_eq!(pickup.magnet_radius, 0.0);
        assert_eq!(pickup.magnet_speed, 0.0);
        assert_eq!(pickup.collect_radius, 0.0);
        assert_eq!(pickup.respawn_time, Some(0.0));
        assert!(pickup.is_available());
    }

    #[test]
    fn bob_and_spin_animation_math() {
        let mut pickup = PickupComponent::new("gem", 1)
            .with_bob(0.5, 1.0)
            .with_spin(TAU);

        // Quarter cycle -> sin(pi / 2) = 1.0
        let v1 = pickup.tick_animation(0.25);
        approx_eq(v1.bob_offset_y, 0.5);
        approx_eq(v1.spin_angle_rad, TAU * 0.25);

        // Half cycle total -> sin(pi) = 0.0
        let v2 = pickup.tick_animation(0.25);
        approx_eq(v2.bob_offset_y, 0.0);
        approx_eq(v2.spin_angle_rad, TAU * 0.5);

        // Three-quarter cycle -> sin(3pi / 2) = -1.0
        let v3 = pickup.tick_animation(0.25);
        approx_eq(v3.bob_offset_y, -0.5);
        approx_eq(v3.spin_angle_rad, TAU * 0.75);

        // Full cycle wraps spin back to 0.0
        let v4 = pickup.tick_animation(0.25);
        approx_eq(v4.bob_offset_y, 0.0);
        approx_eq(v4.spin_angle_rad, 0.0);
    }

    #[test]
    fn negative_spin_and_invalid_dt_wrap_cleanly() {
        let mut pickup = PickupComponent::new("shard", 1).with_spin(-TAU * 0.25);

        let v1 = pickup.tick_animation(1.0);
        approx_eq(v1.spin_angle_rad, TAU * 0.75);

        let v2 = pickup.tick_animation(-5.0);
        approx_eq(v2.spin_angle_rad, TAU * 0.75);

        let v3 = pickup.tick_animation(f32::NAN);
        approx_eq(v3.spin_angle_rad, TAU * 0.75);
    }

    #[test]
    fn magnet_pull_outside_inside_and_overshoot() {
        let pickup = PickupComponent::new("orb", 1)
            .with_magnet(5.0, 4.0)
            .with_collect_radius(0.5);
        let target = Vec3::new(0.0, 0.0, 0.0);

        // Outside magnet radius: no movement.
        let (pos, active, collect) =
            pickup.compute_magnet_step(Vec3::new(10.0, 0.0, 0.0), target, 0.5);
        assert_eq!(pos, Vec3::new(10.0, 0.0, 0.0));
        assert!(!active);
        assert!(!collect);

        // Inside magnet radius: partial move toward target.
        let (pos, active, collect) =
            pickup.compute_magnet_step(Vec3::new(4.0, 0.0, 0.0), target, 0.5);
        approx_eq(pos.x, 2.0);
        assert!(active);
        assert!(!collect);

        // Overshoot snaps to target and flags collection.
        let (pos, active, collect) =
            pickup.compute_magnet_step(Vec3::new(1.0, 0.0, 0.0), target, 1.0);
        assert_eq!(pos, target);
        assert!(active);
        assert!(collect);

        // Already within collect radius snaps immediately.
        let (pos, active, collect) =
            pickup.compute_magnet_step(Vec3::new(0.4, 0.0, 0.0), target, 0.0);
        assert_eq!(pos, target);
        assert!(active);
        assert!(collect);
    }

    #[test]
    fn magnet_disabled_when_speed_zero_still_collects_at_radius() {
        let pickup = PickupComponent::new("coin", 1)
            .with_magnet(5.0, 0.0)
            .with_collect_radius(0.5);
        let target = Vec3::ZERO;

        let (pos, active, collect) =
            pickup.compute_magnet_step(Vec3::new(2.0, 0.0, 0.0), target, 1.0);
        assert_eq!(pos, Vec3::new(2.0, 0.0, 0.0));
        assert!(!active);
        assert!(!collect);

        let (pos, active, collect) =
            pickup.compute_magnet_step(Vec3::new(0.5, 0.0, 0.0), target, 1.0);
        assert_eq!(pos, Vec3::ZERO);
        assert!(active);
        assert!(collect);
    }

    #[test]
    fn collect_and_double_collect_prevented() {
        let mut pickup = PickupComponent::new("potion", 2);
        let payload = pickup.collect().expect("first collect should succeed");
        assert_eq!(
            payload,
            PickupPayload {
                item_id: "potion".to_string(),
                quantity: 2
            }
        );
        assert!(pickup.collected);
        assert!(!pickup.is_available());
        assert!(pickup.collect().is_none());

        let mut empty = PickupComponent::new("empty", 0);
        assert!(!empty.is_available());
        assert!(empty.collect().is_none());
    }

    #[test]
    fn respawn_countdown_and_manual_reset() {
        let mut pickup = PickupComponent::new("medkit", 1)
            .with_respawn(Some(3.0))
            .with_magnet(4.0, 10.0)
            .with_collect_radius(0.5);

        assert!(pickup.collect().is_some());
        approx_eq(pickup.respawn_timer, 3.0);

        let r1 = pickup.update(Vec3::ZERO, Some(Vec3::ZERO), 1.5);
        assert!(pickup.collected);
        assert!(!r1.respawned);
        assert!(!r1.should_collect);
        approx_eq(pickup.respawn_timer, 1.5);

        let r2 = pickup.update(Vec3::ZERO, Some(Vec3::new(2.0, 0.0, 0.0)), 2.0);
        assert!(!pickup.collected);
        assert!(r2.respawned);
        assert!(r2.magnet_active);
        approx_eq(pickup.respawn_timer, 0.0);

        // Single-use pickup stays collected forever until reset().
        let mut once = PickupComponent::new("key", 1);
        assert!(once.collect().is_some());
        let r3 = once.update(Vec3::ZERO, Some(Vec3::ZERO), 100.0);
        assert!(once.collected);
        assert!(!r3.respawned);
        once.reset();
        assert!(once.is_available());
    }

    #[test]
    fn stack_merge_and_clamp() {
        let mut pickup = PickupComponent::new("arrow", 7).with_max_stack(10);
        let leftover = pickup.merge_stack(5);
        assert_eq!(pickup.quantity, 10);
        assert_eq!(leftover, 2);

        pickup.set_quantity(99);
        assert_eq!(pickup.quantity, 10);
        pickup.set_quantity(4);
        assert_eq!(pickup.quantity, 4);
    }

    #[test]
    fn serde_json_round_trip() {
        let mut pickup = PickupComponent::new("crystal", 3)
            .with_max_stack(12)
            .with_bob(0.25, 1.2)
            .with_spin(2.0)
            .with_magnet(6.0, 8.5)
            .with_collect_radius(0.75)
            .with_respawn(Some(10.0));
        pickup.tick_animation(0.3);

        let json = serde_json::to_string(&pickup).expect("serialize");
        let restored: PickupComponent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(pickup, restored);
    }
}
