//! Lightweight 3D Smoothed Particle Hydrodynamics (SPH) fluid solver.
//!
//! Implements the classic Müller et al. (2003) 3D smoothing kernels:
//! - **Poly6** kernel for density estimation
//! - **Spiky** kernel gradient for symmetric pressure forces
//! - **Viscosity** kernel Laplacian for viscous damping forces
//!
//! Designed as a small, dependency-free, CPU-side simulation core suitable for
//! prototyping, gameplay effects, and deterministic tests.

use std::f32::consts::PI;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Precomputed normalization constants for 3D Müller et al. (2003) SPH kernels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SphKernels {
    h: f32,
    h2: f32,
    poly6_coeff: f32,
    spiky_grad_coeff: f32,
    viscosity_laplacian_coeff: f32,
}

impl SphKernels {
    /// Creates kernel constants for the given smoothing radius `h`.
    ///
    /// # Panics
    ///
    /// Panics if `h` is not finite or not strictly positive.
    #[must_use]
    pub fn new(h: f32) -> Self {
        assert!(
            h.is_finite() && h > 0.0,
            "smoothing radius h must be finite and > 0.0, got {h}"
        );
        let h2 = h * h;
        let h6 = h2 * h2 * h2;
        let h9 = h6 * h2 * h;
        Self {
            h,
            h2,
            poly6_coeff: 315.0 / (64.0 * PI * h9),
            spiky_grad_coeff: -45.0 / (PI * h6),
            viscosity_laplacian_coeff: 45.0 / (PI * h6),
        }
    }

    /// Returns the smoothing radius `h`.
    #[must_use]
    pub fn h(&self) -> f32 {
        self.h
    }

    /// Returns the squared smoothing radius `h²`.
    #[must_use]
    pub fn h_squared(&self) -> f32 {
        self.h2
    }

    /// Evaluates the 3D Poly6 kernel `W_poly6(r², h)`.
    ///
    /// Returns `0.0` when `r_sq < 0.0` or `r_sq >= h²` (or non-finite).
    #[must_use]
    pub fn poly6(&self, r_sq: f32) -> f32 {
        if !r_sq.is_finite() || r_sq < 0.0 || r_sq >= self.h2 {
            return 0.0;
        }
        let diff = self.h2 - r_sq;
        self.poly6_coeff * diff * diff * diff
    }

    /// Evaluates the gradient of the 3D Spiky kernel `∇W_spiky(r, h)`.
    ///
    /// The returned vector points toward the origin (opposite to `r`) because
    /// the kernel decreases with distance. Returns [`Vec3::ZERO`] when `r` is
    /// zero-length, non-finite, or outside the support radius `h`.
    #[must_use]
    pub fn spiky_grad(&self, r: Vec3) -> Vec3 {
        if !r.is_finite() {
            return Vec3::ZERO;
        }
        let r_len = r.length();
        if r_len <= f32::EPSILON || r_len >= self.h {
            return Vec3::ZERO;
        }
        let diff = self.h - r_len;
        let scale = self.spiky_grad_coeff * diff * diff / r_len;
        r * scale
    }

    /// Evaluates the Laplacian of the 3D Viscosity kernel `∇²W_visc(|r|, h)`.
    ///
    /// Always non-negative inside support `[0, h)`. Returns `0.0` when
    /// `r_len < 0.0`, `r_len >= h`, or non-finite.
    #[must_use]
    pub fn viscosity_laplacian(&self, r_len: f32) -> f32 {
        if !r_len.is_finite() || r_len < 0.0 || r_len >= self.h {
            return 0.0;
        }
        self.viscosity_laplacian_coeff * (self.h - r_len)
    }
}

/// Configuration parameters for an [`SphSimulation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SphConfig {
    /// Kernel smoothing radius `h` (must be finite and `> 0.0`).
    pub smoothing_radius: f32,
    /// Target rest density `ρ₀`.
    pub rest_density: f32,
    /// Pressure stiffness (ideal gas constant) `k`.
    pub gas_constant: f32,
    /// Dynamic viscosity coefficient `μ`.
    pub viscosity: f32,
    /// Mass of each individual fluid particle `m`.
    pub particle_mass: f32,
    /// Constant external gravitational acceleration.
    pub gravity: Vec3,
    /// Restitution / damping factor applied when a particle bounces off a bound (`0..=1`).
    pub damping: f32,
    /// Minimum corner of the axis-aligned simulation bounding box.
    pub bounds_min: Vec3,
    /// Maximum corner of the axis-aligned simulation bounding box.
    pub bounds_max: Vec3,
    /// Maximum allowed particle speed for stability (values `<= 0.0` disable clamping).
    pub max_speed: f32,
}

impl Default for SphConfig {
    fn default() -> Self {
        Self {
            smoothing_radius: 0.2,
            rest_density: 1000.0,
            gas_constant: 2000.0,
            viscosity: 3.5,
            particle_mass: 0.5,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            damping: 0.5,
            bounds_min: Vec3::new(-1.0, 0.0, -1.0),
            bounds_max: Vec3::new(1.0, 2.0, 1.0),
            max_speed: 25.0,
        }
    }
}

/// A single particle in an [`SphSimulation`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SphParticle {
    /// World-space position.
    pub position: Vec3,
    /// Linear velocity.
    pub velocity: Vec3,
    /// Accumulated force for the current simulation step.
    pub force: Vec3,
    /// Computed local density `ρ`.
    pub density: f32,
    /// Computed scalar pressure `p`.
    pub pressure: f32,
}

impl SphParticle {
    /// Creates a stationary particle at `position`.
    #[must_use]
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            velocity: Vec3::ZERO,
            force: Vec3::ZERO,
            density: 0.0,
            pressure: 0.0,
        }
    }

    /// Creates a particle at `position` with an initial `velocity`.
    #[must_use]
    pub fn with_velocity(position: Vec3, velocity: Vec3) -> Self {
        Self {
            position,
            velocity,
            force: Vec3::ZERO,
            density: 0.0,
            pressure: 0.0,
        }
    }
}

/// Lightweight 3D SPH fluid simulation state and stepper.
#[derive(Debug, Clone)]
pub struct SphSimulation {
    config: SphConfig,
    kernels: SphKernels,
    particles: Vec<SphParticle>,
}

impl SphSimulation {
    /// Minimum density guard to prevent division by zero.
    const MIN_DENSITY: f32 = 1e-6;
    /// Squared distance below which two distinct particles are treated as coincident.
    const COINCIDENT_DIST_SQ: f32 = 1e-12;

    /// Creates an empty SPH simulation with the given `config`.
    ///
    /// # Panics
    ///
    /// Panics if `config.smoothing_radius` is not finite or not strictly positive.
    #[must_use]
    pub fn new(config: SphConfig) -> Self {
        let kernels = SphKernels::new(config.smoothing_radius);
        Self {
            config,
            kernels,
            particles: Vec::new(),
        }
    }

    /// Creates an SPH simulation initialized with `particles`.
    ///
    /// # Panics
    ///
    /// Panics if `config.smoothing_radius` is not finite or not strictly positive.
    #[must_use]
    pub fn with_particles(config: SphConfig, particles: Vec<SphParticle>) -> Self {
        let kernels = SphKernels::new(config.smoothing_radius);
        Self {
            config,
            kernels,
            particles,
        }
    }

    /// Returns a reference to the simulation configuration.
    #[must_use]
    pub fn config(&self) -> &SphConfig {
        &self.config
    }

    /// Returns a reference to the precomputed SPH kernels.
    #[must_use]
    pub fn kernels(&self) -> &SphKernels {
        &self.kernels
    }

    /// Returns a read-only slice of all particles.
    #[must_use]
    pub fn particles(&self) -> &[SphParticle] {
        &self.particles
    }

    /// Returns a mutable slice of all particles.
    pub fn particles_mut(&mut self) -> &mut [SphParticle] {
        &mut self.particles
    }

    /// Adds a single particle to the simulation.
    pub fn add_particle(&mut self, particle: SphParticle) {
        self.particles.push(particle);
    }

    /// Spawns a 3D regular lattice of stationary particles starting at `origin`.
    pub fn spawn_grid(&mut self, origin: Vec3, counts: [usize; 3], spacing: f32) {
        let [nx, ny, nz] = counts;
        self.particles.reserve(nx * ny * nz);
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let offset = Vec3::new(x as f32, y as f32, z as f32) * spacing;
                    self.particles.push(SphParticle::new(origin + offset));
                }
            }
        }
    }

    /// Computes particle densities via the Poly6 kernel and pressures via a
    /// clamped ideal-gas state equation `p = max(0, k * (ρ - ρ₀))`.
    ///
    /// Clamping negative pressures prevents tensile clumping artifacts in sparse
    /// regions while preserving repulsion under compression.
    pub fn compute_density_and_pressure(&mut self) {
        let n = self.particles.len();
        let mass = self.config.particle_mass;
        let rest_density = self.config.rest_density;
        let gas_constant = self.config.gas_constant;

        for i in 0..n {
            let pos_i = self.particles[i].position;
            let mut density = 0.0_f32;

            for j in 0..n {
                let diff = pos_i - self.particles[j].position;
                let r_sq = diff.length_squared();
                density += mass * self.kernels.poly6(r_sq);
            }

            let clamped_density = density.max(Self::MIN_DENSITY);
            self.particles[i].density = clamped_density;
            self.particles[i].pressure = (gas_constant * (clamped_density - rest_density)).max(0.0);
        }
    }

    /// Computes pressure (Spiky gradient), viscosity (Viscosity Laplacian), and
    /// gravity forces for all particles.
    ///
    /// Must be called after [`Self::compute_density_and_pressure`] so densities
    /// and pressures are up to date.
    pub fn compute_forces(&mut self) {
        let n = self.particles.len();
        let mass = self.config.particle_mass;
        let viscosity = self.config.viscosity;
        let gravity = self.config.gravity;
        let h2 = self.kernels.h_squared();

        for i in 0..n {
            let pos_i = self.particles[i].position;
            let vel_i = self.particles[i].velocity;
            let density_i = self.particles[i].density.max(Self::MIN_DENSITY);
            let pressure_i = self.particles[i].pressure;

            let mut f_pressure = Vec3::ZERO;
            let mut f_viscosity = Vec3::ZERO;

            for j in 0..n {
                if i == j {
                    continue;
                }
                let r_vec = pos_i - self.particles[j].position;
                let r_sq = r_vec.length_squared();
                if r_sq >= h2 || r_sq <= Self::COINCIDENT_DIST_SQ {
                    continue;
                }

                let density_j = self.particles[j].density.max(Self::MIN_DENSITY);
                let pressure_j = self.particles[j].pressure;
                let r_len = r_sq.sqrt();

                // Symmetric pressure force: -m * (p_i + p_j) / (2 * rho_j) * grad W_spiky(r)
                let pressure_term = -mass * (pressure_i + pressure_j) / (2.0 * density_j);
                f_pressure += self.kernels.spiky_grad(r_vec) * pressure_term;

                // Viscosity force: mu * m * (v_j - v_i) / rho_j * laplacian W_visc(|r|)
                let vel_diff = self.particles[j].velocity - vel_i;
                let visc_term =
                    viscosity * mass / density_j * self.kernels.viscosity_laplacian(r_len);
                f_viscosity += vel_diff * visc_term;
            }

            let f_gravity = gravity * density_i;
            self.particles[i].force = f_pressure + f_viscosity + f_gravity;
        }
    }

    /// Advances particle velocities and positions by `dt` using semi-implicit
    /// Euler integration and enforces AABB boundary containment.
    ///
    /// Non-positive or non-finite `dt` values are ignored as a safe no-op.
    pub fn integrate(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }

        let bounds_min = self.config.bounds_min;
        let bounds_max = self.config.bounds_max;
        let damping = self.config.damping.clamp(0.0, 1.0);
        let max_speed = self.config.max_speed;

        for p in &mut self.particles {
            let inv_density = 1.0 / p.density.max(Self::MIN_DENSITY);
            let acceleration = p.force * inv_density;
            p.velocity += acceleration * dt;

            if max_speed.is_finite() && max_speed > 0.0 {
                let speed_sq = p.velocity.length_squared();
                if speed_sq > max_speed * max_speed {
                    p.velocity *= max_speed / speed_sq.sqrt();
                }
            }

            p.position += p.velocity * dt;

            // Axis-aligned bounding box containment with damped reflection.
            if p.position.x < bounds_min.x {
                p.position.x = bounds_min.x;
                p.velocity.x = p.velocity.x.abs() * damping;
            } else if p.position.x > bounds_max.x {
                p.position.x = bounds_max.x;
                p.velocity.x = -p.velocity.x.abs() * damping;
            }

            if p.position.y < bounds_min.y {
                p.position.y = bounds_min.y;
                p.velocity.y = p.velocity.y.abs() * damping;
            } else if p.position.y > bounds_max.y {
                p.position.y = bounds_max.y;
                p.velocity.y = -p.velocity.y.abs() * damping;
            }

            if p.position.z < bounds_min.z {
                p.position.z = bounds_min.z;
                p.velocity.z = p.velocity.z.abs() * damping;
            } else if p.position.z > bounds_max.z {
                p.position.z = bounds_max.z;
                p.velocity.z = -p.velocity.z.abs() * damping;
            }
        }
    }

    /// Runs one complete SPH substep: density/pressure, forces, and integration.
    ///
    /// Non-positive or non-finite `dt` values are ignored as a safe no-op.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if !self.solve_blood() {
            self.compute_density_and_pressure();
            self.compute_forces();
        }
        self.integrate(dt);
    }

    /// Fills density, pressure and force from the optional Blood kernel, which
    /// visits only nearby particles. Sums run in another order than in the Rust
    /// solver, so results agree to rounding error rather than bit for bit.
    fn solve_blood(&mut self) -> bool {
        let Some(blood) = cairn_blood::kernels() else {
            return false;
        };
        let n = self.particles.len();
        let mut state = vec![0.0; 6 * n];
        for (i, p) in self.particles.iter().enumerate() {
            let values = p
                .position
                .to_array()
                .into_iter()
                .chain(p.velocity.to_array());
            for (block, value) in values.enumerate() {
                state[block * n + i] = value;
            }
        }
        let params = cairn_blood::FluidParams {
            smoothing_radius: self.kernels.h,
            particle_mass: self.config.particle_mass,
            rest_density: self.config.rest_density,
            gas_constant: self.config.gas_constant,
            viscosity: self.config.viscosity,
            gravity: self.config.gravity.to_array(),
            poly6: self.kernels.poly6_coeff,
            spiky_gradient: self.kernels.spiky_grad_coeff,
            viscosity_laplacian: self.kernels.viscosity_laplacian_coeff,
        };
        let Some(solved) = blood.sph_solve(&params, &state) else {
            return false;
        };
        for (i, p) in self.particles.iter_mut().enumerate() {
            p.density = solved[i];
            p.pressure = solved[n + i];
            p.force = Vec3::new(solved[2 * n + i], solved[3 * n + i], solved[4 * n + i]);
        }
        true
    }

    /// Computes total kinetic energy `∑ 0.5 * m * |v|²` across all particles.
    #[must_use]
    pub fn total_kinetic_energy(&self) -> f32 {
        let half_mass = 0.5 * self.config.particle_mass;
        self.particles
            .iter()
            .map(|p| half_mass * p.velocity.length_squared())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn kernels_zero_outside_support_and_invalid_inputs() {
        let h = 0.25_f32;
        let k = SphKernels::new(h);

        // Poly6 boundary and out-of-range checks.
        assert_eq!(k.poly6(h * h), 0.0);
        assert_eq!(k.poly6(h * h + 0.1), 0.0);
        assert_eq!(k.poly6(-0.01), 0.0);
        assert_eq!(k.poly6(f32::NAN), 0.0);
        assert_eq!(k.poly6(f32::INFINITY), 0.0);
        assert!(k.poly6(0.0) > 0.0);

        // Spiky gradient boundary and degenerate vector checks.
        assert_eq!(k.spiky_grad(Vec3::ZERO), Vec3::ZERO);
        assert_eq!(k.spiky_grad(Vec3::new(h, 0.0, 0.0)), Vec3::ZERO);
        assert_eq!(k.spiky_grad(Vec3::new(h + 0.1, 0.0, 0.0)), Vec3::ZERO);
        assert_eq!(k.spiky_grad(Vec3::new(f32::NAN, 0.0, 0.0)), Vec3::ZERO);

        // Viscosity Laplacian boundary and out-of-range checks.
        assert_eq!(k.viscosity_laplacian(h), 0.0);
        assert_eq!(k.viscosity_laplacian(h + 0.05), 0.0);
        assert_eq!(k.viscosity_laplacian(-0.1), 0.0);
        assert_eq!(k.viscosity_laplacian(f32::NAN), 0.0);
        assert!(k.viscosity_laplacian(0.0) > 0.0);
    }

    #[test]
    #[should_panic(expected = "smoothing radius h must be finite and > 0.0")]
    fn kernels_reject_zero_radius() {
        let _ = SphKernels::new(0.0);
    }

    #[test]
    #[should_panic(expected = "smoothing radius h must be finite and > 0.0")]
    fn kernels_reject_negative_radius() {
        let _ = SphKernels::new(-0.5);
    }

    #[test]
    fn poly6_normalizes_numerically_in_3d() {
        // ∫_0^h 4π r² W_poly6(r², h) dr == 1.0
        let h = 0.5_f32;
        let k = SphKernels::new(h);
        let steps = 2000_usize;
        let dr = h / steps as f32;
        let mut integral = 0.0_f32;
        for i in 0..steps {
            let r = (i as f32 + 0.5) * dr;
            integral += 4.0 * PI * r * r * k.poly6(r * r) * dr;
        }
        assert!(
            approx_eq(integral, 1.0, 1e-3),
            "expected poly6 integral ≈ 1.0, got {integral}"
        );
    }

    #[test]
    fn spiky_grad_points_toward_origin_and_is_radial() {
        let k = SphKernels::new(0.4);
        let r = Vec3::new(0.1, 0.2, 0.05);
        let g = k.spiky_grad(r);
        assert!(g.dot(r) < 0.0, "spiky gradient must point toward origin");

        let g_opp = k.spiky_grad(-r);
        assert!(
            (g + g_opp).length() < 1e-4,
            "spiky gradient must be antisymmetric"
        );
    }

    #[test]
    fn empty_simulation_step_is_safe() {
        let mut sim = SphSimulation::new(SphConfig::default());
        sim.step(0.016);
        assert!(sim.particles().is_empty());
        assert_eq!(sim.total_kinetic_energy(), 0.0);
    }

    #[test]
    fn invalid_dt_is_ignored() {
        let mut sim = SphSimulation::with_particles(
            SphConfig::default(),
            vec![SphParticle::with_velocity(
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            )],
        );
        let before = sim.particles()[0];
        sim.step(0.0);
        sim.step(-0.016);
        sim.step(f32::NAN);
        sim.step(f32::INFINITY);
        assert_eq!(sim.particles()[0], before);
    }

    #[test]
    fn compressed_pair_repels_symmetrically() {
        let config = SphConfig {
            smoothing_radius: 0.5,
            rest_density: 0.0, // Ensure positive pressure for any pair density.
            gas_constant: 100.0,
            viscosity: 0.0,
            particle_mass: 1.0,
            gravity: Vec3::ZERO,
            damping: 1.0,
            bounds_min: Vec3::splat(-10.0),
            bounds_max: Vec3::splat(10.0),
            max_speed: 100.0,
        };
        let mut sim = SphSimulation::with_particles(
            config,
            vec![
                SphParticle::new(Vec3::new(-0.1, 0.0, 0.0)),
                SphParticle::new(Vec3::new(0.1, 0.0, 0.0)),
            ],
        );

        sim.compute_density_and_pressure();
        sim.compute_forces();

        let f0 = sim.particles()[0].force;
        let f1 = sim.particles()[1].force;
        assert!(
            f0.x < 0.0,
            "left particle should be pushed left, got {f0:?}"
        );
        assert!(
            f1.x > 0.0,
            "right particle should be pushed right, got {f1:?}"
        );
        assert!(
            (f0 + f1).length() < 1e-4,
            "pressure forces must be equal and opposite: {f0:?} vs {f1:?}"
        );
    }

    #[test]
    fn viscosity_reduces_relative_velocity() {
        let config = SphConfig {
            smoothing_radius: 0.5,
            rest_density: 1_000_000.0, // Zero pressure so only viscosity acts.
            gas_constant: 100.0,
            viscosity: 50.0,
            particle_mass: 1.0,
            gravity: Vec3::ZERO,
            damping: 1.0,
            bounds_min: Vec3::splat(-10.0),
            bounds_max: Vec3::splat(10.0),
            max_speed: 100.0,
        };
        let mut sim = SphSimulation::with_particles(
            config,
            vec![
                SphParticle::with_velocity(Vec3::new(-0.1, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0)),
                SphParticle::with_velocity(Vec3::new(0.1, 0.0, 0.0), Vec3::new(0.0, -2.0, 0.0)),
            ],
        );

        let initial_rel = (sim.particles()[0].velocity - sim.particles()[1].velocity).length();
        sim.step(0.01);
        let final_rel = (sim.particles()[0].velocity - sim.particles()[1].velocity).length();
        assert!(
            final_rel < initial_rel,
            "viscosity should damp relative velocity: {initial_rel} -> {final_rel}"
        );
    }

    #[test]
    fn coincident_particles_produce_finite_state() {
        let config = SphConfig {
            smoothing_radius: 0.5,
            rest_density: 0.0,
            gas_constant: 500.0,
            viscosity: 10.0,
            particle_mass: 1.0,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            damping: 0.5,
            bounds_min: Vec3::splat(-2.0),
            bounds_max: Vec3::splat(2.0),
            max_speed: 50.0,
        };
        let mut sim = SphSimulation::with_particles(
            config,
            vec![SphParticle::new(Vec3::ZERO), SphParticle::new(Vec3::ZERO)],
        );

        sim.step(0.01);
        for p in sim.particles() {
            assert!(p.position.is_finite());
            assert!(p.velocity.is_finite());
            assert!(p.force.is_finite());
            assert!(p.density.is_finite() && p.density > 0.0);
            assert!(p.pressure.is_finite() && p.pressure >= 0.0);
        }
    }

    #[test]
    fn particles_remain_inside_bounds_and_drop_under_gravity() {
        let config = SphConfig {
            bounds_min: Vec3::new(-0.5, 0.0, -0.5),
            bounds_max: Vec3::new(0.5, 1.0, 0.5),
            damping: 0.4,
            ..SphConfig::default()
        };
        let mut sim = SphSimulation::new(config.clone());
        sim.spawn_grid(Vec3::new(-0.2, 0.5, -0.2), [3, 2, 3], 0.1);
        assert_eq!(sim.particles().len(), 18);

        let initial_avg_y: f32 = sim.particles().iter().map(|p| p.position.y).sum::<f32>()
            / sim.particles().len() as f32;

        for _ in 0..80 {
            sim.step(0.01);
        }

        let final_avg_y: f32 = sim.particles().iter().map(|p| p.position.y).sum::<f32>()
            / sim.particles().len() as f32;

        assert!(
            final_avg_y < initial_avg_y,
            "fluid should fall under gravity: {initial_avg_y} -> {final_avg_y}"
        );

        for p in sim.particles() {
            assert!(p.position.is_finite());
            assert!(p.position.x >= config.bounds_min.x && p.position.x <= config.bounds_max.x);
            assert!(p.position.y >= config.bounds_min.y && p.position.y <= config.bounds_max.y);
            assert!(p.position.z >= config.bounds_min.z && p.position.z <= config.bounds_max.z);
        }
    }

    fn splash(counts: [usize; 3]) -> SphSimulation {
        let mut sim = SphSimulation::new(SphConfig::default());
        sim.spawn_grid(Vec3::new(-0.9, 0.05, -0.9), counts, 0.09);
        for (i, p) in sim.particles.iter_mut().enumerate() {
            let t = i as f32;
            p.position += Vec3::new((t * 1.7).sin(), (t * 2.3).cos(), (t * 3.1).sin()) * 0.03;
            p.velocity = Vec3::new((t * 0.9).cos(), (t * 1.3).sin(), (t * 0.7).cos());
        }
        sim
    }

    // Compares the two solvers only where the Blood library has been built.
    #[test]
    fn blood_fluid_agrees_with_rust_fluid() {
        for counts in [[1, 1, 1], [3, 2, 1], [12, 10, 12]] {
            let mut rust = splash(counts);
            // Two particles in one spot, and one far outside the others.
            rust.add_particle(SphParticle::new(Vec3::new(0.0, 0.5, 0.0)));
            rust.add_particle(SphParticle::new(Vec3::new(0.0, 0.5, 0.0)));
            rust.add_particle(SphParticle::new(Vec3::new(5.0e4, -3.0e4, 1.0e4)));
            let mut blood = rust.clone();
            if !blood.solve_blood() {
                return;
            }
            rust.compute_density_and_pressure();
            rust.compute_forces();
            let largest = rust
                .particles
                .iter()
                .map(|p| p.force.length())
                .fold(0.0, f32::max);
            for (a, b) in rust.particles.iter().zip(&blood.particles) {
                assert!(approx_eq(a.density, b.density, 1e-5 * a.density));
                assert!(approx_eq(a.pressure, b.pressure, 2000.0 * 1e-5 * a.density));
                assert!(
                    (a.force - b.force).length() <= 1e-4 * largest,
                    "{a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn blood_refuses_broken_particles() {
        let mut sim = splash([2, 2, 2]);
        sim.particles[3].position.x = f32::NAN;
        assert!(!sim.solve_blood());
    }

    #[test]
    #[ignore = "prints timings; run in release"]
    fn time_fluid() {
        for counts in [[10, 10, 10], [20, 10, 20], [20, 20, 20]] {
            let mut rust = splash(counts);
            let mut blood = rust.clone();
            for _ in 0..2 {
                let start = std::time::Instant::now();
                rust.compute_density_and_pressure();
                rust.compute_forces();
                let slow = start.elapsed();
                let start = std::time::Instant::now();
                assert!(blood.solve_blood(), "run scripts/build-blood first");
                let count = rust.particles.len();
                println!(
                    "{count} particles: Rust {slow:?}, Blood {:?}",
                    start.elapsed()
                );
            }
        }
    }

    #[test]
    fn config_and_particle_roundtrip_serde() {
        let config = SphConfig::default();
        let json = serde_json::to_string(&config).expect("serialize SphConfig");
        let back: SphConfig = serde_json::from_str(&json).expect("deserialize SphConfig");
        assert_eq!(config, back);

        let particle = SphParticle::with_velocity(Vec3::new(1.0, 2.0, 3.0), Vec3::X);
        let p_json = serde_json::to_string(&particle).expect("serialize SphParticle");
        let p_back: SphParticle = serde_json::from_str(&p_json).expect("deserialize SphParticle");
        assert_eq!(particle, p_back);
    }
}
