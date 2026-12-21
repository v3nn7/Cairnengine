//! Verlet mass-spring cloth solver with structural, shear, and bend constraints,
//! pin points, gravity, aerodynamic wind, and sphere collision resolution.

use glam::Vec3;
use serde::{Deserialize, Serialize};

const EPS: f32 = 1e-6;

/// A single point mass in a [`ClothSolver`] simulation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClothParticle {
    /// Current world-space position.
    pub position: Vec3,
    /// Previous world-space position used for implicit Verlet velocity.
    pub prev_position: Vec3,
    /// Accumulated acceleration for the current simulation step.
    pub acceleration: Vec3,
    /// Inverse mass (`1.0 / mass`). `0.0` denotes an immovable particle.
    pub inv_mass: f32,
    /// Whether this particle is pinned in place.
    pub pinned: bool,
}

impl ClothParticle {
    /// Creates a new dynamic particle at `position` with the given `mass`.
    ///
    /// A non-positive or non-finite mass produces a static particle (`inv_mass = 0.0`).
    pub fn new(position: Vec3, mass: f32) -> Self {
        let inv_mass = if mass.is_finite() && mass > 0.0 {
            1.0 / mass
        } else {
            0.0
        };
        Self {
            position,
            prev_position: position,
            acceleration: Vec3::ZERO,
            inv_mass,
            pinned: false,
        }
    }

    /// Creates a pinned particle fixed at `position`.
    pub fn pinned(position: Vec3) -> Self {
        Self {
            position,
            prev_position: position,
            acceleration: Vec3::ZERO,
            inv_mass: 0.0,
            pinned: true,
        }
    }

    /// Returns the effective inverse mass used during constraint solving.
    ///
    /// Pinned particles always behave as infinite-mass anchors (`0.0`).
    #[inline]
    pub fn effective_inv_mass(&self) -> f32 {
        if self.pinned { 0.0 } else { self.inv_mass }
    }

    /// Returns the implicit displacement since the previous step.
    #[inline]
    pub fn displacement(&self) -> Vec3 {
        self.position - self.prev_position
    }
}

/// Classification of a distance constraint in a cloth grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConstraintKind {
    /// Axis-aligned neighbor constraint resisting stretching.
    Structural,
    /// Diagonal neighbor constraint resisting in-plane shearing.
    Shear,
    /// Skip-one axis-aligned constraint resisting sharp folding.
    Bend,
}

/// A pairwise Verlet distance constraint connecting two particles.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DistanceConstraint {
    /// Index of the first particle.
    pub a: usize,
    /// Index of the second particle.
    pub b: usize,
    /// Target rest distance between particles `a` and `b`.
    pub rest_length: f32,
    /// Relaxation stiffness in `[0.0, 1.0]`.
    pub stiffness: f32,
    /// Category of this constraint.
    pub kind: ConstraintKind,
}

impl DistanceConstraint {
    /// Creates a new distance constraint with `stiffness` clamped to `[0.0, 1.0]`.
    pub fn new(a: usize, b: usize, rest_length: f32, stiffness: f32, kind: ConstraintKind) -> Self {
        Self {
            a,
            b,
            rest_length: rest_length.max(0.0),
            stiffness: stiffness.clamp(0.0, 1.0),
            kind,
        }
    }
}

/// Analytical sphere collider used to push cloth particles out of solid volumes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SphereCollider {
    /// Center of the sphere in world space.
    pub center: Vec3,
    /// Radius of the sphere. Must be positive to have an effect.
    pub radius: f32,
    /// Tangential velocity damping applied on contact in `[0.0, 1.0]`.
    pub friction: f32,
}

impl SphereCollider {
    /// Creates a new sphere collider with `friction` clamped to `[0.0, 1.0]`.
    pub fn new(center: Vec3, radius: f32, friction: f32) -> Self {
        Self {
            center,
            radius: radius.max(0.0),
            friction: friction.clamp(0.0, 1.0),
        }
    }
}

/// Simulation parameters controlling a [`ClothSolver`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClothConfig {
    /// Constant gravitational acceleration (e.g. `(0.0, -9.81, 0.0)`).
    pub gravity: Vec3,
    /// World-space wind velocity vector.
    pub wind: Vec3,
    /// Aerodynamic wind coupling factor.
    pub wind_drag: f32,
    /// Verlet velocity retention per step in `[0.0, 1.0]`.
    pub damping: f32,
    /// Number of constraint relaxation iterations per step.
    pub constraint_iterations: usize,
    /// Stiffness of structural constraints in `[0.0, 1.0]`.
    pub structural_stiffness: f32,
    /// Stiffness of shear constraints in `[0.0, 1.0]`.
    pub shear_stiffness: f32,
    /// Stiffness of bend constraints in `[0.0, 1.0]`.
    pub bend_stiffness: f32,
    /// Maximum allowed particle speed (units/sec). `<= 0.0` disables clamping.
    pub max_step_speed: f32,
}

impl Default for ClothConfig {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            wind: Vec3::ZERO,
            wind_drag: 1.0,
            damping: 0.99,
            constraint_iterations: 8,
            structural_stiffness: 1.0,
            shear_stiffness: 0.75,
            bend_stiffness: 0.25,
            max_step_speed: 50.0,
        }
    }
}

/// Verlet mass-spring cloth simulator over a rectangular particle grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClothSolver {
    /// Number of particle columns (`x` dimension).
    pub width: usize,
    /// Number of particle rows (`y` dimension).
    pub height: usize,
    /// All simulated particles stored in row-major order (`y * width + x`).
    pub particles: Vec<ClothParticle>,
    /// Structural, shear, and bend distance constraints.
    pub constraints: Vec<DistanceConstraint>,
    /// Active analytical sphere colliders.
    pub colliders: Vec<SphereCollider>,
    /// Tunable solver configuration.
    pub config: ClothConfig,
}

impl ClothSolver {
    /// Builds a flat rectangular cloth grid on the XZ plane starting at `origin`.
    pub fn new_grid(
        width: usize,
        height: usize,
        spacing: f32,
        origin: Vec3,
        mass_per_particle: f32,
        config: ClothConfig,
    ) -> Self {
        let step = spacing.max(0.0);
        Self::new_grid_with_axes(
            width,
            height,
            origin,
            Vec3::X * step,
            Vec3::Z * step,
            mass_per_particle,
            config,
        )
    }

    /// Builds a rectangular cloth grid spanning arbitrary `right` and `down` step vectors.
    pub fn new_grid_with_axes(
        width: usize,
        height: usize,
        origin: Vec3,
        right: Vec3,
        down: Vec3,
        mass_per_particle: f32,
        config: ClothConfig,
    ) -> Self {
        let count = width.saturating_mul(height);
        let mut particles = Vec::with_capacity(count);
        for y in 0..height {
            for x in 0..width {
                let pos = origin + right * (x as f32) + down * (y as f32);
                particles.push(ClothParticle::new(pos, mass_per_particle));
            }
        }

        let mut constraints = Vec::new();
        let idx = |x: usize, y: usize| y * width + x;
        let add_constraint = |constraints: &mut Vec<DistanceConstraint>,
                              particles: &[ClothParticle],
                              a: usize,
                              b: usize,
                              stiffness: f32,
                              kind: ConstraintKind| {
            let stiffness = stiffness.clamp(0.0, 1.0);
            if stiffness <= 0.0 {
                return;
            }
            let rest = particles[a].position.distance(particles[b].position);
            constraints.push(DistanceConstraint::new(a, b, rest, stiffness, kind));
        };

        for y in 0..height {
            for x in 0..width {
                let i = idx(x, y);

                // Structural constraints.
                if x + 1 < width {
                    add_constraint(
                        &mut constraints,
                        &particles,
                        i,
                        idx(x + 1, y),
                        config.structural_stiffness,
                        ConstraintKind::Structural,
                    );
                }
                if y + 1 < height {
                    add_constraint(
                        &mut constraints,
                        &particles,
                        i,
                        idx(x, y + 1),
                        config.structural_stiffness,
                        ConstraintKind::Structural,
                    );
                }

                // Shear constraints.
                if x + 1 < width && y + 1 < height {
                    add_constraint(
                        &mut constraints,
                        &particles,
                        i,
                        idx(x + 1, y + 1),
                        config.shear_stiffness,
                        ConstraintKind::Shear,
                    );
                    add_constraint(
                        &mut constraints,
                        &particles,
                        idx(x + 1, y),
                        idx(x, y + 1),
                        config.shear_stiffness,
                        ConstraintKind::Shear,
                    );
                }

                // Bend constraints (skip one particle).
                if x + 2 < width {
                    add_constraint(
                        &mut constraints,
                        &particles,
                        i,
                        idx(x + 2, y),
                        config.bend_stiffness,
                        ConstraintKind::Bend,
                    );
                }
                if y + 2 < height {
                    add_constraint(
                        &mut constraints,
                        &particles,
                        i,
                        idx(x, y + 2),
                        config.bend_stiffness,
                        ConstraintKind::Bend,
                    );
                }
            }
        }

        Self {
            width,
            height,
            particles,
            constraints,
            colliders: Vec::new(),
            config,
        }
    }

    /// Returns the row-major particle index for grid coordinates `(x, y)`, if in bounds.
    #[inline]
    pub fn index(&self, x: usize, y: usize) -> Option<usize> {
        if x < self.width && y < self.height {
            Some(y * self.width + x)
        } else {
            None
        }
    }

    /// Returns an immutable reference to a particle by index.
    #[inline]
    pub fn particle(&self, index: usize) -> Option<&ClothParticle> {
        self.particles.get(index)
    }

    /// Returns a mutable reference to a particle by index.
    #[inline]
    pub fn particle_mut(&mut self, index: usize) -> Option<&mut ClothParticle> {
        self.particles.get_mut(index)
    }

    /// Pins the particle at `index` at its current position.
    pub fn pin(&mut self, index: usize) -> bool {
        let Some(p) = self.particles.get_mut(index) else {
            return false;
        };
        p.pinned = true;
        p.prev_position = p.position;
        p.acceleration = Vec3::ZERO;
        true
    }

    /// Pins the particle at grid coordinates `(x, y)`.
    pub fn pin_at(&mut self, x: usize, y: usize) -> bool {
        match self.index(x, y) {
            Some(i) => self.pin(i),
            None => false,
        }
    }

    /// Pins the particle at `index` and snaps it to `position`.
    pub fn pin_to(&mut self, index: usize, position: Vec3) -> bool {
        let Some(p) = self.particles.get_mut(index) else {
            return false;
        };
        p.pinned = true;
        p.position = position;
        p.prev_position = position;
        p.acceleration = Vec3::ZERO;
        true
    }

    /// Moves a pinned particle to a new anchor `position` without imparting velocity.
    pub fn set_pin_position(&mut self, index: usize, position: Vec3) -> bool {
        let Some(p) = self.particles.get_mut(index) else {
            return false;
        };
        if !p.pinned {
            return false;
        }
        p.position = position;
        p.prev_position = position;
        true
    }

    /// Unpins the particle at `index`, preserving its current rest position.
    pub fn unpin(&mut self, index: usize) -> bool {
        let Some(p) = self.particles.get_mut(index) else {
            return false;
        };
        p.pinned = false;
        p.prev_position = p.position;
        true
    }

    /// Unpins the particle at grid coordinates `(x, y)`.
    pub fn unpin_at(&mut self, x: usize, y: usize) -> bool {
        match self.index(x, y) {
            Some(i) => self.unpin(i),
            None => false,
        }
    }

    /// Pins every particle along the top row (`y = 0`).
    pub fn pin_top_row(&mut self) {
        for x in 0..self.width {
            self.pin_at(x, 0);
        }
    }

    /// Applies an external force vector (Newtons) to a single particle.
    pub fn apply_force(&mut self, index: usize, force: Vec3) {
        let Some(p) = self.particles.get_mut(index) else {
            return;
        };
        let inv_mass = p.effective_inv_mass();
        if inv_mass > 0.0 && force.is_finite() {
            p.acceleration += force * inv_mass;
        }
    }

    /// Applies an external force vector (Newtons) to every dynamic particle.
    pub fn apply_global_force(&mut self, force: Vec3) {
        if !force.is_finite() {
            return;
        }
        for p in &mut self.particles {
            let inv_mass = p.effective_inv_mass();
            if inv_mass > 0.0 {
                p.acceleration += force * inv_mass;
            }
        }
    }

    /// Adds a sphere collider and returns its index in `self.colliders`.
    pub fn add_sphere_collider(&mut self, collider: SphereCollider) -> usize {
        let index = self.colliders.len();
        self.colliders.push(collider);
        index
    }

    /// Removes all sphere colliders from the solver.
    pub fn clear_colliders(&mut self) {
        self.colliders.clear();
    }

    /// Updates the configured wind velocity.
    pub fn set_wind(&mut self, wind: Vec3) {
        self.config.wind = wind;
    }

    /// Updates the configured gravity acceleration.
    pub fn set_gravity(&mut self, gravity: Vec3) {
        self.config.gravity = gravity;
    }

    /// Zeroes implicit Verlet velocity for all particles by syncing `prev_position`.
    pub fn reset_velocities(&mut self) {
        for p in &mut self.particles {
            p.prev_position = p.position;
            p.acceleration = Vec3::ZERO;
        }
    }

    /// Advances the simulation by `dt` seconds using Verlet integration.
    ///
    /// Non-positive or non-finite time steps are safely ignored.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 || self.particles.is_empty() {
            return;
        }

        // Accumulate gravity on all dynamic particles.
        let gravity = self.config.gravity;
        if gravity.is_finite() {
            for p in &mut self.particles {
                if p.effective_inv_mass() > 0.0 {
                    p.acceleration += gravity;
                }
            }
        }

        // Accumulate wind forces when wind is active.
        self.apply_wind(dt);

        // Verlet integration step.
        let damping = self.config.damping.clamp(0.0, 1.0);
        let dt_sq = dt * dt;
        let max_disp = if self.config.max_step_speed.is_finite() && self.config.max_step_speed > 0.0
        {
            self.config.max_step_speed * dt
        } else {
            f32::INFINITY
        };

        for p in &mut self.particles {
            if p.effective_inv_mass() <= 0.0 {
                p.prev_position = p.position;
                p.acceleration = Vec3::ZERO;
                continue;
            }

            let mut disp = (p.position - p.prev_position) * damping;
            let disp_len = disp.length();
            if disp_len > max_disp && disp_len > EPS {
                disp *= max_disp / disp_len;
            }

            let next = p.position + disp + p.acceleration * dt_sq;
            p.prev_position = p.position;
            p.position = if next.is_finite() { next } else { p.position };
            p.acceleration = Vec3::ZERO;
        }

        // Iterative constraint relaxation and collision projection.
        let iterations = self.config.constraint_iterations;
        if iterations == 0 {
            self.resolve_sphere_collisions();
        } else {
            for _ in 0..iterations {
                self.solve_constraints();
                self.resolve_sphere_collisions();
            }
        }
    }

    fn apply_wind(&mut self, dt: f32) {
        let wind = self.config.wind;
        let drag = self.config.wind_drag;
        if !wind.is_finite() || !drag.is_finite() || drag <= 0.0 || wind.length_squared() <= EPS {
            return;
        }

        // Fallback for degenerate 1D strips without triangles.
        if self.width < 2 || self.height < 2 {
            for p in &mut self.particles {
                let inv_mass = p.effective_inv_mass();
                if inv_mass > 0.0 {
                    let vel = (p.position - p.prev_position) / dt;
                    let rel = wind - vel;
                    p.acceleration += rel * (drag * inv_mass);
                }
            }
            return;
        }

        for y in 0..(self.height - 1) {
            for x in 0..(self.width - 1) {
                let i00 = y * self.width + x;
                let i10 = i00 + 1;
                let i01 = i00 + self.width;
                let i11 = i01 + 1;

                self.apply_triangle_wind(i00, i10, i01, wind, drag, dt);
                self.apply_triangle_wind(i10, i11, i01, wind, drag, dt);
            }
        }
    }

    fn apply_triangle_wind(
        &mut self,
        a: usize,
        b: usize,
        c: usize,
        wind: Vec3,
        drag: f32,
        dt: f32,
    ) {
        let pa = self.particles[a];
        let pb = self.particles[b];
        let pc = self.particles[c];

        let e1 = pb.position - pa.position;
        let e2 = pc.position - pa.position;
        let cross = e1.cross(e2);
        let len = cross.length();
        if len <= EPS || !len.is_finite() {
            return;
        }

        let normal = cross / len;
        let area = 0.5 * len;
        let avg_vel = ((pa.position - pa.prev_position)
            + (pb.position - pb.prev_position)
            + (pc.position - pc.prev_position))
            / (3.0 * dt);
        let rel = wind - avg_vel;

        // Combine normal pressure (billowing) with light tangential skin drag.
        let pressure = normal * (rel.dot(normal) * drag * area);
        let skin_drag = rel * (drag * 0.25 * area);
        let force_per_vertex = (pressure + skin_drag) / 3.0;

        for idx in [a, b, c] {
            let p = &mut self.particles[idx];
            let inv_mass = p.effective_inv_mass();
            if inv_mass > 0.0 {
                p.acceleration += force_per_vertex * inv_mass;
            }
        }
    }

    fn solve_constraints(&mut self) {
        for constraint in &self.constraints {
            let (Some(pa), Some(pb)) = (
                self.particles.get(constraint.a),
                self.particles.get(constraint.b),
            ) else {
                continue;
            };

            let w_a = pa.effective_inv_mass();
            let w_b = pb.effective_inv_mass();
            let w_sum = w_a + w_b;
            if w_sum <= 0.0 {
                continue;
            }

            let delta = pb.position - pa.position;
            let dist = delta.length();
            if dist <= EPS || !dist.is_finite() {
                continue;
            }

            let diff = ((dist - constraint.rest_length) / dist) * constraint.stiffness;
            let correction = delta * diff;

            self.particles[constraint.a].position += correction * (w_a / w_sum);
            self.particles[constraint.b].position -= correction * (w_b / w_sum);
        }
    }

    fn resolve_sphere_collisions(&mut self) {
        if self.colliders.is_empty() {
            return;
        }

        for p in &mut self.particles {
            if p.effective_inv_mass() <= 0.0 {
                continue;
            }

            for collider in &self.colliders {
                if !collider.radius.is_finite() || collider.radius <= 0.0 {
                    continue;
                }

                let to_p = p.position - collider.center;
                let dist_sq = to_p.length_squared();
                let min_dist = collider.radius;

                if dist_sq < min_dist * min_dist {
                    let normal = if dist_sq > EPS * EPS {
                        to_p / dist_sq.sqrt()
                    } else {
                        Vec3::Y
                    };
                    let pushed = collider.center + normal * min_dist;

                    if collider.friction > 0.0 {
                        let vel = p.position - p.prev_position;
                        let v_tan = vel - normal * vel.dot(normal);
                        p.prev_position = pushed - v_tan * (1.0 - collider.friction);
                    }
                    p.position = pushed;
                }
            }
        }
    }

    /// Returns a copy of all current particle positions.
    pub fn positions(&self) -> Vec<Vec3> {
        self.particles.iter().map(|p| p.position).collect()
    }

    /// Generates counter-clockwise triangle indices for rendering the cloth mesh.
    pub fn triangle_indices(&self) -> Vec<u32> {
        if self.width < 2 || self.height < 2 {
            return Vec::new();
        }
        let quad_count = (self.width - 1) * (self.height - 1);
        let mut indices = Vec::with_capacity(quad_count * 6);
        for y in 0..(self.height - 1) {
            for x in 0..(self.width - 1) {
                let i00 = (y * self.width + x) as u32;
                let i10 = i00 + 1;
                let i01 = i00 + self.width as u32;
                let i11 = i01 + 1;

                indices.extend_from_slice(&[i00, i01, i10, i10, i01, i11]);
            }
        }
        indices
    }

    /// Computes smooth area-weighted vertex normals for the current cloth shape.
    pub fn compute_normals(&self) -> Vec<Vec3> {
        let mut normals = vec![Vec3::ZERO; self.particles.len()];
        let indices = self.triangle_indices();

        for tri in indices.as_chunks::<3>().0 {
            let a = tri[0] as usize;
            let b = tri[1] as usize;
            let c = tri[2] as usize;

            let e1 = self.particles[b].position - self.particles[a].position;
            let e2 = self.particles[c].position - self.particles[a].position;
            let weighted = e1.cross(e2);
            normals[a] += weighted;
            normals[b] += weighted;
            normals[c] += weighted;
        }

        for n in &mut normals {
            let len = n.length();
            *n = if len > EPS && len.is_finite() {
                *n / len
            } else {
                Vec3::Y
            };
        }
        normals
    }

    /// Counts how many constraints belong to the given [`ConstraintKind`].
    pub fn constraint_count_by_kind(&self, kind: ConstraintKind) -> usize {
        self.constraints.iter().filter(|c| c.kind == kind).count()
    }

    /// Returns the maximum absolute length error across all constraints.
    pub fn max_constraint_error(&self) -> f32 {
        let mut max_err = 0.0_f32;
        for c in &self.constraints {
            if let (Some(pa), Some(pb)) = (self.particles.get(c.a), self.particles.get(c.b)) {
                let err = (pa.position.distance(pb.position) - c.rest_length).abs();
                if err > max_err {
                    max_err = err;
                }
            }
        }
        max_err
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_cloth(width: usize, height: usize, spacing: f32) -> ClothSolver {
        ClothSolver::new_grid(
            width,
            height,
            spacing,
            Vec3::ZERO,
            1.0,
            ClothConfig::default(),
        )
    }

    #[test]
    fn grid_builds_expected_particles_and_constraints() {
        let cloth = default_cloth(4, 3, 0.5);
        assert_eq!(cloth.particles.len(), 12);
        // Structural: (4-1)*3 + 4*(3-1) = 9 + 8 = 17
        assert_eq!(
            cloth.constraint_count_by_kind(ConstraintKind::Structural),
            17
        );
        // Shear: 2 * (4-1) * (3-1) = 12
        assert_eq!(cloth.constraint_count_by_kind(ConstraintKind::Shear), 12);
        // Bend: (4-2)*3 + 4*(3-2) = 6 + 4 = 10
        assert_eq!(cloth.constraint_count_by_kind(ConstraintKind::Bend), 10);
        assert_eq!(cloth.max_constraint_error(), 0.0);
    }

    #[test]
    fn zero_or_tiny_grid_handles_edge_cases() {
        let mut empty = default_cloth(0, 0, 1.0);
        assert!(empty.particles.is_empty());
        assert!(empty.constraints.is_empty());
        assert!(empty.triangle_indices().is_empty());
        assert!(empty.compute_normals().is_empty());
        empty.step(1.0 / 60.0);

        let mut single = default_cloth(1, 1, 1.0);
        assert_eq!(single.particles.len(), 1);
        assert!(single.constraints.is_empty());
        assert!(single.triangle_indices().is_empty());
        assert_eq!(single.compute_normals(), vec![Vec3::Y]);
        single.step(1.0 / 60.0);
        assert!(single.particles[0].position.y < 0.0);
    }

    #[test]
    fn non_positive_or_nan_dt_is_ignored() {
        let mut cloth = default_cloth(2, 2, 1.0);
        let initial = cloth.positions();
        cloth.step(0.0);
        cloth.step(-0.016);
        cloth.step(f32::NAN);
        cloth.step(f32::INFINITY);
        assert_eq!(cloth.positions(), initial);
    }

    #[test]
    fn pinned_particles_stay_fixed_while_free_particles_fall() {
        let mut cloth = ClothSolver::new_grid_with_axes(
            3,
            3,
            Vec3::ZERO,
            Vec3::X,
            Vec3::new(0.0, -1.0, 0.0),
            1.0,
            ClothConfig::default(),
        );
        cloth.pin_top_row();
        let anchors: Vec<Vec3> = (0..3)
            .map(|x| cloth.particles[cloth.index(x, 0).unwrap()].position)
            .collect();

        for _ in 0..30 {
            cloth.step(1.0 / 60.0);
        }

        for x in 0..3 {
            let p = cloth.particles[cloth.index(x, 0).unwrap()].position;
            assert_eq!(p, anchors[x]);
        }

        // Bottom corner should remain suspended near its rest distance.
        let bottom = cloth.particles[cloth.index(1, 2).unwrap()].position;
        assert!(bottom.y < -1.9 && bottom.y > -2.2);
        assert!(cloth.max_constraint_error() < 0.1);
    }

    #[test]
    fn pin_and_unpin_api_updates_state() {
        let mut cloth = default_cloth(2, 2, 1.0);
        assert!(!cloth.pin(99));
        assert!(!cloth.pin_at(5, 0));
        assert!(!cloth.set_pin_position(0, Vec3::Y));

        assert!(cloth.pin_to(0, Vec3::new(1.0, 2.0, 3.0)));
        assert!(cloth.particles[0].pinned);
        assert_eq!(cloth.particles[0].position, Vec3::new(1.0, 2.0, 3.0));

        assert!(cloth.set_pin_position(0, Vec3::new(2.0, 2.0, 3.0)));
        assert_eq!(cloth.particles[0].position, Vec3::new(2.0, 2.0, 3.0));
        assert_eq!(cloth.particles[0].prev_position, Vec3::new(2.0, 2.0, 3.0));

        assert!(cloth.unpin_at(0, 0));
        assert!(!cloth.particles[0].pinned);
        cloth.step(1.0 / 60.0);
        assert!(cloth.particles[0].position.y < 2.0);
    }

    #[test]
    fn unpinned_cloth_falls_under_gravity_matching_verlet() {
        let config = ClothConfig {
            damping: 1.0,
            ..Default::default()
        };
        let mut cloth = ClothSolver::new_grid(1, 1, 1.0, Vec3::ZERO, 2.0, config);
        let dt = 0.05;
        cloth.step(dt);
        // First Verlet step from rest: y = 0.5? No, standard Verlet: y = 0 + g * dt^2.
        let expected_y = config.gravity.y * dt * dt;
        assert!((cloth.particles[0].position.y - expected_y).abs() < 1e-5);
    }

    #[test]
    fn wind_pushes_hanging_cloth_along_wind_direction() {
        let config = ClothConfig {
            wind: Vec3::new(0.0, 0.0, 12.0),
            wind_drag: 1.5,
            ..Default::default()
        };

        let mut cloth = ClothSolver::new_grid_with_axes(
            4,
            4,
            Vec3::ZERO,
            Vec3::X * 0.5,
            Vec3::new(0.0, -0.5, 0.0),
            1.0,
            config,
        );
        cloth.pin_top_row();

        for _ in 0..60 {
            cloth.step(1.0 / 60.0);
        }

        let avg_bottom_z: f32 = (0..4)
            .map(|x| cloth.particles[cloth.index(x, 3).unwrap()].position.z)
            .sum::<f32>()
            / 4.0;
        assert!(
            avg_bottom_z > 0.2,
            "expected wind to blow cloth in +Z, got {avg_bottom_z}"
        );
    }

    #[test]
    fn wind_works_on_degenerate_one_dimensional_strip() {
        let config = ClothConfig {
            gravity: Vec3::ZERO,
            wind: Vec3::new(0.0, 0.0, 5.0),
            wind_drag: 1.0,
            ..Default::default()
        };

        let mut strip = ClothSolver::new_grid(4, 1, 1.0, Vec3::ZERO, 1.0, config);
        strip.pin_at(0, 0);
        for _ in 0..30 {
            strip.step(1.0 / 60.0);
        }
        assert!(
            strip.particles[3].position.z > 0.2,
            "expected wind to swing strip in +Z, got {}",
            strip.particles[3].position.z
        );
    }

    #[test]
    fn sphere_collider_prevents_penetration_and_handles_center_singularity() {
        let center = Vec3::new(1.0, -1.0, 1.0);
        let radius = 0.8;
        let mut cloth = ClothSolver::new_grid(5, 5, 0.5, Vec3::ZERO, 1.0, ClothConfig::default());
        cloth.add_sphere_collider(SphereCollider::new(center, radius, 0.4));

        for _ in 0..120 {
            cloth.step(1.0 / 60.0);
        }

        for p in &cloth.particles {
            let dist = p.position.distance(center);
            assert!(
                dist >= radius - 1e-4,
                "particle penetrated sphere: dist={dist}, radius={radius}"
            );
        }

        // Exact center singularity falls back deterministically to +Y.
        let mut single = ClothSolver::new_grid(
            1,
            1,
            1.0,
            center,
            1.0,
            ClothConfig {
                gravity: Vec3::ZERO,
                ..ClothConfig::default()
            },
        );
        single.add_sphere_collider(SphereCollider::new(center, 1.0, 0.0));
        single.step(1.0 / 60.0);
        assert!((single.particles[0].position - (center + Vec3::Y)).length() < 1e-5);
    }

    #[test]
    fn triangle_indices_and_normals_are_consistent() {
        let cloth = default_cloth(3, 3, 1.0);
        let indices = cloth.triangle_indices();
        // 2x2 quads = 4 quads = 8 triangles = 24 indices.
        assert_eq!(indices.len(), 24);
        assert!(
            indices
                .iter()
                .all(|&i| (i as usize) < cloth.particles.len())
        );

        let normals = cloth.compute_normals();
        assert_eq!(normals.len(), cloth.particles.len());
        for n in normals {
            assert!((n.length() - 1.0).abs() < 1e-4);
            // For XZ grid with +X right and +Z down, i00->i01 (+Z) cross i00->i10 (+X) = +Y.
            assert!(n.y > 0.99);
        }
    }

    #[test]
    fn serde_round_trip_preserves_solver_state() {
        let mut cloth = default_cloth(3, 2, 0.5);
        cloth.pin_top_row();
        cloth.add_sphere_collider(SphereCollider::new(Vec3::new(0.5, -1.0, 0.25), 0.4, 0.2));
        cloth.step(1.0 / 60.0);

        let json = serde_json::to_string(&cloth).expect("serialize cloth");
        let restored: ClothSolver = serde_json::from_str(&json).expect("deserialize cloth");
        assert_eq!(cloth, restored);
    }
}
