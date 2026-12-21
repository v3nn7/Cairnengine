//! Physics gameplay components: buoyancy, wind zones, gravity zones,
//! force fields, conveyor belts, and spring constraints.
//!
//! Each component is standalone, `serde`-serializable, implements `Default`,
//! and exposes pure helper methods suitable for ECS update systems and tests.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Epsilon squared threshold for safe vector normalization.
const EPSILON_SQ: f32 = 1.0e-12;

/// Normalizes a vector, returning `fallback` when its length is near zero.
#[inline]
fn normalize_or(v: Vec3, fallback: Vec3) -> Vec3 {
    let len_sq = v.length_squared();
    if len_sq > EPSILON_SQ {
        v / len_sq.sqrt()
    } else {
        fallback
    }
}

/// Computes a smooth power-law falloff in `[0.0, 1.0]` for radial zones.
#[inline]
fn radial_falloff(distance: f32, inner_radius: f32, outer_radius: f32, exponent: f32) -> f32 {
    let outer = outer_radius.max(0.0);
    if outer <= 0.0 || distance >= outer {
        return 0.0;
    }
    let inner = inner_radius.clamp(0.0, outer);
    if distance <= inner || (outer - inner).abs() <= f32::EPSILON {
        return 1.0;
    }
    let t = 1.0 - (distance - inner) / (outer - inner);
    t.clamp(0.0, 1.0).powf(exponent.max(0.0))
}

// ---------------------------------------------------------------------------
// 1. BuoyancyComponent
// ---------------------------------------------------------------------------

/// Archimedes-style buoyancy component for bodies interacting with a water plane.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuoyancyComponent {
    /// Whether buoyancy forces are currently active.
    pub enabled: bool,
    /// World-space Y coordinate of the fluid surface.
    pub water_level: f32,
    /// Fluid density in kg/m³ (fresh water ≈ 1000.0).
    pub fluid_density: f32,
    /// Body average density in kg/m³.
    pub body_density: f32,
    /// Displaced volume of the body when fully submerged, in m³.
    pub body_volume: f32,
    /// Linear drag coefficient applied while submerged.
    pub linear_drag: f32,
    /// Angular drag coefficient applied while submerged.
    pub angular_drag: f32,
    /// Local-space sample offsets used to compute buoyancy torque.
    pub sample_points: Vec<Vec3>,
    /// World-space fluid flow velocity (currents) in m/s.
    pub flow_velocity: Vec3,
    /// Magnitude of downward gravitational acceleration in m/s².
    pub gravity: f32,
}

impl Default for BuoyancyComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            water_level: 0.0,
            fluid_density: 1000.0,
            body_density: 500.0,
            body_volume: 1.0,
            linear_drag: 2.0,
            angular_drag: 1.0,
            sample_points: vec![Vec3::ZERO],
            flow_velocity: Vec3::ZERO,
            gravity: 9.81,
        }
    }
}

impl BuoyancyComponent {
    /// Creates a buoyancy component with the specified water level, densities, and volume.
    pub fn new(water_level: f32, fluid_density: f32, body_density: f32, body_volume: f32) -> Self {
        Self {
            water_level,
            fluid_density: fluid_density.max(0.0),
            body_density: body_density.max(0.0),
            body_volume: body_volume.max(0.0),
            ..Self::default()
        }
    }

    /// Returns `true` if the body is less dense than the fluid and will float at rest.
    pub fn will_float(&self) -> bool {
        self.body_density < self.fluid_density
    }

    /// Computes the submerged fraction in `[0.0, 1.0]` for a vertical extent
    /// centered at `world_y` with the given `half_height`.
    pub fn submerged_fraction(&self, world_y: f32, half_height: f32) -> f32 {
        let hh = half_height.max(0.0);
        if hh <= f32::EPSILON {
            return if world_y < self.water_level { 1.0 } else { 0.0 };
        }
        let bottom = world_y - hh;
        let depth = self.water_level - bottom;
        (depth / (2.0 * hh)).clamp(0.0, 1.0)
    }

    /// Returns `true` when any part of the body lies below `water_level`.
    pub fn is_submerged(&self, world_y: f32, half_height: f32) -> bool {
        self.enabled && self.submerged_fraction(world_y, half_height) > 0.0
    }

    /// Computes the upward buoyant force vector for the given `submerged_fraction`.
    pub fn compute_buoyant_force(&self, submerged_fraction: f32) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        let frac = submerged_fraction.clamp(0.0, 1.0);
        let magnitude =
            self.fluid_density.max(0.0) * self.body_volume.max(0.0) * frac * self.gravity.max(0.0);
        Vec3::Y * magnitude
    }

    /// Computes fluid drag opposing relative velocity against `flow_velocity`.
    pub fn compute_drag_force(&self, velocity: Vec3, submerged_fraction: f32) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        let frac = submerged_fraction.clamp(0.0, 1.0);
        let relative_velocity = velocity - self.flow_velocity;
        -relative_velocity * (self.linear_drag.max(0.0) * frac)
    }

    /// Computes combined buoyant and linear drag forces at `world_pos`.
    pub fn compute_total_force(&self, world_pos: Vec3, velocity: Vec3, half_height: f32) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        let frac = self.submerged_fraction(world_pos.y, half_height);
        if frac <= 0.0 {
            return Vec3::ZERO;
        }
        self.compute_buoyant_force(frac) + self.compute_drag_force(velocity, frac)
    }

    /// Evaluates buoyancy across all `sample_points`, returning `(net_force, net_torque)`
    /// about `world_pos`.
    pub fn sample_forces(&self, world_pos: Vec3, velocity: Vec3, half_height: f32) -> (Vec3, Vec3) {
        if !self.enabled || self.sample_points.is_empty() {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        let inv_count = 1.0 / self.sample_points.len() as f32;
        let mut net_force = Vec3::ZERO;
        let mut net_torque = Vec3::ZERO;

        for &offset in &self.sample_points {
            let sample_world = world_pos + offset;
            let force = self.compute_total_force(sample_world, velocity, half_height) * inv_count;
            net_force += force;
            net_torque += offset.cross(force);
        }

        (net_force, net_torque)
    }
}

// ---------------------------------------------------------------------------
// 2. WindZoneComponent
// ---------------------------------------------------------------------------

/// Spatial emission mode for a wind zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WindZoneMode {
    /// Uniform wind blowing along a single direction vector.
    #[default]
    Directional,
    /// Radial wind blowing outward from the zone origin within `radius`.
    Spherical,
}

/// Environmental wind zone applying directional or radial gusts with pulsing turbulence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindZoneComponent {
    /// Whether the wind zone is currently active.
    pub enabled: bool,
    /// Spatial mode of the wind zone.
    pub mode: WindZoneMode,
    /// Normalized wind direction (used in [`WindZoneMode::Directional`]).
    pub direction: Vec3,
    /// Steady baseline wind force magnitude.
    pub main_strength: f32,
    /// High-frequency turbulence amplitude.
    pub turbulence: f32,
    /// Amplitude of periodic gust pulses.
    pub pulse_magnitude: f32,
    /// Frequency of periodic gust pulses in Hz.
    pub pulse_frequency: f32,
    /// Influence radius for [`WindZoneMode::Spherical`] (<= 0 means infinite).
    pub radius: f32,
    /// Accumulated elapsed time in seconds for pulsing/turbulence evaluation.
    pub time: f32,
}

impl Default for WindZoneComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: WindZoneMode::Directional,
            direction: Vec3::X,
            main_strength: 5.0,
            turbulence: 1.0,
            pulse_magnitude: 1.5,
            pulse_frequency: 0.5,
            radius: 20.0,
            time: 0.0,
        }
    }
}

impl WindZoneComponent {
    /// Creates a new wind zone with the given mode, direction, and main strength.
    pub fn new(mode: WindZoneMode, direction: Vec3, main_strength: f32) -> Self {
        Self {
            mode,
            direction: normalize_or(direction, Vec3::X),
            main_strength,
            ..Self::default()
        }
    }

    /// Creates a directional wind zone.
    pub fn directional(direction: Vec3, strength: f32) -> Self {
        Self::new(WindZoneMode::Directional, direction, strength)
    }

    /// Creates a spherical outward wind zone.
    pub fn spherical(radius: f32, strength: f32) -> Self {
        Self {
            mode: WindZoneMode::Spherical,
            radius: radius.max(0.0),
            main_strength: strength,
            ..Self::default()
        }
    }

    /// Advances the internal pulse/turbulence clock by `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        if self.enabled && dt.is_finite() && dt > 0.0 {
            self.time += dt;
        }
    }

    /// Resets the internal wind phase clock to zero.
    pub fn reset_time(&mut self) {
        self.time = 0.0;
    }

    /// Returns the instantaneous wind strength including pulse and turbulence modulation.
    pub fn effective_strength(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let tau = std::f32::consts::TAU;
        let pulse = (self.time * self.pulse_frequency * tau).sin() * self.pulse_magnitude;
        let gust = (self.time * 3.7).cos() * self.turbulence * 0.5;
        self.main_strength + pulse + gust
    }

    /// Returns `true` if `target_pos` is within the wind zone's area of influence.
    pub fn is_in_range(&self, zone_origin: Vec3, target_pos: Vec3) -> bool {
        if !self.enabled {
            return false;
        }
        match self.mode {
            WindZoneMode::Directional => true,
            WindZoneMode::Spherical => {
                self.radius <= 0.0 || (target_pos - zone_origin).length() <= self.radius
            }
        }
    }

    /// Samples the wind force vector acting at `target_pos`.
    pub fn sample_force(&self, zone_origin: Vec3, target_pos: Vec3) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        let strength = self.effective_strength();
        match self.mode {
            WindZoneMode::Directional => normalize_or(self.direction, Vec3::X) * strength,
            WindZoneMode::Spherical => {
                let offset = target_pos - zone_origin;
                let dist = offset.length();
                if self.radius > 0.0 && dist >= self.radius {
                    return Vec3::ZERO;
                }
                let falloff = if self.radius > 0.0 {
                    1.0 - (dist / self.radius).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let dir = if dist * dist > EPSILON_SQ {
                    offset / dist
                } else {
                    normalize_or(self.direction, Vec3::Y)
                };
                dir * (strength * falloff)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 3. GravityZoneComponent
// ---------------------------------------------------------------------------

/// Mode describing how a gravity zone directs acceleration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GravityZoneMode {
    /// Uniform gravitational acceleration along `direction`.
    #[default]
    Directional,
    /// Pulls objects radially inward toward the zone origin.
    RadialAttract,
    /// Pushes objects radially outward from the zone origin.
    RadialRepel,
}

/// Regional gravity override/modifier volume with optional radial falloff.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GravityZoneComponent {
    /// Whether this gravity zone is active.
    pub enabled: bool,
    /// Direction/radial mode of gravitational acceleration.
    pub mode: GravityZoneMode,
    /// Acceleration direction used in [`GravityZoneMode::Directional`].
    pub direction: Vec3,
    /// Acceleration magnitude in m/s².
    pub strength: f32,
    /// Outer radius of the zone in world units.
    pub radius: f32,
    /// Inner radius within which falloff remains at `1.0`.
    pub inner_radius: f32,
    /// Power-law falloff exponent applied between `inner_radius` and `radius`.
    pub falloff_exponent: f32,
    /// Priority used when multiple gravity zones overlap (higher wins).
    pub priority: i32,
    /// When `true`, replaces global gravity instead of adding to it.
    pub override_global: bool,
}

impl Default for GravityZoneComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: GravityZoneMode::Directional,
            direction: Vec3::NEG_Y,
            strength: 9.81,
            radius: 10.0,
            inner_radius: 2.0,
            falloff_exponent: 1.0,
            priority: 0,
            override_global: true,
        }
    }
}

impl GravityZoneComponent {
    /// Creates a new gravity zone with the specified mode, direction, strength, and radius.
    pub fn new(mode: GravityZoneMode, direction: Vec3, strength: f32, radius: f32) -> Self {
        Self {
            mode,
            direction: normalize_or(direction, Vec3::NEG_Y),
            strength,
            radius: radius.max(0.0),
            ..Self::default()
        }
    }

    /// Creates a directional gravity zone.
    pub fn directional(direction: Vec3, strength: f32) -> Self {
        Self::new(GravityZoneMode::Directional, direction, strength, 10.0)
    }

    /// Creates a radial attracting gravity well (planet/black-hole style).
    pub fn radial_attract(radius: f32, strength: f32) -> Self {
        Self::new(
            GravityZoneMode::RadialAttract,
            Vec3::NEG_Y,
            strength,
            radius,
        )
    }

    /// Creates a radial repelling gravity zone.
    pub fn radial_repel(radius: f32, strength: f32) -> Self {
        Self::new(GravityZoneMode::RadialRepel, Vec3::Y, strength, radius)
    }

    /// Computes the attenuation factor in `[0.0, 1.0]` at the given `distance`.
    pub fn falloff_factor(&self, distance: f32) -> f32 {
        radial_falloff(
            distance,
            self.inner_radius,
            self.radius,
            self.falloff_exponent,
        )
    }

    /// Returns `true` if `point` lies within `radius` of `zone_origin`.
    pub fn contains_point(&self, zone_origin: Vec3, point: Vec3) -> bool {
        self.enabled && self.radius > 0.0 && (point - zone_origin).length() <= self.radius
    }

    /// Samples the gravitational acceleration vector at `point`.
    pub fn sample_acceleration(&self, zone_origin: Vec3, point: Vec3) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        let to_point = point - zone_origin;
        let dist = to_point.length();
        let falloff = self.falloff_factor(dist);
        if falloff <= 0.0 {
            return Vec3::ZERO;
        }
        match self.mode {
            GravityZoneMode::Directional => {
                normalize_or(self.direction, Vec3::NEG_Y) * (self.strength * falloff)
            }
            GravityZoneMode::RadialAttract => {
                if dist * dist <= EPSILON_SQ {
                    Vec3::ZERO
                } else {
                    (-to_point / dist) * (self.strength * falloff)
                }
            }
            GravityZoneMode::RadialRepel => {
                if dist * dist <= EPSILON_SQ {
                    Vec3::ZERO
                } else {
                    (to_point / dist) * (self.strength * falloff)
                }
            }
        }
    }

    /// Computes the gravitational force vector acting on a body of the given `mass`.
    pub fn compute_force(&self, zone_origin: Vec3, point: Vec3, mass: f32) -> Vec3 {
        self.sample_acceleration(zone_origin, point) * mass.max(0.0)
    }
}

// ---------------------------------------------------------------------------
// 4. ForceFieldComponent
// ---------------------------------------------------------------------------

/// Force profile applied by a [`ForceFieldComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ForceFieldType {
    /// Radial push (positive `strength`) or pull (negative `strength`).
    #[default]
    Radial,
    /// Swirling tangential force around `axis`.
    Vortex,
    /// Uniform force along `direction` within `radius`.
    Directional,
    /// Velocity-opposing damping force inside `radius`.
    Drag,
}

/// Generic radial, vortex, directional, or drag force field component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForceFieldComponent {
    /// Whether the force field is currently active.
    pub enabled: bool,
    /// Force distribution profile.
    pub field_type: ForceFieldType,
    /// Direction used for [`ForceFieldType::Directional`].
    pub direction: Vec3,
    /// Rotation axis used for [`ForceFieldType::Vortex`].
    pub axis: Vec3,
    /// Signed strength of the force field.
    pub strength: f32,
    /// Influence radius in world units.
    pub radius: f32,
    /// Radial falloff exponent (`0.0` = constant within radius).
    pub falloff_exponent: f32,
    /// Optional upper clamp on force magnitude (`<= 0.0` disables clamping).
    pub max_force: f32,
    /// When `true`, scales the force by the target's mass (acceleration mode).
    pub affect_mass: bool,
}

impl Default for ForceFieldComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            field_type: ForceFieldType::Radial,
            direction: Vec3::Y,
            axis: Vec3::Y,
            strength: 10.0,
            radius: 5.0,
            falloff_exponent: 1.0,
            max_force: 0.0,
            affect_mass: false,
        }
    }
}

impl ForceFieldComponent {
    /// Creates a new force field with the given type, radius, and strength.
    pub fn new(field_type: ForceFieldType, radius: f32, strength: f32) -> Self {
        Self {
            field_type,
            radius: radius.max(0.0),
            strength,
            ..Self::default()
        }
    }

    /// Creates a radial push/pull force field.
    pub fn radial(radius: f32, strength: f32) -> Self {
        Self::new(ForceFieldType::Radial, radius, strength)
    }

    /// Creates a swirling vortex force field around `axis`.
    pub fn vortex(axis: Vec3, radius: f32, strength: f32) -> Self {
        Self {
            field_type: ForceFieldType::Vortex,
            axis: normalize_or(axis, Vec3::Y),
            radius: radius.max(0.0),
            strength,
            ..Self::default()
        }
    }

    /// Computes the falloff factor in `[0.0, 1.0]` for `distance`.
    pub fn falloff_factor(&self, distance: f32) -> f32 {
        radial_falloff(distance, 0.0, self.radius, self.falloff_exponent)
    }

    /// Returns `true` if `point` lies within the force field's influence radius.
    pub fn contains_point(&self, origin: Vec3, point: Vec3) -> bool {
        self.enabled && self.radius > 0.0 && (point - origin).length() <= self.radius
    }

    /// Computes the force vector acting on a body at `point` with `velocity` and `mass`.
    pub fn compute_force(&self, origin: Vec3, point: Vec3, velocity: Vec3, mass: f32) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        let offset = point - origin;
        let dist = offset.length();
        let falloff = self.falloff_factor(dist);
        if falloff <= 0.0 {
            return Vec3::ZERO;
        }

        let raw = match self.field_type {
            ForceFieldType::Radial => {
                if dist * dist <= EPSILON_SQ {
                    Vec3::ZERO
                } else {
                    (offset / dist) * (self.strength * falloff)
                }
            }
            ForceFieldType::Vortex => {
                let axis = normalize_or(self.axis, Vec3::Y);
                let tangent = axis.cross(offset);
                let tangent_len_sq = tangent.length_squared();
                if tangent_len_sq <= EPSILON_SQ {
                    Vec3::ZERO
                } else {
                    (tangent / tangent_len_sq.sqrt()) * (self.strength * falloff)
                }
            }
            ForceFieldType::Directional => {
                normalize_or(self.direction, Vec3::Y) * (self.strength * falloff)
            }
            ForceFieldType::Drag => -velocity * (self.strength.max(0.0) * falloff),
        };

        let scaled = if self.affect_mass {
            raw * mass.max(0.0)
        } else {
            raw
        };

        if self.max_force > 0.0 {
            let len_sq = scaled.length_squared();
            if len_sq > self.max_force * self.max_force {
                return (scaled / len_sq.sqrt()) * self.max_force;
            }
        }
        scaled
    }
}

// ---------------------------------------------------------------------------
// 5. ConveyorBeltComponent
// ---------------------------------------------------------------------------

/// Moving surface component that drives resting bodies and scrolls UVs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConveyorBeltComponent {
    /// Whether the conveyor belt is currently running.
    pub enabled: bool,
    /// Local/world travel direction of the belt surface.
    pub direction: Vec3,
    /// Surface speed in units/second.
    pub speed: f32,
    /// Surface friction multiplier used when accelerating resting bodies.
    pub friction: f32,
    /// Maximum acceleration applied to reach target belt speed (m/s²).
    pub acceleration: f32,
    /// Upper clamp on speed imparted to carried items (<= 0 means uncapped).
    pub max_item_speed: f32,
    /// Scale applied to belt travel distance when advancing `uv_offset`.
    pub uv_scroll_scale: f32,
    /// Accumulated UV offset for animated belt textures.
    pub uv_offset: f32,
    /// When `true`, drives the belt opposite to `direction`.
    pub reverse: bool,
}

impl Default for ConveyorBeltComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            direction: Vec3::Z,
            speed: 3.0,
            friction: 1.0,
            acceleration: 15.0,
            max_item_speed: 5.0,
            uv_scroll_scale: 1.0,
            uv_offset: 0.0,
            reverse: false,
        }
    }
}

impl ConveyorBeltComponent {
    /// Creates a new conveyor belt with the given travel direction and speed.
    pub fn new(direction: Vec3, speed: f32) -> Self {
        Self {
            direction: normalize_or(direction, Vec3::Z),
            speed: speed.max(0.0),
            ..Self::default()
        }
    }

    /// Returns the signed belt velocity vector.
    pub fn belt_velocity(&self) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        let dir = normalize_or(self.direction, Vec3::Z);
        let sign = if self.reverse { -1.0 } else { 1.0 };
        let mut effective_speed = self.speed.max(0.0);
        if self.max_item_speed > 0.0 {
            effective_speed = effective_speed.min(self.max_item_speed);
        }
        dir * (effective_speed * sign)
    }

    /// Advances the belt's animated UV offset by `dt` seconds.
    pub fn update(&mut self, dt: f32) {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let sign = if self.reverse { -1.0 } else { 1.0 };
        self.uv_offset = (self.uv_offset + self.speed.max(0.0) * self.uv_scroll_scale * dt * sign)
            .rem_euclid(1.0);
    }

    /// Computes the surface drive force needed to accelerate an item toward `belt_velocity()`.
    pub fn compute_surface_force(&self, item_velocity: Vec3, item_mass: f32, dt: f32) -> Vec3 {
        if !self.enabled || dt <= 0.0 || item_mass <= 0.0 {
            return Vec3::ZERO;
        }
        let target_vel = self.belt_velocity();
        let dir = normalize_or(self.direction, Vec3::Z);
        let delta_along_belt = (target_vel - item_velocity).dot(dir);
        let max_accel = self.acceleration.max(0.0) * self.friction.max(0.0);
        let desired_accel = (delta_along_belt / dt).clamp(-max_accel, max_accel);
        dir * (desired_accel * item_mass)
    }

    /// Returns the next world position for a kinematically carried body after `dt` seconds.
    pub fn compute_carried_position(&self, position: Vec3, dt: f32) -> Vec3 {
        if !self.enabled || !dt.is_finite() || dt <= 0.0 {
            return position;
        }
        position + self.belt_velocity() * dt
    }

    /// Explicitly sets whether the belt runs in reverse.
    pub fn set_reverse(&mut self, reverse: bool) {
        self.reverse = reverse;
    }

    /// Flips the belt travel direction between forward and reverse.
    pub fn toggle_direction(&mut self) {
        self.reverse = !self.reverse;
    }

    /// Resets the accumulated UV scroll offset to `0.0`.
    pub fn reset_uv(&mut self) {
        self.uv_offset = 0.0;
    }
}

// ---------------------------------------------------------------------------
// 6. SpringConstraintComponent
// ---------------------------------------------------------------------------

/// Hooke's-law damped spring constraint between an anchor and a target body.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpringConstraintComponent {
    /// Whether the constraint is active.
    pub enabled: bool,
    /// Local offset of the spring attachment point on the anchor body.
    pub anchor_offset: Vec3,
    /// Local offset of the spring attachment point on the target body.
    pub target_offset: Vec3,
    /// Equilibrium length of the spring in world units.
    pub rest_length: f32,
    /// Spring stiffness constant `k` (N/m).
    pub stiffness: f32,
    /// Linear damping constant `c` opposing relative velocity along the spring axis.
    pub damping: f32,
    /// Maximum force magnitude applied by the spring (`<= 0.0` means uncapped).
    pub max_force: f32,
    /// Force threshold at which the spring snaps (`<= 0.0` means unbreakable).
    pub break_force: f32,
    /// Whether the spring has snapped under excessive load.
    pub broken: bool,
    /// Minimum allowed length clamp for distance queries.
    pub min_length: f32,
    /// Maximum allowed length clamp for distance queries (`<= 0.0` means uncapped).
    pub max_length: f32,
}

impl Default for SpringConstraintComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            anchor_offset: Vec3::ZERO,
            target_offset: Vec3::ZERO,
            rest_length: 1.0,
            stiffness: 50.0,
            damping: 5.0,
            max_force: 0.0,
            break_force: 0.0,
            broken: false,
            min_length: 0.0,
            max_length: 0.0,
        }
    }
}

impl SpringConstraintComponent {
    /// Creates a new damped spring constraint with the specified rest length, stiffness, and damping.
    pub fn new(rest_length: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            rest_length: rest_length.max(0.0),
            stiffness: stiffness.max(0.0),
            damping: damping.max(0.0),
            ..Self::default()
        }
    }

    /// Returns `true` if the spring has broken.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Repairs a broken spring so it applies forces again.
    pub fn repair(&mut self) {
        self.broken = false;
    }

    /// Clamps a distance to `[min_length, max_length]` (when `max_length > 0.0`).
    pub fn clamped_length(&self, length: f32) -> f32 {
        let min_l = self.min_length.max(0.0);
        if self.max_length > 0.0 {
            length.clamp(min_l, self.max_length.max(min_l))
        } else {
            length.max(min_l)
        }
    }

    /// Returns the current world-space distance between the anchor and target attachments.
    pub fn current_length(&self, anchor_pos: Vec3, target_pos: Vec3) -> f32 {
        ((target_pos + self.target_offset) - (anchor_pos + self.anchor_offset)).length()
    }

    /// Returns the signed extension (`current_length - rest_length`).
    pub fn current_extension(&self, anchor_pos: Vec3, target_pos: Vec3) -> f32 {
        self.current_length(anchor_pos, target_pos) - self.rest_length
    }

    /// Computes elastic potential energy `0.5 * k * x²`.
    pub fn potential_energy(&self, anchor_pos: Vec3, target_pos: Vec3) -> f32 {
        let ext = self.current_extension(anchor_pos, target_pos);
        0.5 * self.stiffness.max(0.0) * ext * ext
    }

    /// Computes the spring force applied to the **target** body (negate for the anchor).
    pub fn compute_force(
        &self,
        anchor_pos: Vec3,
        target_pos: Vec3,
        anchor_vel: Vec3,
        target_vel: Vec3,
    ) -> Vec3 {
        if !self.enabled || self.broken {
            return Vec3::ZERO;
        }
        let delta = (target_pos + self.target_offset) - (anchor_pos + self.anchor_offset);
        let dist_sq = delta.length_squared();
        if dist_sq <= EPSILON_SQ {
            return Vec3::ZERO;
        }
        let dist = dist_sq.sqrt();
        let dir = delta / dist;
        let extension = dist - self.rest_length;
        let rel_vel_along_axis = (target_vel - anchor_vel).dot(dir);

        let raw_mag =
            -(self.stiffness.max(0.0) * extension) - (self.damping.max(0.0) * rel_vel_along_axis);

        let mag = if self.max_force > 0.0 {
            raw_mag.clamp(-self.max_force, self.max_force)
        } else {
            raw_mag
        };

        dir * mag
    }

    /// Computes the spring force for the target body and snaps the spring if
    /// the raw force exceeds `break_force`.
    pub fn update(
        &mut self,
        anchor_pos: Vec3,
        target_pos: Vec3,
        anchor_vel: Vec3,
        target_vel: Vec3,
    ) -> Vec3 {
        if !self.enabled || self.broken {
            return Vec3::ZERO;
        }
        let force = self.compute_force(anchor_pos, target_pos, anchor_vel, target_vel);
        if self.break_force > 0.0 && force.length() >= self.break_force {
            self.broken = true;
            return Vec3::ZERO;
        }
        force
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1.0e-3;

    #[test]
    fn buoyancy_submersion_and_forces() {
        let mut b = BuoyancyComponent::new(0.0, 1000.0, 500.0, 2.0);
        assert!(b.will_float());
        assert_eq!(b.submerged_fraction(5.0, 1.0), 0.0);
        assert!(!b.is_submerged(5.0, 1.0));
        assert!((b.submerged_fraction(0.0, 1.0) - 0.5).abs() < EPS);
        assert!((b.submerged_fraction(-5.0, 1.0) - 1.0).abs() < EPS);

        let force = b.compute_buoyant_force(0.5);
        assert!((force.y - 9810.0).abs() < 1.0);

        let drag = b.compute_drag_force(Vec3::new(0.0, -4.0, 0.0), 0.5);
        assert!(drag.y > 0.0);

        b.sample_points = vec![Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)];
        let (net_f, net_t) = b.sample_forces(Vec3::new(0.0, -0.5, 0.0), Vec3::ZERO, 1.0);
        assert!(net_f.y > 0.0);
        assert!(net_t.length() < EPS);

        let json = serde_json::to_string(&b).expect("serialize buoyancy");
        let rt: BuoyancyComponent = serde_json::from_str(&json).expect("deserialize buoyancy");
        assert_eq!(rt.sample_points.len(), 2);
    }

    #[test]
    fn wind_zone_directional_and_spherical() {
        let mut w = WindZoneComponent::directional(Vec3::new(2.0, 0.0, 0.0), 10.0);
        w.turbulence = 0.0;
        w.pulse_magnitude = 0.0;
        let f = w.sample_force(Vec3::ZERO, Vec3::new(100.0, 0.0, 0.0));
        assert!((f.x - 10.0).abs() < EPS);
        assert!(w.is_in_range(Vec3::ZERO, Vec3::new(1000.0, 0.0, 0.0)));

        w.pulse_magnitude = 2.0;
        w.pulse_frequency = 1.0;
        w.update(0.25);
        assert!((w.effective_strength() - 12.0).abs() < EPS);
        w.reset_time();
        assert_eq!(w.time, 0.0);

        let s = WindZoneComponent::spherical(10.0, 8.0);
        assert!(s.is_in_range(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0)));
        assert!(!s.is_in_range(Vec3::ZERO, Vec3::new(15.0, 0.0, 0.0)));
        assert_eq!(
            s.sample_force(Vec3::ZERO, Vec3::new(15.0, 0.0, 0.0)),
            Vec3::ZERO
        );

        let json = serde_json::to_string(&s).expect("serialize wind zone");
        let rt: WindZoneComponent = serde_json::from_str(&json).expect("deserialize wind zone");
        assert_eq!(rt.mode, WindZoneMode::Spherical);
    }

    #[test]
    fn gravity_zone_modes_and_falloff() {
        let attract = GravityZoneComponent::radial_attract(10.0, 20.0);
        assert!(attract.contains_point(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0)));
        assert!(!attract.contains_point(Vec3::ZERO, Vec3::new(12.0, 0.0, 0.0)));

        let acc_in = attract.sample_acceleration(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0));
        assert!((acc_in.x + 20.0).abs() < EPS);
        assert!(
            (attract
                .compute_force(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), 3.0)
                .x
                + 60.0)
                .abs()
                < EPS
        );

        let repel = GravityZoneComponent::radial_repel(10.0, 15.0);
        let acc_out = repel.sample_acceleration(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0));
        assert!((acc_out.x - 15.0).abs() < EPS);

        let dir = GravityZoneComponent::directional(Vec3::X, 9.81);
        assert!((dir.sample_acceleration(Vec3::ZERO, Vec3::ZERO).x - 9.81).abs() < EPS);

        let json = serde_json::to_string(&attract).expect("serialize gravity zone");
        let rt: GravityZoneComponent =
            serde_json::from_str(&json).expect("deserialize gravity zone");
        assert_eq!(rt.mode, GravityZoneMode::RadialAttract);
    }

    #[test]
    fn force_field_radial_vortex_and_clamp() {
        let mut radial = ForceFieldComponent::radial(10.0, 20.0);
        radial.falloff_exponent = 0.0;
        let f = radial.compute_force(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO, 1.0);
        assert!((f.x - 20.0).abs() < EPS);

        radial.max_force = 8.0;
        let clamped = radial.compute_force(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO, 1.0);
        assert!((clamped.length() - 8.0).abs() < EPS);

        let vortex = ForceFieldComponent::vortex(Vec3::Y, 10.0, 10.0);
        let vf = vortex.compute_force(Vec3::ZERO, Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO, 1.0);
        assert!(vf.x.abs() < EPS && vf.z.abs() > 0.0);

        let mut drag = ForceFieldComponent::new(ForceFieldType::Drag, 10.0, 4.0);
        drag.falloff_exponent = 0.0;
        let df = drag.compute_force(Vec3::ZERO, Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), 1.0);
        assert!((df.x + 8.0).abs() < EPS);

        let json = serde_json::to_string(&vortex).expect("serialize force field");
        let rt: ForceFieldComponent = serde_json::from_str(&json).expect("deserialize force field");
        assert_eq!(rt.field_type, ForceFieldType::Vortex);
    }

    #[test]
    fn conveyor_belt_velocity_uv_and_reverse() {
        let mut belt = ConveyorBeltComponent::new(Vec3::Z, 4.0);
        assert!((belt.belt_velocity().z - 4.0).abs() < EPS);

        let next = belt.compute_carried_position(Vec3::ZERO, 0.5);
        assert!((next.z - 2.0).abs() < EPS);

        let force = belt.compute_surface_force(Vec3::ZERO, 2.0, 0.5);
        assert!(force.z > 0.0);

        belt.update(0.1);
        assert!(belt.uv_offset > 0.0 && belt.uv_offset < 1.0);

        belt.toggle_direction();
        assert!(belt.reverse);
        assert!((belt.belt_velocity().z + 4.0).abs() < EPS);

        belt.reset_uv();
        assert_eq!(belt.uv_offset, 0.0);

        let json = serde_json::to_string(&belt).expect("serialize conveyor");
        let rt: ConveyorBeltComponent = serde_json::from_str(&json).expect("deserialize conveyor");
        assert!(rt.reverse);
    }

    #[test]
    fn spring_constraint_force_energy_and_breaking() {
        let mut spring = SpringConstraintComponent::new(2.0, 100.0, 10.0);
        assert!((spring.current_length(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)) - 3.0).abs() < EPS);
        assert!((spring.current_extension(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)) - 1.0).abs() < EPS);
        assert!((spring.potential_energy(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)) - 50.0).abs() < EPS);

        let f = spring.compute_force(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO);
        assert!((f.x + 100.0).abs() < EPS);

        spring.break_force = 80.0;
        let snapped = spring.update(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO);
        assert_eq!(snapped, Vec3::ZERO);
        assert!(spring.is_broken());

        spring.repair();
        assert!(!spring.is_broken());

        let json = serde_json::to_string(&spring).expect("serialize spring");
        let rt: SpringConstraintComponent =
            serde_json::from_str(&json).expect("deserialize spring");
        assert!((rt.rest_length - 2.0).abs() < EPS);
    }
}
