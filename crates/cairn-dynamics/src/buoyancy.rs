//! Multi-point buoyancy and hydrodynamic drag force accumulator for floating rigid bodies.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Default fresh water density in kilograms per cubic meter (kg/m³).
pub const FRESH_WATER_DENSITY: f32 = 1000.0;

/// Default seawater density in kilograms per cubic meter (kg/m³).
pub const SEAWATER_DENSITY: f32 = 1025.0;

/// Default gravitational acceleration magnitude in meters per second squared (m/s²).
pub const DEFAULT_GRAVITY: f32 = 9.81;

/// Physical properties of the surrounding fluid volume.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FluidProperties {
    /// Fluid density in kg/m³ (e.g., `1000.0` for fresh water, `1025.0` for seawater).
    pub density: f32,
    /// Downward gravitational acceleration magnitude in m/s² (acts along `-Y`).
    pub gravity: f32,
    /// Viscous linear drag coefficient applied to submerged pontoon velocity relative to fluid.
    pub linear_drag: f32,
    /// Dimensionless quadratic form drag coefficient (`Cd`) used in `0.5 * rho * Cd * A * |v|^2`.
    pub quadratic_drag: f32,
    /// Rotational damping torque coefficient applied to angular velocity scaled by submergence.
    pub angular_drag: f32,
    /// Default ambient fluid velocity (current) in world space (m/s).
    pub flow_velocity: Vec3,
}

impl Default for FluidProperties {
    fn default() -> Self {
        Self::fresh_water()
    }
}

impl FluidProperties {
    /// Creates standard fresh water properties (`1000 kg/m³`).
    #[must_use]
    pub fn fresh_water() -> Self {
        Self {
            density: FRESH_WATER_DENSITY,
            gravity: DEFAULT_GRAVITY,
            linear_drag: 2.0,
            quadratic_drag: 0.8,
            angular_drag: 15.0,
            flow_velocity: Vec3::ZERO,
        }
    }

    /// Creates standard seawater properties (`1025 kg/m³`).
    #[must_use]
    pub fn seawater() -> Self {
        Self {
            density: SEAWATER_DENSITY,
            ..Self::fresh_water()
        }
    }

    /// Returns a copy with the specified world-space ambient flow velocity.
    #[must_use]
    pub fn with_flow(mut self, flow_velocity: Vec3) -> Self {
        self.flow_velocity = flow_velocity;
        self
    }

    /// Returns a copy with the specified drag coefficients.
    #[must_use]
    pub fn with_drag(mut self, linear_drag: f32, quadratic_drag: f32, angular_drag: f32) -> Self {
        self.linear_drag = linear_drag;
        self.quadratic_drag = quadratic_drag;
        self.angular_drag = angular_drag;
        self
    }
}

/// Trait implemented by water/fluid surfaces sampled by [`BuoyancyAccumulator`].
pub trait WaterSurface {
    /// Returns the world-space water surface height (`Y`) at horizontal position `(x, z)`.
    fn height_at(&self, x: f32, z: f32) -> f32;

    /// Returns the unit surface normal at horizontal position `(x, z)`.
    fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        let _ = (x, z);
        Vec3::Y
    }

    /// Optional local flow velocity override at `(x, z)`.
    ///
    /// When `None` is returned, [`FluidProperties::flow_velocity`] is used.
    fn flow_at(&self, x: f32, z: f32) -> Option<Vec3> {
        let _ = (x, z);
        None
    }
}

/// Horizontal calm water plane at a constant world-space height.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlatWaterSurface {
    /// World-space elevation (`Y`) of the water plane in meters.
    pub level: f32,
}

impl Default for FlatWaterSurface {
    fn default() -> Self {
        Self { level: 0.0 }
    }
}

impl FlatWaterSurface {
    /// Creates a flat water plane at the given world-space height `level`.
    #[must_use]
    pub fn new(level: f32) -> Self {
        Self { level }
    }
}

impl WaterSurface for FlatWaterSurface {
    fn height_at(&self, _x: f32, _z: f32) -> f32 {
        self.level
    }
}

/// Single directional sinusoidal wave surface for dynamic floating body simulation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WaveWaterSurface {
    /// Mean water elevation (`Y`) in meters.
    pub base_level: f32,
    /// Peak wave amplitude above/below `base_level` in meters.
    pub amplitude: f32,
    /// Distance between successive wave crests in meters.
    pub wavelength: f32,
    /// Phase propagation speed in m/s along `direction`.
    pub speed: f32,
    /// Horizontal propagation direction (normalized in XZ plane on evaluation).
    pub direction: Vec3,
    /// Current simulation time in seconds.
    pub time: f32,
}

impl Default for WaveWaterSurface {
    fn default() -> Self {
        Self {
            base_level: 0.0,
            amplitude: 0.5,
            wavelength: 10.0,
            speed: 2.0,
            direction: Vec3::X,
            time: 0.0,
        }
    }
}

impl WaveWaterSurface {
    /// Returns the horizontal unit wave direction and wave number `k = 2π / λ`.
    ///
    /// Returns `None` if the wave is degenerate (zero amplitude, non-positive wavelength,
    /// or zero horizontal direction).
    fn wave_params(&self) -> Option<(f32, f32, f32, f32)> {
        if !self.amplitude.is_finite()
            || !self.wavelength.is_finite()
            || !self.speed.is_finite()
            || !self.time.is_finite()
            || self.amplitude == 0.0
            || self.wavelength <= 0.0
        {
            return None;
        }
        let dir_xz = Vec3::new(self.direction.x, 0.0, self.direction.z);
        let dir_len = dir_xz.length();
        if dir_len <= 1e-6 || !dir_len.is_finite() {
            return None;
        }
        let dx = dir_xz.x / dir_len;
        let dz = dir_xz.z / dir_len;
        let k = TAU / self.wavelength;
        let omega = k * self.speed;
        Some((dx, dz, k, omega))
    }
}

impl WaterSurface for WaveWaterSurface {
    fn height_at(&self, x: f32, z: f32) -> f32 {
        let Some((dx, dz, k, omega)) = self.wave_params() else {
            return self.base_level;
        };
        let phase = k * (dx * x + dz * z) - omega * self.time;
        self.base_level + self.amplitude * phase.sin()
    }

    fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        let Some((dx, dz, k, omega)) = self.wave_params() else {
            return Vec3::Y;
        };
        let phase = k * (dx * x + dz * z) - omega * self.time;
        let slope = self.amplitude * k * phase.cos();
        let dh_dx = slope * dx;
        let dh_dz = slope * dz;
        Vec3::new(-dh_dx, 1.0, -dh_dz).normalize_or(Vec3::Y)
    }
}

/// A single buoyancy sampling point attached to a rigid body in local space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BuoyancyPontoon {
    /// Local-space offset relative to the rigid body's center of mass.
    pub local_position: Vec3,
    /// Displaced fluid volume in m³ when fully submerged.
    pub volume: f32,
    /// Effective vertical half-extent (radius) in meters for smooth partial submergence.
    pub radius: f32,
    /// Effective cross-sectional area in m² used for hydrodynamic drag calculation.
    pub drag_area: f32,
    /// Per-pontoon multiplier on [`FluidProperties::linear_drag`].
    pub linear_drag_scale: f32,
    /// Per-pontoon multiplier on [`FluidProperties::quadratic_drag`].
    pub quadratic_drag_scale: f32,
}

impl BuoyancyPontoon {
    /// Creates a pontoon with circular drag area `π * radius²` and unit drag scales.
    #[must_use]
    pub fn new(local_position: Vec3, volume: f32, radius: f32) -> Self {
        let safe_radius = finite_non_negative(radius);
        Self {
            local_position,
            volume: finite_non_negative(volume),
            radius: safe_radius,
            drag_area: PI * safe_radius * safe_radius,
            linear_drag_scale: 1.0,
            quadratic_drag_scale: 1.0,
        }
    }

    /// Returns a copy with custom drag area and linear/quadratic drag multipliers.
    #[must_use]
    pub fn with_drag(
        mut self,
        drag_area: f32,
        linear_drag_scale: f32,
        quadratic_drag_scale: f32,
    ) -> Self {
        self.drag_area = finite_non_negative(drag_area);
        self.linear_drag_scale = finite_non_negative(linear_drag_scale);
        self.quadratic_drag_scale = finite_non_negative(quadratic_drag_scale);
        self
    }

    /// Computes the clamped submergence fraction in `0.0..=1.0`.
    ///
    /// - `0.0` when `world_y >= surface_y + radius` (fully above water).
    /// - `0.5` when `world_y == surface_y` (center on the waterline).
    /// - `1.0` when `world_y <= surface_y - radius` (fully submerged).
    #[must_use]
    pub fn submergence(&self, world_y: f32, surface_y: f32) -> f32 {
        if !world_y.is_finite() || !surface_y.is_finite() {
            return 0.0;
        }
        let r = finite_non_negative(self.radius);
        if r <= 0.0 {
            return if world_y < surface_y { 1.0 } else { 0.0 };
        }
        ((surface_y - world_y) / (2.0 * r) + 0.5).clamp(0.0, 1.0)
    }
}

/// Kinematic state of a floating rigid body passed to [`BuoyancyAccumulator`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FloatingBodyState {
    /// Center-of-mass position in world space (meters).
    pub position: Vec3,
    /// Orientation quaternion mapping local space to world space.
    pub rotation: Quat,
    /// World-space linear velocity of the center of mass (m/s).
    pub linear_velocity: Vec3,
    /// World-space angular velocity (rad/s).
    pub angular_velocity: Vec3,
}

impl Default for FloatingBodyState {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
        }
    }
}

impl FloatingBodyState {
    /// Transforms a body-local point offset into world space.
    #[must_use]
    pub fn point_world_position(&self, local_point: Vec3) -> Vec3 {
        self.position + self.rotation * local_point
    }

    /// Computes the world-space velocity of a body-local point (`v + ω × r`).
    #[must_use]
    pub fn point_world_velocity(&self, local_point: Vec3) -> Vec3 {
        let r = self.rotation * local_point;
        self.linear_velocity + self.angular_velocity.cross(r)
    }
}

/// Per-pontoon evaluation details emitted by [`BuoyancyAccumulator::accumulate_with_samples`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PontoonSample {
    /// World-space position of the pontoon center.
    pub world_position: Vec3,
    /// Sampled water surface height at the pontoon's XZ position.
    pub water_height: f32,
    /// Sampled water surface normal at the pontoon's XZ position.
    pub water_normal: Vec3,
    /// Signed depth clamped to `>= 0.0` (`(water_height - world_position.y).max(0.0)`).
    pub depth: f32,
    /// Clamped submergence fraction (`0.0..=1.0`).
    pub submergence: f32,
    /// Upward buoyancy force contributed by this pontoon (N).
    pub buoyancy_force: Vec3,
    /// Hydrodynamic drag force contributed by this pontoon (N).
    pub drag_force: Vec3,
    /// World-space torque about the center of mass contributed by this pontoon (N·m).
    pub torque: Vec3,
}

/// Accumulated forces, torques, and submergence telemetry for a single step.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct BuoyancyForceOutput {
    /// Total world-space force (`buoyancy_force + drag_force`) in Newtons.
    pub force: Vec3,
    /// Total world-space torque (pontoon torques + `angular_drag_torque`) in N·m.
    pub torque: Vec3,
    /// Pure Archimedes buoyancy force component in Newtons.
    pub buoyancy_force: Vec3,
    /// Pure translational hydrodynamic drag force component in Newtons.
    pub drag_force: Vec3,
    /// Pure rotational damping torque component in N·m.
    pub angular_drag_torque: Vec3,
    /// Total displaced fluid volume across all pontoons in m³.
    pub submerged_volume: f32,
    /// Volume-weighted average submergence fraction in `0.0..=1.0`.
    pub submerged_fraction: f32,
    /// Number of pontoons with strictly positive submergence.
    pub submerged_count: usize,
}

impl BuoyancyForceOutput {
    /// Returns `true` if at least one pontoon is submerged.
    #[must_use]
    pub fn is_submerged(&self) -> bool {
        self.submerged_count > 0
    }

    /// Returns `true` if upward buoyancy balances the body's weight within `tolerance` Newtons.
    #[must_use]
    pub fn is_floating_equilibrium(&self, body_mass: f32, gravity: f32, tolerance: f32) -> bool {
        let weight = finite_non_negative(body_mass) * finite_non_negative(gravity);
        (self.buoyancy_force.y - weight).abs() <= finite_non_negative(tolerance)
    }
}

/// Multi-point buoyancy and hydrodynamic drag force accumulator for a floating rigid body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuoyancyAccumulator {
    pontoons: Vec<BuoyancyPontoon>,
    fluid: FluidProperties,
}

impl Default for BuoyancyAccumulator {
    fn default() -> Self {
        Self::new(FluidProperties::default())
    }
}

impl BuoyancyAccumulator {
    /// Creates an empty accumulator with the given fluid properties.
    #[must_use]
    pub fn new(fluid: FluidProperties) -> Self {
        Self {
            pontoons: Vec::new(),
            fluid,
        }
    }

    /// Creates an accumulator initialized with a set of pontoons.
    #[must_use]
    pub fn with_pontoons(fluid: FluidProperties, pontoons: Vec<BuoyancyPontoon>) -> Self {
        Self { pontoons, fluid }
    }

    /// Builds a uniform rectangular grid of pontoons approximating a box hull.
    ///
    /// Grid dimensions of `0` are clamped to `1`. The `total_volume` is evenly distributed
    /// across all generated pontoons.
    #[must_use]
    pub fn box_hull(
        fluid: FluidProperties,
        half_extents: Vec3,
        total_volume: f32,
        grid_x: usize,
        grid_z: usize,
    ) -> Self {
        let nx = grid_x.max(1);
        let nz = grid_z.max(1);
        let hx = finite_non_negative(half_extents.x);
        let hy = finite_non_negative(half_extents.y);
        let hz = finite_non_negative(half_extents.z);
        let count = (nx * nz) as f32;
        let pontoon_volume = finite_non_negative(total_volume) / count;
        let cell_area = (2.0 * hx / nx as f32) * (2.0 * hz / nz as f32);

        let mut pontoons = Vec::with_capacity(nx * nz);
        for ix in 0..nx {
            let x = if nx == 1 {
                0.0
            } else {
                -hx + (ix as f32 + 0.5) * (2.0 * hx / nx as f32)
            };
            for iz in 0..nz {
                let z = if nz == 1 {
                    0.0
                } else {
                    -hz + (iz as f32 + 0.5) * (2.0 * hz / nz as f32)
                };
                pontoons.push(
                    BuoyancyPontoon::new(Vec3::new(x, 0.0, z), pontoon_volume, hy)
                        .with_drag(cell_area, 1.0, 1.0),
                );
            }
        }

        Self { pontoons, fluid }
    }

    /// Appends a pontoon to this accumulator.
    pub fn add_pontoon(&mut self, pontoon: BuoyancyPontoon) {
        self.pontoons.push(pontoon);
    }

    /// Returns a slice of all configured pontoons.
    #[must_use]
    pub fn pontoons(&self) -> &[BuoyancyPontoon] {
        &self.pontoons
    }

    /// Returns the active fluid properties.
    #[must_use]
    pub fn fluid(&self) -> FluidProperties {
        self.fluid
    }

    /// Replaces the active fluid properties.
    pub fn set_fluid(&mut self, fluid: FluidProperties) {
        self.fluid = fluid;
    }

    /// Returns the sum of all valid pontoon displacement volumes in m³.
    #[must_use]
    pub fn total_volume(&self) -> f32 {
        self.pontoons
            .iter()
            .map(|p| finite_non_negative(p.volume))
            .sum()
    }

    /// Returns the maximum upward buoyancy force (N) when all pontoons are fully submerged.
    #[must_use]
    pub fn max_buoyancy_force(&self) -> f32 {
        self.total_volume()
            * finite_non_negative(self.fluid.density)
            * finite_non_negative(self.fluid.gravity)
    }

    /// Accumulates buoyancy, hydrodynamic drag, and torque across all pontoons without allocating.
    #[must_use]
    pub fn accumulate(
        &self,
        body: &FloatingBodyState,
        surface: &dyn WaterSurface,
    ) -> BuoyancyForceOutput {
        self.accumulate_inner(body, surface, None)
    }

    /// Accumulates forces and writes per-pontoon diagnostics into `samples_out`.
    ///
    /// Existing contents of `samples_out` are cleared before sampling.
    pub fn accumulate_with_samples(
        &self,
        body: &FloatingBodyState,
        surface: &dyn WaterSurface,
        samples_out: &mut Vec<PontoonSample>,
    ) -> BuoyancyForceOutput {
        samples_out.clear();
        samples_out.reserve(self.pontoons.len());
        self.accumulate_inner(body, surface, Some(samples_out))
    }

    /// Advances `body` by one symplectic Euler step under gravity, buoyancy, and drag.
    ///
    /// `inertia` specifies local-space diagonal principal moments of inertia (kg·m²).
    /// Non-positive or non-finite components disable rotation on that axis.
    /// If `dt <= 0.0` or `mass <= 0.0`, the state is not modified and forces are returned.
    pub fn step_body_euler(
        &self,
        body: &mut FloatingBodyState,
        surface: &dyn WaterSurface,
        mass: f32,
        inertia: Vec3,
        dt: f32,
    ) -> BuoyancyForceOutput {
        let output = self.accumulate(body, surface);
        if !dt.is_finite() || dt <= 0.0 || !mass.is_finite() || mass <= 0.0 {
            return output;
        }

        let gravity = finite_non_negative(self.fluid.gravity);
        let total_force = output.force + Vec3::new(0.0, -mass * gravity, 0.0);
        body.linear_velocity += (total_force / mass) * dt;
        body.position += body.linear_velocity * dt;

        let local_torque = body.rotation.inverse() * output.torque;
        let local_alpha = Vec3::new(
            safe_div(local_torque.x, inertia.x),
            safe_div(local_torque.y, inertia.y),
            safe_div(local_torque.z, inertia.z),
        );
        body.angular_velocity += (body.rotation * local_alpha) * dt;

        let omega_len = body.angular_velocity.length();
        if omega_len > 1e-8 && omega_len.is_finite() {
            let delta_rot =
                Quat::from_axis_angle(body.angular_velocity / omega_len, omega_len * dt);
            body.rotation = (delta_rot * body.rotation).normalize();
        }

        output
    }

    fn accumulate_inner(
        &self,
        body: &FloatingBodyState,
        surface: &dyn WaterSurface,
        mut samples_out: Option<&mut Vec<PontoonSample>>,
    ) -> BuoyancyForceOutput {
        let mut output = BuoyancyForceOutput::default();
        let density = finite_non_negative(self.fluid.density);
        let gravity = finite_non_negative(self.fluid.gravity);
        let linear_drag = finite_non_negative(self.fluid.linear_drag);
        let quad_drag = finite_non_negative(self.fluid.quadratic_drag);
        let angular_drag = finite_non_negative(self.fluid.angular_drag);

        let mut total_volume = 0.0_f32;
        let mut total_pontoon_torque = Vec3::ZERO;

        for pontoon in &self.pontoons {
            let vol = finite_non_negative(pontoon.volume);
            total_volume += vol;

            let lever_arm = body.rotation * pontoon.local_position;
            let world_pos = body.position + lever_arm;
            let water_height = surface.height_at(world_pos.x, world_pos.z);
            let water_normal = surface.normal_at(world_pos.x, world_pos.z);
            let submergence = pontoon.submergence(world_pos.y, water_height);
            let depth = if water_height.is_finite() && world_pos.y.is_finite() {
                (water_height - world_pos.y).max(0.0)
            } else {
                0.0
            };

            let mut buoyancy_force = Vec3::ZERO;
            let mut drag_force = Vec3::ZERO;
            let mut torque = Vec3::ZERO;

            if submergence > 0.0 {
                output.submerged_count += 1;
                let displaced = vol * submergence;
                output.submerged_volume += displaced;

                buoyancy_force = Vec3::new(0.0, density * gravity * displaced, 0.0);

                let area = finite_non_negative(pontoon.drag_area);
                if area > 0.0 {
                    let point_vel = body.linear_velocity + body.angular_velocity.cross(lever_arm);
                    let flow = surface
                        .flow_at(world_pos.x, world_pos.z)
                        .unwrap_or(self.fluid.flow_velocity);
                    let v_rel = point_vel - flow;
                    let speed_sq = v_rel.length_squared();
                    if speed_sq > 1e-12 && speed_sq.is_finite() {
                        let speed = speed_sq.sqrt();
                        let lin_coeff = linear_drag
                            * finite_non_negative(pontoon.linear_drag_scale)
                            * area
                            * submergence;
                        let q_coeff = 0.5
                            * density
                            * quad_drag
                            * finite_non_negative(pontoon.quadratic_drag_scale)
                            * area
                            * submergence;
                        let drag_mag = lin_coeff * speed + q_coeff * speed_sq;
                        drag_force = -(v_rel / speed) * drag_mag;
                    }
                }

                let pontoon_force = buoyancy_force + drag_force;
                torque = lever_arm.cross(pontoon_force);

                output.buoyancy_force += buoyancy_force;
                output.drag_force += drag_force;
                total_pontoon_torque += torque;
            }

            if let Some(samples) = samples_out.as_deref_mut() {
                samples.push(PontoonSample {
                    world_position: world_pos,
                    water_height,
                    water_normal,
                    depth,
                    submergence,
                    buoyancy_force,
                    drag_force,
                    torque,
                });
            }
        }

        output.submerged_fraction = if total_volume > 0.0 {
            (output.submerged_volume / total_volume).clamp(0.0, 1.0)
        } else {
            0.0
        };

        if output.submerged_fraction > 0.0 {
            output.angular_drag_torque =
                -body.angular_velocity * (angular_drag * output.submerged_fraction);
        }

        output.force = output.buoyancy_force + output.drag_force;
        output.torque = total_pontoon_torque + output.angular_drag_torque;
        output
    }
}

#[inline]
fn finite_non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn safe_div(numerator: f32, denominator: f32) -> f32 {
    if denominator.is_finite() && denominator > 0.0 && numerator.is_finite() {
        numerator / denominator
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FlowWaterSurface {
        level: f32,
        flow: Vec3,
    }

    impl WaterSurface for FlowWaterSurface {
        fn height_at(&self, _x: f32, _z: f32) -> f32 {
            self.level
        }

        fn flow_at(&self, _x: f32, _z: f32) -> Option<Vec3> {
            Some(self.flow)
        }
    }

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn fully_above_water_produces_zero_forces_and_torques() {
        let acc = BuoyancyAccumulator::box_hull(
            FluidProperties::fresh_water(),
            Vec3::new(1.0, 0.5, 2.0),
            4.0,
            2,
            2,
        );
        let body = FloatingBodyState {
            position: Vec3::new(0.0, 5.0, 0.0),
            linear_velocity: Vec3::new(3.0, -2.0, 1.0),
            angular_velocity: Vec3::new(0.5, 1.0, -0.5),
            ..Default::default()
        };
        let out = acc.accumulate(&body, &FlatWaterSurface::new(0.0));

        assert!(!out.is_submerged());
        assert_eq!(out.submerged_count, 0);
        assert_eq!(out.submerged_volume, 0.0);
        assert_eq!(out.submerged_fraction, 0.0);
        assert_eq!(out.force, Vec3::ZERO);
        assert_eq!(out.torque, Vec3::ZERO);
        assert_eq!(out.angular_drag_torque, Vec3::ZERO);
    }

    #[test]
    fn fully_submerged_matches_archimedes_principle() {
        let fluid = FluidProperties::seawater().with_drag(0.0, 0.0, 0.0);
        let volume = 2.5;
        let acc = BuoyancyAccumulator::with_pontoons(
            fluid,
            vec![BuoyancyPontoon::new(Vec3::ZERO, volume, 0.5)],
        );
        let body = FloatingBodyState {
            position: Vec3::new(0.0, -10.0, 0.0),
            ..Default::default()
        };

        let out = acc.accumulate(&body, &FlatWaterSurface::new(0.0));
        let expected = SEAWATER_DENSITY * DEFAULT_GRAVITY * volume;

        assert!(out.is_submerged());
        assert_eq!(out.submerged_count, 1);
        assert!(approx_eq(out.submerged_volume, volume, 1e-5));
        assert!(approx_eq(out.submerged_fraction, 1.0, 1e-6));
        assert!(approx_eq(out.buoyancy_force.y, expected, 1e-2));
        assert!(approx_eq(out.force.x, 0.0, 1e-5));
        assert!(approx_eq(out.force.z, 0.0, 1e-5));
        assert_eq!(out.torque, Vec3::ZERO);
    }

    #[test]
    fn half_submerged_pontoon_and_zero_radius_step() {
        let pontoon = BuoyancyPontoon::new(Vec3::ZERO, 1.0, 1.0);
        assert!(approx_eq(pontoon.submergence(2.0, 0.0), 0.0, 1e-6));
        assert!(approx_eq(pontoon.submergence(1.0, 0.0), 0.0, 1e-6));
        assert!(approx_eq(pontoon.submergence(0.0, 0.0), 0.5, 1e-6));
        assert!(approx_eq(pontoon.submergence(-1.0, 0.0), 1.0, 1e-6));
        assert!(approx_eq(pontoon.submergence(-5.0, 0.0), 1.0, 1e-6));

        let step_pontoon = BuoyancyPontoon::new(Vec3::ZERO, 1.0, 0.0);
        assert_eq!(step_pontoon.submergence(0.01, 0.0), 0.0);
        assert_eq!(step_pontoon.submergence(0.0, 0.0), 0.0);
        assert_eq!(step_pontoon.submergence(-0.01, 0.0), 1.0);
    }

    #[test]
    fn tilted_hull_generates_righting_torque() {
        let fluid = FluidProperties::fresh_water().with_drag(0.0, 0.0, 0.0);
        let acc = BuoyancyAccumulator::with_pontoons(
            fluid,
            vec![
                BuoyancyPontoon::new(Vec3::new(0.0, 0.0, 1.0), 1.0, 0.5), // bow
                BuoyancyPontoon::new(Vec3::new(0.0, 0.0, -1.0), 1.0, 0.5), // stern
            ],
        );
        // Pitch bow (+Z) downward into water using positive rotation around +X.
        let body = FloatingBodyState {
            position: Vec3::ZERO,
            rotation: Quat::from_rotation_x(0.35),
            ..Default::default()
        };

        let out = acc.accumulate(&body, &FlatWaterSurface::new(0.0));
        assert!(out.buoyancy_force.y > 0.0);
        // Bow at +Z is deeper, so righting torque must be negative around +X (lifting +Z toward +Y).
        assert!(
            out.torque.x < 0.0,
            "expected negative X righting torque, got {}",
            out.torque.x
        );
        assert!(approx_eq(out.torque.y, 0.0, 1e-4));
        assert!(approx_eq(out.torque.z, 0.0, 1e-4));
    }

    #[test]
    fn linear_and_quadratic_drag_oppose_velocity() {
        let fluid = FluidProperties::fresh_water().with_drag(10.0, 0.5, 0.0);
        let pontoon = BuoyancyPontoon::new(Vec3::ZERO, 1.0, 1.0).with_drag(2.0, 1.0, 1.0);
        let acc = BuoyancyAccumulator::with_pontoons(fluid, vec![pontoon]);
        let body = FloatingBodyState {
            position: Vec3::new(0.0, -5.0, 0.0), // fully submerged
            linear_velocity: Vec3::new(4.0, 0.0, 0.0),
            ..Default::default()
        };

        let out = acc.accumulate(&body, &FlatWaterSurface::new(0.0));
        // lin = 10 * 1 * 2 * 1 * 4 = 80
        // quad = 0.5 * 1000 * 0.5 * 1 * 2 * 1 * 16 = 8000
        let expected_drag_x = -(80.0 + 8000.0);
        assert!(approx_eq(out.drag_force.x, expected_drag_x, 1e-2));
        assert!(approx_eq(out.drag_force.y, 0.0, 1e-4));
        assert!(approx_eq(out.drag_force.z, 0.0, 1e-4));
    }

    #[test]
    fn fluid_flow_and_surface_override_push_stationary_body() {
        let fluid = FluidProperties::fresh_water()
            .with_drag(5.0, 0.0, 0.0)
            .with_flow(Vec3::new(2.0, 0.0, 0.0));
        let acc = BuoyancyAccumulator::with_pontoons(
            fluid,
            vec![BuoyancyPontoon::new(Vec3::ZERO, 1.0, 1.0).with_drag(1.0, 1.0, 0.0)],
        );
        let body = FloatingBodyState {
            position: Vec3::new(0.0, -2.0, 0.0),
            ..Default::default()
        };

        let out_default = acc.accumulate(&body, &FlatWaterSurface::new(0.0));
        assert!(out_default.drag_force.x > 0.0);
        assert!(approx_eq(out_default.drag_force.x, 10.0, 1e-4));

        let custom_surface = FlowWaterSurface {
            level: 0.0,
            flow: Vec3::new(0.0, 0.0, -3.0),
        };
        let out_override = acc.accumulate(&body, &custom_surface);
        assert!(approx_eq(out_override.drag_force.x, 0.0, 1e-4));
        assert!(approx_eq(out_override.drag_force.z, -15.0, 1e-4));
    }

    #[test]
    fn angular_drag_opposes_rotation_scaled_by_submergence() {
        let fluid = FluidProperties::fresh_water().with_drag(0.0, 0.0, 20.0);
        let acc = BuoyancyAccumulator::with_pontoons(
            fluid,
            vec![BuoyancyPontoon::new(Vec3::ZERO, 1.0, 1.0)],
        );
        let body = FloatingBodyState {
            position: Vec3::ZERO, // half submerged (0.5)
            angular_velocity: Vec3::new(0.0, 2.0, 0.0),
            ..Default::default()
        };

        let out = acc.accumulate(&body, &FlatWaterSurface::new(0.0));
        assert!(approx_eq(out.submerged_fraction, 0.5, 1e-5));
        assert!(approx_eq(out.angular_drag_torque.y, -20.0, 1e-4));
    }

    #[test]
    fn wave_water_surface_height_normal_and_degenerate_fallback() {
        let wave = WaveWaterSurface {
            base_level: 1.0,
            amplitude: 0.5,
            wavelength: TAU, // k = 1.0
            speed: 0.0,
            direction: Vec3::X,
            time: 0.0,
        };
        assert!(approx_eq(wave.height_at(0.0, 0.0), 1.0, 1e-5));
        assert!(approx_eq(wave.height_at(PI * 0.5, 0.0), 1.5, 1e-5));
        let normal_origin = wave.normal_at(0.0, 0.0);
        assert!(normal_origin.x < 0.0);
        assert!(normal_origin.y > 0.0);
        assert!(approx_eq(normal_origin.length(), 1.0, 1e-5));

        let flat_fallback = WaveWaterSurface {
            wavelength: 0.0,
            ..wave
        };
        assert_eq!(flat_fallback.height_at(3.0, 4.0), 1.0);
        assert_eq!(flat_fallback.normal_at(3.0, 4.0), Vec3::Y);
    }

    #[test]
    fn box_hull_preserves_total_volume_and_clamps_zero_grid() {
        let acc = BuoyancyAccumulator::box_hull(
            FluidProperties::fresh_water(),
            Vec3::new(2.0, 0.5, 3.0),
            12.0,
            0,
            3,
        );
        assert_eq!(acc.pontoons().len(), 3);
        assert!(approx_eq(acc.total_volume(), 12.0, 1e-5));
        assert!(approx_eq(
            acc.max_buoyancy_force(),
            12.0 * FRESH_WATER_DENSITY * DEFAULT_GRAVITY,
            1e-1
        ));
    }

    #[test]
    fn accumulate_with_samples_clears_buffer_and_matches_totals() {
        let acc = BuoyancyAccumulator::box_hull(
            FluidProperties::fresh_water(),
            Vec3::new(1.0, 0.5, 1.0),
            4.0,
            2,
            2,
        );
        let body = FloatingBodyState {
            position: Vec3::new(0.0, -0.2, 0.0),
            linear_velocity: Vec3::new(1.0, -0.5, 0.0),
            ..Default::default()
        };
        let surface = FlatWaterSurface::new(0.0);

        let mut samples = vec![PontoonSample {
            world_position: Vec3::splat(99.0),
            water_height: 99.0,
            water_normal: Vec3::Y,
            depth: 99.0,
            submergence: 1.0,
            buoyancy_force: Vec3::ZERO,
            drag_force: Vec3::ZERO,
            torque: Vec3::ZERO,
        }];
        let out_sampled = acc.accumulate_with_samples(&body, &surface, &mut samples);
        let out_direct = acc.accumulate(&body, &surface);

        assert_eq!(samples.len(), 4);
        assert_eq!(out_sampled, out_direct);
        let sum_buoy: Vec3 = samples.iter().map(|s| s.buoyancy_force).sum();
        assert!(approx_eq(
            (sum_buoy - out_sampled.buoyancy_force).length(),
            0.0,
            1e-3
        ));
    }

    #[test]
    fn handles_empty_and_invalid_inputs_gracefully() {
        let empty = BuoyancyAccumulator::new(FluidProperties::fresh_water());
        let mut body = FloatingBodyState::default();
        let out = empty.step_body_euler(
            &mut body,
            &FlatWaterSurface::new(0.0),
            100.0,
            Vec3::ONE,
            0.0,
        );
        assert_eq!(out, BuoyancyForceOutput::default());
        assert_eq!(body.position, Vec3::ZERO);

        let invalid = BuoyancyAccumulator::with_pontoons(
            FluidProperties {
                density: -500.0,
                gravity: f32::NAN,
                ..Default::default()
            },
            vec![BuoyancyPontoon::new(Vec3::ZERO, -2.0, f32::INFINITY)],
        );
        let out_invalid = invalid.accumulate(&body, &FlatWaterSurface::new(0.0));
        assert_eq!(out_invalid.force, Vec3::ZERO);
        assert_eq!(out_invalid.torque, Vec3::ZERO);
    }

    #[test]
    fn step_body_euler_settles_buoyant_body_near_equilibrium() {
        let fluid = FluidProperties::fresh_water().with_drag(800.0, 1.0, 500.0);
        let acc = BuoyancyAccumulator::box_hull(fluid, Vec3::new(1.0, 1.0, 1.0), 2.0, 2, 2);
        let mass = 1000.0; // half the displaced fresh water mass -> floats near y = 0.0
        let inertia = Vec3::splat(500.0);
        let mut body = FloatingBodyState {
            position: Vec3::new(0.0, -0.4, 0.0),
            ..Default::default()
        };
        let surface = FlatWaterSurface::new(0.0);

        let mut last = BuoyancyForceOutput::default();
        for _ in 0..400 {
            last = acc.step_body_euler(&mut body, &surface, mass, inertia, 1.0 / 60.0);
        }

        assert!(approx_eq(body.position.y, 0.0, 0.05));
        assert!(last.is_floating_equilibrium(mass, DEFAULT_GRAVITY, 250.0));
    }

    #[test]
    fn serde_json_round_trip() {
        let acc = BuoyancyAccumulator::box_hull(
            FluidProperties::seawater().with_flow(Vec3::new(1.0, 0.0, -0.5)),
            Vec3::new(1.5, 0.5, 2.5),
            6.0,
            2,
            2,
        );
        let json = serde_json::to_string(&acc).expect("serialize buoyancy accumulator");
        let restored: BuoyancyAccumulator =
            serde_json::from_str(&json).expect("deserialize buoyancy accumulator");
        assert_eq!(acc, restored);
    }
}
