//! Standalone 3D rigid-body AABB physics solver (`cairn_physics.dll`).
//!
//! Provides broadphase spatial hashing, narrowphase AABB contact generation,
//! impulse-based resolution with restitution and Coulomb friction, raycasting,
//! and a minimal C ABI version export. Has no dependency on the engine crates.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Maximum number of grid cells a single body is inserted into before falling
/// back to the oversized list (prevents huge static floors from flooding the map).
const MAX_CELLS_PER_BODY: u64 = 64;

/// Maximum simulation delta time accepted per `step` call to limit tunneling.
const MAX_STEP_DT: f32 = 0.1;

/// Minimum normal approach speed (m/s) required before restitution bounce is applied,
/// suppressing micro-bounce jitter for bodies resting under gravity.
const RESTITUTION_VELOCITY_THRESHOLD: f32 = 0.25;

/// Minimum upward normal Y component considered supporting ground contact.
const GROUND_NORMAL_Y_THRESHOLD: f32 = 0.7;

/// Minimum number of broadphase candidate pairs before narrowphase detection
/// is split across worker threads.
const PARALLEL_PAIR_THRESHOLD: usize = 64;

/// Returns the C ABI version of the `cairn-physics` dynamic library.
#[unsafe(no_mangle)]
pub extern "C" fn cairn_physics_abi_version() -> u32 {
    1
}

/// Axis-aligned rigid body tracked by [`PhysicsSolver`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsBody {
    pub id: u64,
    pub position: Vec3,
    pub velocity: Vec3,
    pub half_extents: Vec3,
    pub mass: f32,
    pub inv_mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub is_static: bool,
    pub grounded: bool,
}

impl PhysicsBody {
    /// Creates a dynamic body with the given mass and default material properties.
    ///
    /// Non-positive or non-finite masses result in `mass = 0.0` and `inv_mass = 0.0`.
    pub fn new_dynamic(id: u64, position: Vec3, half_extents: Vec3, mass: f32) -> Self {
        let (mass, inv_mass) = if mass > 0.0 && mass.is_finite() {
            (mass, 1.0 / mass)
        } else {
            (0.0, 0.0)
        };
        Self {
            id,
            position,
            velocity: Vec3::ZERO,
            half_extents: half_extents.abs(),
            mass,
            inv_mass,
            restitution: 0.2,
            friction: 0.5,
            is_static: false,
            grounded: false,
        }
    }

    /// Creates an immovable static body (infinite mass, `inv_mass = 0.0`).
    ///
    /// Defaults to `restitution = 0.0` so bouncy dynamic bodies respond using
    /// their own restitution when combined with `max(a.restitution, b.restitution)`.
    pub fn new_static(id: u64, position: Vec3, half_extents: Vec3) -> Self {
        Self {
            id,
            position,
            velocity: Vec3::ZERO,
            half_extents: half_extents.abs(),
            mass: 0.0,
            inv_mass: 0.0,
            restitution: 0.0,
            friction: 0.5,
            is_static: true,
            grounded: false,
        }
    }

    /// Builder helper to set initial linear velocity.
    pub fn with_velocity(mut self, velocity: Vec3) -> Self {
        self.velocity = velocity;
        self
    }

    /// Builder helper to set restitution clamped to `0.0..=1.0`.
    pub fn with_restitution(mut self, restitution: f32) -> Self {
        self.restitution = restitution.clamp(0.0, 1.0);
        self
    }

    /// Builder helper to set friction clamped to non-negative values.
    pub fn with_friction(mut self, friction: f32) -> Self {
        self.friction = friction.max(0.0);
        self
    }

    /// Minimum corner of this body's world-space AABB.
    pub fn aabb_min(&self) -> Vec3 {
        self.position - self.half_extents
    }

    /// Maximum corner of this body's world-space AABB.
    pub fn aabb_max(&self) -> Vec3 {
        self.position + self.half_extents
    }
}

/// Infinite ray defined by an origin and direction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    /// Constructs a ray with a normalized direction vector (or zero if degenerate).
    pub fn new(origin: Vec3, direction: Vec3) -> Self {
        Self {
            origin,
            direction: direction.normalize_or_zero(),
        }
    }

    /// Evaluates a point along the ray at distance `t`.
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }
}

/// Result of a successful raycast against a [`PhysicsBody`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RayHit {
    pub body_id: u64,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Narrowphase contact manifold between two overlapping bodies.
///
/// `a` and `b` are indices into [`PhysicsSolver::bodies`].
/// `normal` is a unit vector pointing from body `a` toward body `b`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ContactManifold {
    pub a: usize,
    pub b: usize,
    pub normal: Vec3,
    pub penetration: f32,
}

/// Uniform spatial hash grid used for broadphase AABB pair culling.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialGrid {
    cell_size: f32,
    #[serde(skip)]
    cells: HashMap<(i32, i32, i32), Vec<usize>>,
    #[serde(skip)]
    oversized: Vec<usize>,
    #[serde(skip)]
    all_indices: Vec<usize>,
}

impl Default for SpatialGrid {
    fn default() -> Self {
        Self::new(4.0)
    }
}

impl PartialEq for SpatialGrid {
    fn eq(&self, other: &Self) -> bool {
        self.cell_size == other.cell_size
    }
}

impl SpatialGrid {
    /// Creates an empty spatial grid with the given positive cell size.
    pub fn new(cell_size: f32) -> Self {
        let clamped = if cell_size.is_finite() {
            cell_size.max(0.01)
        } else {
            4.0
        };
        Self {
            cell_size: clamped,
            cells: HashMap::new(),
            oversized: Vec::new(),
            all_indices: Vec::new(),
        }
    }

    /// Returns the grid cell size in world units.
    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    /// Removes all stored body entries while preserving allocated capacity.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.oversized.clear();
        self.all_indices.clear();
    }

    /// Inserts a body index covering the AABB `[min, max]`.
    pub fn insert(&mut self, index: usize, min: Vec3, max: Vec3) {
        if !min.is_finite() || !max.is_finite() {
            return;
        }
        let lo = min.min(max);
        let hi = min.max(max);
        self.all_indices.push(index);

        let min_c = self.cell_coords(lo);
        let max_c = self.cell_coords(hi);

        let sx = (max_c.0 as i64 - min_c.0 as i64 + 1).max(0) as u64;
        let sy = (max_c.1 as i64 - min_c.1 as i64 + 1).max(0) as u64;
        let sz = (max_c.2 as i64 - min_c.2 as i64 + 1).max(0) as u64;
        let cell_count = sx.saturating_mul(sy).saturating_mul(sz);

        if cell_count > MAX_CELLS_PER_BODY {
            self.oversized.push(index);
            return;
        }

        for x in min_c.0..=max_c.0 {
            for y in min_c.1..=max_c.1 {
                for z in min_c.2..=max_c.2 {
                    self.cells.entry((x, y, z)).or_default().push(index);
                }
            }
        }
    }

    /// Inserts a [`PhysicsBody`] using its world-space AABB.
    pub fn insert_body(&mut self, index: usize, body: &PhysicsBody) {
        self.insert(index, body.aabb_min(), body.aabb_max());
    }

    /// Clears the grid and inserts all bodies from `bodies`.
    pub fn rebuild(&mut self, bodies: &[PhysicsBody]) {
        self.clear();
        for (i, body) in bodies.iter().enumerate() {
            self.insert_body(i, body);
        }
    }

    /// Returns deduplicated, sorted candidate index pairs `(i, j)` with `i < j`.
    pub fn query_pairs(&self) -> Vec<(usize, usize)> {
        let mut seen = HashSet::new();

        for bucket in self.cells.values() {
            for i in 0..bucket.len() {
                let a = bucket[i];
                for &b in &bucket[i + 1..] {
                    if a == b {
                        continue;
                    }
                    let pair = if a < b { (a, b) } else { (b, a) };
                    seen.insert(pair);
                }
            }
        }

        if !self.oversized.is_empty() {
            for &big in &self.oversized {
                for &other in &self.all_indices {
                    if big == other {
                        continue;
                    }
                    let pair = if big < other {
                        (big, other)
                    } else {
                        (other, big)
                    };
                    seen.insert(pair);
                }
            }
        }

        let mut pairs: Vec<(usize, usize)> = seen.into_iter().collect();
        pairs.sort_unstable();
        pairs
    }

    fn cell_coords(&self, p: Vec3) -> (i32, i32, i32) {
        let inv = 1.0 / self.cell_size;
        (
            (p.x * inv).floor() as i32,
            (p.y * inv).floor() as i32,
            (p.z * inv).floor() as i32,
        )
    }
}

/// Computes the narrowphase AABB contact manifold between two bodies, if overlapping.
///
/// The returned normal points from `body_a` toward `body_b`.
pub fn collide_aabb(
    a: usize,
    body_a: &PhysicsBody,
    b: usize,
    body_b: &PhysicsBody,
) -> Option<ContactManifold> {
    let delta = body_b.position - body_a.position;
    let overlap_x = (body_a.half_extents.x + body_b.half_extents.x) - delta.x.abs();
    if overlap_x <= 0.0 {
        return None;
    }
    let overlap_y = (body_a.half_extents.y + body_b.half_extents.y) - delta.y.abs();
    if overlap_y <= 0.0 {
        return None;
    }
    let overlap_z = (body_a.half_extents.z + body_b.half_extents.z) - delta.z.abs();
    if overlap_z <= 0.0 {
        return None;
    }

    let (normal, penetration) = if overlap_x <= overlap_y && overlap_x <= overlap_z {
        let sign = if delta.x < 0.0 { -1.0 } else { 1.0 };
        (Vec3::new(sign, 0.0, 0.0), overlap_x)
    } else if overlap_y <= overlap_z {
        let sign = if delta.y < 0.0 { -1.0 } else { 1.0 };
        (Vec3::new(0.0, sign, 0.0), overlap_y)
    } else {
        let sign = if delta.z < 0.0 { -1.0 } else { 1.0 };
        (Vec3::new(0.0, 0.0, sign), overlap_z)
    };

    Some(ContactManifold {
        a,
        b,
        normal,
        penetration,
    })
}

/// Slab-method ray-vs-AABB intersection returning `(distance, normal)`.
fn ray_vs_aabb(ray: &Ray, min: Vec3, max: Vec3, max_dist: f32) -> Option<(f32, Vec3)> {
    if !max_dist.is_finite() || max_dist < 0.0 {
        return None;
    }
    let dir = ray.direction.normalize_or_zero();
    if dir == Vec3::ZERO {
        return None;
    }

    let origin = ray.origin;
    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;
    let mut hit_normal = Vec3::ZERO;

    let orig_arr = origin.to_array();
    let dir_arr = dir.to_array();
    let min_arr = min.to_array();
    let max_arr = max.to_array();

    for axis in 0..3 {
        let d = dir_arr[axis];
        let o = orig_arr[axis];
        let lo = min_arr[axis];
        let hi = max_arr[axis];

        if d.abs() <= 1e-8 {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }

        let inv_d = 1.0 / d;
        let t1 = (lo - o) * inv_d;
        let t2 = (hi - o) * inv_d;
        let (t_enter, t_exit) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };

        if t_enter > t_min {
            t_min = t_enter;
            let mut n = [0.0f32; 3];
            n[axis] = if inv_d > 0.0 { -1.0 } else { 1.0 };
            hit_normal = Vec3::from_array(n);
        }

        t_max = t_max.min(t_exit);
        if t_min > t_max {
            return None;
        }
    }

    if t_max < 0.0 {
        return None;
    }

    if t_min >= 0.0 {
        if t_min > max_dist {
            return None;
        }
        Some((t_min, hit_normal))
    } else {
        // Ray origin starts inside the AABB.
        Some((0.0, -dir))
    }
}

/// Self-contained 3D AABB physics simulation solver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsSolver {
    pub gravity: Vec3,
    pub bodies: Vec<PhysicsBody>,
    pub grid: SpatialGrid,
}

impl Default for PhysicsSolver {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsSolver {
    /// Creates a new solver with standard Earth Y-up gravity `(0, -9.81, 0)`.
    pub fn new() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            bodies: Vec::new(),
            grid: SpatialGrid::default(),
        }
    }

    /// Creates a solver with a custom gravity vector.
    pub fn with_gravity(gravity: Vec3) -> Self {
        Self {
            gravity,
            bodies: Vec::new(),
            grid: SpatialGrid::default(),
        }
    }

    /// Configures the broadphase spatial grid cell size.
    pub fn with_cell_size(mut self, cell_size: f32) -> Self {
        self.grid = SpatialGrid::new(cell_size);
        self
    }

    /// Adds a body to the simulation and returns its index in `self.bodies`.
    pub fn add_body(&mut self, body: PhysicsBody) -> usize {
        let index = self.bodies.len();
        self.bodies.push(body);
        index
    }

    /// Detects all current narrowphase contacts using the broadphase spatial grid.
    ///
    /// Pairs involving two static (or zero `inv_mass`) bodies are ignored.
    pub fn detect_contacts(&self) -> Vec<ContactManifold> {
        let mut grid = SpatialGrid::new(self.grid.cell_size());
        grid.rebuild(&self.bodies);
        self.detect_contacts_with_grid(&grid)
    }

    /// Returns the recommended worker thread count for [`Self::step_parallel`].
    pub fn default_thread_count() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .max(1)
    }

    /// Advances all dynamic bodies by `dt` seconds (clamped to `0.1`s).
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(MAX_STEP_DT);

        // Reset grounded state and integrate velocity/position (semi-implicit Euler).
        for body in &mut self.bodies {
            if body.is_static || body.inv_mass <= 0.0 {
                body.grounded = false;
                continue;
            }
            body.grounded = false;
            body.velocity += self.gravity * dt;
            body.position += body.velocity * dt;
        }

        // Broadphase + narrowphase detection using the solver's persistent grid cache.
        self.grid.rebuild(&self.bodies);
        let contacts = self.detect_contacts_with_grid(&self.grid);

        // Resolve contacts sequentially.
        for contact in contacts {
            self.resolve_contact(contact);
        }
    }

    /// Advances all dynamic bodies by `dt` seconds (clamped to `0.1`s) using up to
    /// `threads` worker threads via `std::thread::scope`.
    ///
    /// Falls back to [`Self::step`] when `threads <= 1` or there is at most one body.
    /// Contacts are sorted by `(a, b)` and resolved deterministically so results match
    /// single-threaded [`Self::step`].
    pub fn step_parallel(&mut self, dt: f32, threads: usize) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let threads = threads.max(1);
        if threads <= 1 || self.bodies.len() <= 1 {
            self.step(dt);
            return;
        }
        let dt = dt.min(MAX_STEP_DT);

        // Reset grounded state and integrate velocity/position in parallel chunks.
        let gravity = self.gravity;
        let chunk_size = self.bodies.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for chunk in self.bodies.chunks_mut(chunk_size) {
                scope.spawn(move || {
                    for body in chunk {
                        if body.is_static || body.inv_mass <= 0.0 {
                            body.grounded = false;
                            continue;
                        }
                        body.grounded = false;
                        body.velocity += gravity * dt;
                        body.position += body.velocity * dt;
                    }
                });
            }
        });

        // Broadphase + narrowphase detection using the solver's persistent grid cache.
        self.grid.rebuild(&self.bodies);
        let contacts = self.detect_contacts_parallel(&self.grid, threads);

        // Resolve contacts sequentially in deterministic `(a, b)` order to match `step`.
        for contact in contacts {
            self.resolve_contact(contact);
        }
    }

    /// Casts a ray against all bodies and returns the closest hit within `max_dist`.
    pub fn raycast(&self, ray: Ray, max_dist: f32) -> Option<RayHit> {
        let dir = ray.direction.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let norm_ray = Ray {
            origin: ray.origin,
            direction: dir,
        };

        let mut closest: Option<RayHit> = None;
        let mut best_dist = max_dist;

        for body in &self.bodies {
            if let Some((distance, normal)) =
                ray_vs_aabb(&norm_ray, body.aabb_min(), body.aabb_max(), best_dist)
            {
                best_dist = distance;
                closest = Some(RayHit {
                    body_id: body.id,
                    distance,
                    point: norm_ray.at(distance),
                    normal,
                });
            }
        }

        closest
    }

    fn detect_contacts_with_grid(&self, grid: &SpatialGrid) -> Vec<ContactManifold> {
        let pairs = grid.query_pairs();
        Self::detect_contacts_in_slice(&self.bodies, &pairs)
    }

    fn detect_contacts_parallel(&self, grid: &SpatialGrid, threads: usize) -> Vec<ContactManifold> {
        let pairs = grid.query_pairs();
        if threads <= 1 || pairs.len() < PARALLEL_PAIR_THRESHOLD {
            return Self::detect_contacts_in_slice(&self.bodies, &pairs);
        }

        let bodies = &self.bodies;
        let chunk_size = pairs.len().div_ceil(threads);
        let mut contacts = std::thread::scope(|scope| {
            let handles: Vec<_> = pairs
                .chunks(chunk_size)
                .map(|chunk| scope.spawn(move || Self::detect_contacts_in_slice(bodies, chunk)))
                .collect();

            let mut merged = Vec::new();
            for handle in handles {
                merged.extend(
                    handle
                        .join()
                        .expect("physics contact detection worker panicked"),
                );
            }
            merged
        });
        contacts.sort_unstable_by_key(|c| (c.a, c.b));
        contacts
    }

    fn detect_contacts_in_slice(
        bodies: &[PhysicsBody],
        pairs: &[(usize, usize)],
    ) -> Vec<ContactManifold> {
        let mut contacts = Vec::new();
        for &(i, j) in pairs {
            let a = &bodies[i];
            let b = &bodies[j];
            if (a.is_static || a.inv_mass <= 0.0) && (b.is_static || b.inv_mass <= 0.0) {
                continue;
            }
            if let Some(manifold) = collide_aabb(i, a, j, b) {
                contacts.push(manifold);
            }
        }
        contacts
    }

    fn resolve_contact(&mut self, contact: ContactManifold) {
        let (a_inv, b_inv, a_rest, b_rest, a_fric, b_fric, a_static, b_static, a_vel, b_vel) = {
            let a = &self.bodies[contact.a];
            let b = &self.bodies[contact.b];
            (
                if a.is_static { 0.0 } else { a.inv_mass },
                if b.is_static { 0.0 } else { b.inv_mass },
                a.restitution,
                b.restitution,
                a.friction,
                b.friction,
                a.is_static,
                b.is_static,
                a.velocity,
                b.velocity,
            )
        };

        let inv_mass_sum = a_inv + b_inv;
        if inv_mass_sum <= 0.0 {
            return;
        }

        let n = contact.normal;

        // Positional correction along contact normal to eliminate overlap.
        let correction = n * (contact.penetration / inv_mass_sum);
        if !a_static {
            self.bodies[contact.a].position -= correction * a_inv;
        }
        if !b_static {
            self.bodies[contact.b].position += correction * b_inv;
        }

        // Update grounded state when supported from below.
        if n.y > GROUND_NORMAL_Y_THRESHOLD && !b_static {
            self.bodies[contact.b].grounded = true;
        } else if n.y < -GROUND_NORMAL_Y_THRESHOLD && !a_static {
            self.bodies[contact.a].grounded = true;
        }

        // Relative velocity from A to B along the normal.
        let rv = b_vel - a_vel;
        let vel_along_normal = rv.dot(n);
        if vel_along_normal > 0.0 {
            return;
        }

        let restitution = if vel_along_normal.abs() < RESTITUTION_VELOCITY_THRESHOLD {
            0.0
        } else {
            a_rest.max(b_rest).clamp(0.0, 1.0)
        };

        let j = -(1.0 + restitution) * vel_along_normal / inv_mass_sum;
        let normal_impulse = n * j;

        if !a_static {
            self.bodies[contact.a].velocity -= normal_impulse * a_inv;
        }
        if !b_static {
            self.bodies[contact.b].velocity += normal_impulse * b_inv;
        }

        // Coulomb friction impulse along the contact tangent.
        let rv_after = self.bodies[contact.b].velocity - self.bodies[contact.a].velocity;
        let tangent = rv_after - n * rv_after.dot(n);
        if tangent.length_squared() > 1e-10 {
            let t = tangent.normalize();
            let jt_raw = -rv_after.dot(t) / inv_mass_sum;
            let mu = (a_fric.max(0.0) * b_fric.max(0.0)).sqrt();
            let max_friction = j * mu;
            let jt = jt_raw.clamp(-max_friction, max_friction);
            let friction_impulse = t * jt;

            if !a_static {
                self.bodies[contact.a].velocity -= friction_impulse * a_inv;
            }
            if !b_static {
                self.bodies[contact.b].velocity += friction_impulse * b_inv;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_version_is_one() {
        assert_eq!(cairn_physics_abi_version(), 1);
    }

    #[test]
    fn free_fall_under_gravity() {
        let mut solver = PhysicsSolver::new();
        let idx = solver.add_body(PhysicsBody::new_dynamic(
            1,
            Vec3::new(0.0, 10.0, 0.0),
            Vec3::splat(0.5),
            1.0,
        ));

        let dt = 1.0 / 60.0;
        for _ in 0..60 {
            solver.step(dt);
        }

        let body = &solver.bodies[idx];
        assert!(body.velocity.y < -9.5 && body.velocity.y > -10.1);
        assert!(body.position.y < 5.5 && body.position.y > 4.5);
        assert!(!body.grounded);
    }

    #[test]
    fn static_ground_collision_and_grounded_flag() {
        let mut solver = PhysicsSolver::new();
        // Top surface of static ground sits at y = 0.0.
        solver.add_body(PhysicsBody::new_static(
            1,
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(50.0, 0.5, 50.0),
        ));
        let box_idx = solver.add_body(PhysicsBody::new_dynamic(
            2,
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::splat(0.5),
            2.0,
        ));

        for _ in 0..180 {
            solver.step(1.0 / 60.0);
        }

        let body = &solver.bodies[box_idx];
        assert!(
            (body.position.y - 0.5).abs() < 1e-3,
            "pos={}",
            body.position
        );
        assert!(body.velocity.y.abs() < 1e-3, "vel={}", body.velocity);
        assert!(body.grounded);
    }

    #[test]
    fn bounce_restitution_reverses_velocity() {
        let mut solver = PhysicsSolver::with_gravity(Vec3::ZERO);
        solver.add_body(
            PhysicsBody::new_static(1, Vec3::new(0.0, -0.5, 0.0), Vec3::new(10.0, 0.5, 10.0))
                .with_restitution(0.0),
        );
        let ball_idx = solver.add_body(
            PhysicsBody::new_dynamic(2, Vec3::new(0.0, 0.55, 0.0), Vec3::splat(0.5), 1.0)
                .with_velocity(Vec3::new(0.0, -10.0, 0.0))
                .with_restitution(0.8),
        );

        solver.step(1.0 / 60.0);

        let ball = &solver.bodies[ball_idx];
        assert!(
            (ball.velocity.y - 8.0).abs() < 1e-3,
            "expected bounce vy=8.0, got {}",
            ball.velocity.y
        );
        assert!(ball.position.y >= 0.5 - 1e-4);
    }

    #[test]
    fn raycast_hit_and_miss() {
        let mut solver = PhysicsSolver::new();
        solver.add_body(PhysicsBody::new_static(
            10,
            Vec3::new(0.0, 0.0, -5.0),
            Vec3::splat(1.0),
        ));
        solver.add_body(PhysicsBody::new_static(
            20,
            Vec3::new(0.0, 0.0, -10.0),
            Vec3::splat(1.0),
        ));

        let hit = solver
            .raycast(Ray::new(Vec3::ZERO, Vec3::NEG_Z), 50.0)
            .expect("expected ray hit");
        assert_eq!(hit.body_id, 10);
        assert!((hit.distance - 4.0).abs() < 1e-4);
        assert!((hit.point - Vec3::new(0.0, 0.0, -4.0)).length() < 1e-4);
        assert!((hit.normal - Vec3::Z).length() < 1e-4);

        // Max distance shorter than nearest face misses.
        assert!(
            solver
                .raycast(Ray::new(Vec3::ZERO, Vec3::NEG_Z), 3.0)
                .is_none()
        );

        // Off-target ray misses both bodies.
        assert!(
            solver
                .raycast(Ray::new(Vec3::new(5.0, 0.0, 0.0), Vec3::NEG_Z), 50.0)
                .is_none()
        );

        // Opposite direction misses.
        assert!(
            solver
                .raycast(Ray::new(Vec3::ZERO, Vec3::Z), 50.0)
                .is_none()
        );
    }

    #[test]
    fn broadphase_spatial_grid_and_detect_contacts() {
        let mut grid = SpatialGrid::new(2.0);
        let a = PhysicsBody::new_dynamic(1, Vec3::new(0.0, 0.0, 0.0), Vec3::splat(0.6), 1.0);
        let b = PhysicsBody::new_dynamic(2, Vec3::new(0.8, 0.0, 0.0), Vec3::splat(0.6), 1.0);
        let far = PhysicsBody::new_dynamic(3, Vec3::new(20.0, 0.0, 0.0), Vec3::splat(0.5), 1.0);
        let oversized_floor =
            PhysicsBody::new_static(4, Vec3::new(0.0, -1.0, 0.0), Vec3::new(100.0, 0.5, 100.0));

        grid.insert_body(0, &a);
        grid.insert_body(1, &b);
        grid.insert_body(2, &far);

        let pairs = grid.query_pairs();
        assert_eq!(pairs, vec![(0, 1)]);

        // Oversized body still pairs with every body without flooding the grid.
        grid.insert_body(3, &oversized_floor);
        let pairs_with_floor = grid.query_pairs();
        assert_eq!(pairs_with_floor, vec![(0, 1), (0, 3), (1, 3), (2, 3)]);

        let mut solver = PhysicsSolver::new().with_cell_size(2.0);
        solver.add_body(a);
        solver.add_body(b);
        solver.add_body(far);
        let contacts = solver.detect_contacts();
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].a, 0);
        assert_eq!(contacts[0].b, 1);
        assert!((contacts[0].penetration - 0.4).abs() < 1e-4);
        assert!((contacts[0].normal - Vec3::X).length() < 1e-4);
    }

    #[test]
    fn serde_round_trip() {
        let mut solver = PhysicsSolver::with_gravity(Vec3::new(0.0, -5.0, 0.0)).with_cell_size(3.0);
        solver.add_body(PhysicsBody::new_static(
            1,
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(20.0, 0.5, 20.0),
        ));
        solver.add_body(
            PhysicsBody::new_dynamic(2, Vec3::new(1.0, 4.0, -2.0), Vec3::splat(0.5), 2.5)
                .with_velocity(Vec3::new(0.5, -1.0, 0.25))
                .with_restitution(0.6)
                .with_friction(0.3),
        );
        // Populate the skipped broadphase cache before round-tripping.
        solver.step(1.0 / 60.0);

        let restored: PhysicsSolver = test_serde::round_trip(&solver);
        assert_eq!(restored, solver);

        let ray = Ray::new(Vec3::new(1.0, 2.0, 3.0), Vec3::NEG_Z);
        assert_eq!(test_serde::round_trip(&ray), ray);

        let hit = RayHit {
            body_id: 2,
            distance: 4.5,
            point: Vec3::new(1.0, 2.0, -1.5),
            normal: Vec3::Z,
        };
        assert_eq!(test_serde::round_trip(&hit), hit);

        let manifold = ContactManifold {
            a: 0,
            b: 1,
            normal: Vec3::Y,
            penetration: 0.125,
        };
        assert_eq!(test_serde::round_trip(&manifold), manifold);
    }

    fn build_parallel_test_scene() -> PhysicsSolver {
        let mut solver = PhysicsSolver::new().with_cell_size(2.0);
        // Oversized static floor (top surface at y = 0.0) ensures > PARALLEL_PAIR_THRESHOLD pairs.
        solver.add_body(PhysicsBody::new_static(
            1,
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(50.0, 0.5, 50.0),
        ));

        let mut next_id = 2u64;
        for x in 0..8 {
            for z in 0..4 {
                let px = (x as f32 - 3.5) * 2.0;
                let pz = (z as f32 - 1.5) * 2.0;
                solver.add_body(
                    PhysicsBody::new_dynamic(
                        next_id,
                        Vec3::new(px, 0.6, pz),
                        Vec3::splat(0.5),
                        1.0 + (x % 3) as f32 * 0.5,
                    )
                    .with_restitution(0.1 * (z as f32))
                    .with_friction(0.4 + 0.1 * (x % 3) as f32),
                );
                next_id += 1;

                solver.add_body(
                    PhysicsBody::new_dynamic(
                        next_id,
                        Vec3::new(px, 1.8, pz),
                        Vec3::splat(0.5),
                        1.5,
                    )
                    .with_velocity(Vec3::new(0.2 * ((x as f32) - 3.5), 0.0, 0.0))
                    .with_restitution(0.2),
                );
                next_id += 1;
            }
        }

        for i in 0..16 {
            solver.add_body(PhysicsBody::new_dynamic(
                next_id,
                Vec3::new((i as f32 - 7.5) * 2.5, 25.0 + (i % 4) as f32, 12.0),
                Vec3::splat(0.5),
                1.0,
            ));
            next_id += 1;
        }

        solver
    }

    #[test]
    fn default_thread_count_is_at_least_one() {
        assert!(PhysicsSolver::default_thread_count() >= 1);
    }

    #[test]
    fn step_parallel_matches_single_threaded_step() {
        let mut single = build_parallel_test_scene();
        let mut parallel = single.clone();
        let dt = 1.0 / 60.0;

        for _ in 0..90 {
            single.step(dt);
            parallel.step_parallel(dt, 4);
        }

        assert_eq!(single.bodies.len(), parallel.bodies.len());
        let mut any_grounded = false;
        let mut any_airborne = false;
        for (s, p) in single.bodies.iter().zip(parallel.bodies.iter()) {
            assert!(
                (p.position - s.position).length() < 1e-5,
                "position mismatch for body {}: single={}, parallel={}",
                s.id,
                s.position,
                p.position
            );
            assert!(
                (p.velocity - s.velocity).length() < 1e-5,
                "velocity mismatch for body {}: single={}, parallel={}",
                s.id,
                s.velocity,
                p.velocity
            );
            assert_eq!(
                p.grounded, s.grounded,
                "grounded mismatch for body {}",
                s.id
            );
            if !s.is_static {
                any_grounded |= s.grounded;
                any_airborne |= !s.grounded;
            }
        }
        assert!(any_grounded, "expected at least one grounded dynamic body");
        assert!(any_airborne, "expected at least one airborne dynamic body");
    }

    #[test]
    fn step_parallel_single_thread_fallback() {
        let mut single = build_parallel_test_scene();
        let mut fallback_zero = single.clone();
        let mut fallback_one = single.clone();
        let dt = 1.0 / 60.0;

        for _ in 0..30 {
            single.step(dt);
            fallback_zero.step_parallel(dt, 0);
            fallback_one.step_parallel(dt, 1);
        }

        for (i, s) in single.bodies.iter().enumerate() {
            let z = &fallback_zero.bodies[i];
            let o = &fallback_one.bodies[i];
            assert!((z.position - s.position).length() < 1e-5);
            assert!((z.velocity - s.velocity).length() < 1e-5);
            assert_eq!(z.grounded, s.grounded);
            assert!((o.position - s.position).length() < 1e-5);
            assert!((o.velocity - s.velocity).length() < 1e-5);
            assert_eq!(o.grounded, s.grounded);
        }
    }

    /// Minimal self-contained `serde` value serializer/deserializer for unit testing
    /// round-trips without adding extra crates to `Cargo.toml`.
    mod test_serde {
        use serde::de::{DeserializeOwned, MapAccess, SeqAccess, Visitor};
        use serde::ser::{
            Impossible, SerializeMap, SerializeSeq, SerializeStruct, SerializeTuple,
            SerializeTupleStruct,
        };
        use serde::{Deserializer, Serialize, Serializer};
        use std::fmt;

        #[derive(Debug, Clone)]
        struct TestError(String);

        impl fmt::Display for TestError {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl std::error::Error for TestError {}

        impl serde::ser::Error for TestError {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(msg.to_string())
            }
        }

        impl serde::de::Error for TestError {
            fn custom<T: fmt::Display>(msg: T) -> Self {
                Self(msg.to_string())
            }
        }

        #[derive(Debug, Clone)]
        enum Value {
            Unit,
            Bool(bool),
            I64(i64),
            U64(u64),
            F32(f32),
            F64(f64),
            Str(String),
            Seq(Vec<Value>),
            Map(Vec<(String, Value)>),
        }

        struct ValueSerializer;

        impl Serializer for ValueSerializer {
            type Ok = Value;
            type Error = TestError;
            type SerializeSeq = SeqSer;
            type SerializeTuple = SeqSer;
            type SerializeTupleStruct = SeqSer;
            type SerializeTupleVariant = Impossible<Value, TestError>;
            type SerializeMap = MapSer;
            type SerializeStruct = StructSer;
            type SerializeStructVariant = Impossible<Value, TestError>;

            fn serialize_bool(self, v: bool) -> Result<Value, TestError> {
                Ok(Value::Bool(v))
            }

            fn serialize_i8(self, v: i8) -> Result<Value, TestError> {
                Ok(Value::I64(v as i64))
            }

            fn serialize_i16(self, v: i16) -> Result<Value, TestError> {
                Ok(Value::I64(v as i64))
            }

            fn serialize_i32(self, v: i32) -> Result<Value, TestError> {
                Ok(Value::I64(v as i64))
            }

            fn serialize_i64(self, v: i64) -> Result<Value, TestError> {
                Ok(Value::I64(v))
            }

            fn serialize_u8(self, v: u8) -> Result<Value, TestError> {
                Ok(Value::U64(v as u64))
            }

            fn serialize_u16(self, v: u16) -> Result<Value, TestError> {
                Ok(Value::U64(v as u64))
            }

            fn serialize_u32(self, v: u32) -> Result<Value, TestError> {
                Ok(Value::U64(v as u64))
            }

            fn serialize_u64(self, v: u64) -> Result<Value, TestError> {
                Ok(Value::U64(v))
            }

            fn serialize_f32(self, v: f32) -> Result<Value, TestError> {
                Ok(Value::F32(v))
            }

            fn serialize_f64(self, v: f64) -> Result<Value, TestError> {
                Ok(Value::F64(v))
            }

            fn serialize_char(self, v: char) -> Result<Value, TestError> {
                Ok(Value::Str(v.to_string()))
            }

            fn serialize_str(self, v: &str) -> Result<Value, TestError> {
                Ok(Value::Str(v.to_owned()))
            }

            fn serialize_bytes(self, v: &[u8]) -> Result<Value, TestError> {
                Ok(Value::Seq(
                    v.iter().map(|&b| Value::U64(b as u64)).collect(),
                ))
            }

            fn serialize_none(self) -> Result<Value, TestError> {
                Ok(Value::Unit)
            }

            fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Value, TestError> {
                value.serialize(self)
            }

            fn serialize_unit(self) -> Result<Value, TestError> {
                Ok(Value::Unit)
            }

            fn serialize_unit_struct(self, _name: &'static str) -> Result<Value, TestError> {
                Ok(Value::Unit)
            }

            fn serialize_unit_variant(
                self,
                _name: &'static str,
                _variant_index: u32,
                variant: &'static str,
            ) -> Result<Value, TestError> {
                Ok(Value::Str(variant.to_owned()))
            }

            fn serialize_newtype_struct<T: ?Sized + Serialize>(
                self,
                _name: &'static str,
                value: &T,
            ) -> Result<Value, TestError> {
                value.serialize(self)
            }

            fn serialize_newtype_variant<T: ?Sized + Serialize>(
                self,
                _name: &'static str,
                _variant_index: u32,
                _variant: &'static str,
                _value: &T,
            ) -> Result<Value, TestError> {
                Err(TestError("newtype variant unsupported".into()))
            }

            fn serialize_seq(self, len: Option<usize>) -> Result<SeqSer, TestError> {
                Ok(SeqSer(Vec::with_capacity(len.unwrap_or(0))))
            }

            fn serialize_tuple(self, len: usize) -> Result<SeqSer, TestError> {
                Ok(SeqSer(Vec::with_capacity(len)))
            }

            fn serialize_tuple_struct(
                self,
                _name: &'static str,
                len: usize,
            ) -> Result<SeqSer, TestError> {
                Ok(SeqSer(Vec::with_capacity(len)))
            }

            fn serialize_tuple_variant(
                self,
                _name: &'static str,
                _variant_index: u32,
                _variant: &'static str,
                _len: usize,
            ) -> Result<Impossible<Value, TestError>, TestError> {
                Err(TestError("tuple variant unsupported".into()))
            }

            fn serialize_map(self, len: Option<usize>) -> Result<MapSer, TestError> {
                Ok(MapSer {
                    entries: Vec::with_capacity(len.unwrap_or(0)),
                    pending_key: None,
                })
            }

            fn serialize_struct(
                self,
                _name: &'static str,
                len: usize,
            ) -> Result<StructSer, TestError> {
                Ok(StructSer(Vec::with_capacity(len)))
            }

            fn serialize_struct_variant(
                self,
                _name: &'static str,
                _variant_index: u32,
                _variant: &'static str,
                _len: usize,
            ) -> Result<Impossible<Value, TestError>, TestError> {
                Err(TestError("struct variant unsupported".into()))
            }
        }

        struct SeqSer(Vec<Value>);

        impl SerializeSeq for SeqSer {
            type Ok = Value;
            type Error = TestError;

            fn serialize_element<T: ?Sized + Serialize>(
                &mut self,
                value: &T,
            ) -> Result<(), TestError> {
                self.0.push(value.serialize(ValueSerializer)?);
                Ok(())
            }

            fn end(self) -> Result<Value, TestError> {
                Ok(Value::Seq(self.0))
            }
        }

        impl SerializeTuple for SeqSer {
            type Ok = Value;
            type Error = TestError;

            fn serialize_element<T: ?Sized + Serialize>(
                &mut self,
                value: &T,
            ) -> Result<(), TestError> {
                self.0.push(value.serialize(ValueSerializer)?);
                Ok(())
            }

            fn end(self) -> Result<Value, TestError> {
                Ok(Value::Seq(self.0))
            }
        }

        impl SerializeTupleStruct for SeqSer {
            type Ok = Value;
            type Error = TestError;

            fn serialize_field<T: ?Sized + Serialize>(
                &mut self,
                value: &T,
            ) -> Result<(), TestError> {
                self.0.push(value.serialize(ValueSerializer)?);
                Ok(())
            }

            fn end(self) -> Result<Value, TestError> {
                Ok(Value::Seq(self.0))
            }
        }

        struct StructSer(Vec<(String, Value)>);

        impl SerializeStruct for StructSer {
            type Ok = Value;
            type Error = TestError;

            fn serialize_field<T: ?Sized + Serialize>(
                &mut self,
                key: &'static str,
                value: &T,
            ) -> Result<(), TestError> {
                self.0
                    .push((key.to_owned(), value.serialize(ValueSerializer)?));
                Ok(())
            }

            fn end(self) -> Result<Value, TestError> {
                Ok(Value::Map(self.0))
            }
        }

        struct MapSer {
            entries: Vec<(String, Value)>,
            pending_key: Option<String>,
        }

        impl SerializeMap for MapSer {
            type Ok = Value;
            type Error = TestError;

            fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), TestError> {
                match key.serialize(ValueSerializer)? {
                    Value::Str(s) => {
                        self.pending_key = Some(s);
                        Ok(())
                    }
                    other => Err(TestError(format!("expected string map key, got {other:?}"))),
                }
            }

            fn serialize_value<T: ?Sized + Serialize>(
                &mut self,
                value: &T,
            ) -> Result<(), TestError> {
                let key = self
                    .pending_key
                    .take()
                    .ok_or_else(|| TestError("missing map key".into()))?;
                self.entries.push((key, value.serialize(ValueSerializer)?));
                Ok(())
            }

            fn end(self) -> Result<Value, TestError> {
                Ok(Value::Map(self.entries))
            }
        }

        impl<'de> Deserializer<'de> for Value {
            type Error = TestError;

            fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TestError> {
                match self {
                    Value::Unit => visitor.visit_unit(),
                    Value::Bool(v) => visitor.visit_bool(v),
                    Value::I64(v) => visitor.visit_i64(v),
                    Value::U64(v) => visitor.visit_u64(v),
                    Value::F32(v) => visitor.visit_f32(v),
                    Value::F64(v) => visitor.visit_f64(v),
                    Value::Str(s) => visitor.visit_string(s),
                    Value::Seq(items) => visitor.visit_seq(ValueSeq {
                        iter: items.into_iter(),
                    }),
                    Value::Map(entries) => visitor.visit_map(ValueMap {
                        iter: entries.into_iter(),
                        pending_value: None,
                    }),
                }
            }

            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map struct enum identifier ignored_any
            }
        }

        struct ValueSeq {
            iter: std::vec::IntoIter<Value>,
        }

        impl<'de> SeqAccess<'de> for ValueSeq {
            type Error = TestError;

            fn next_element_seed<T: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: T,
            ) -> Result<Option<T::Value>, TestError> {
                match self.iter.next() {
                    Some(v) => seed.deserialize(v).map(Some),
                    None => Ok(None),
                }
            }
        }

        struct ValueMap {
            iter: std::vec::IntoIter<(String, Value)>,
            pending_value: Option<Value>,
        }

        impl<'de> MapAccess<'de> for ValueMap {
            type Error = TestError;

            fn next_key_seed<K: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: K,
            ) -> Result<Option<K::Value>, TestError> {
                match self.iter.next() {
                    Some((k, v)) => {
                        self.pending_value = Some(v);
                        seed.deserialize(Value::Str(k)).map(Some)
                    }
                    None => Ok(None),
                }
            }

            fn next_value_seed<V: serde::de::DeserializeSeed<'de>>(
                &mut self,
                seed: V,
            ) -> Result<V::Value, TestError> {
                let v = self
                    .pending_value
                    .take()
                    .ok_or_else(|| TestError("missing map value".into()))?;
                seed.deserialize(v)
            }
        }

        pub fn round_trip<T: Serialize + DeserializeOwned>(value: &T) -> T {
            let encoded = value
                .serialize(ValueSerializer)
                .expect("serde serialize failed");
            T::deserialize(encoded).expect("serde deserialize failed")
        }
    }
}
