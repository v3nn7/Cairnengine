//! Fixed-timestep physics runtime connecting rigidbodies, box colliders,
//! trigger volumes, gravity, a collision layer matrix, and impulse response.
//!
//! This module is intentionally self-contained and deterministic (using
//! `BTreeMap`/`BTreeSet` iteration order) so it can run headless in tests,
//! dedicated servers, or editor play mode.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Number of discrete collision layers supported by [`CollisionLayerMatrix`].
pub const MAX_COLLISION_LAYERS: usize = 32;

/// Unique identifier for a body registered inside [`PhysicsRuntime`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct BodyId(pub u64);

impl fmt::Display for BodyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BodyId({})", self.0)
    }
}

/// Dynamic behavior classification for a [`Rigidbody`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BodyType {
    /// Affected by gravity, forces, impulses, and positional resolution.
    #[default]
    Dynamic,
    /// Infinite mass; moves according to its velocity or explicit position edits.
    Kinematic,
    /// Infinite mass and immovable by physics forces or collisions.
    Static,
}

/// Axis-aligned bounding box in world space.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Aabb {
    /// Minimum corner `(min_x, min_y, min_z)`.
    pub min: Vec3,
    /// Maximum corner `(max_x, max_y, max_z)`.
    pub max: Vec3,
}

impl Aabb {
    /// Constructs an AABB from a center point and non-negative half-extents.
    #[must_use]
    pub fn from_center_half_extents(center: Vec3, half_extents: Vec3) -> Self {
        let he = half_extents.max(Vec3::ZERO);
        Self {
            min: center - he,
            max: center + he,
        }
    }

    /// Returns the geometric center of the box.
    #[must_use]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the full dimensions `(width, height, depth)` of the box.
    #[must_use]
    pub fn size(&self) -> Vec3 {
        (self.max - self.min).max(Vec3::ZERO)
    }

    /// Returns `true` if `point` lies inside or on the boundary of this box.
    #[must_use]
    pub fn contains_point(&self, point: Vec3) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
            && point.z >= self.min.z
            && point.z <= self.max.z
    }

    /// Returns `true` if this box overlaps `other` along all three axes.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    /// Computes the minimum-translation-axis overlap between `self` (A) and `other` (B).
    ///
    /// The returned normal points from A toward B. Returns `None` if separated.
    #[must_use]
    pub fn overlap(&self, other: &Self) -> Option<OverlapInfo> {
        let overlap_x = self.max.x.min(other.max.x) - self.min.x.max(other.min.x);
        if overlap_x < 0.0 {
            return None;
        }
        let overlap_y = self.max.y.min(other.max.y) - self.min.y.max(other.min.y);
        if overlap_y < 0.0 {
            return None;
        }
        let overlap_z = self.max.z.min(other.max.z) - self.min.z.max(other.min.z);
        if overlap_z < 0.0 {
            return None;
        }

        let center_delta = other.center() - self.center();

        let (normal, penetration) = if overlap_x <= overlap_y && overlap_x <= overlap_z {
            let sign = if center_delta.x < 0.0 { -1.0 } else { 1.0 };
            (Vec3::new(sign, 0.0, 0.0), overlap_x)
        } else if overlap_y <= overlap_z {
            let sign = if center_delta.y < 0.0 { -1.0 } else { 1.0 };
            (Vec3::new(0.0, sign, 0.0), overlap_y)
        } else {
            let sign = if center_delta.z < 0.0 { -1.0 } else { 1.0 };
            (Vec3::new(0.0, 0.0, sign), overlap_z)
        };

        let contact_min = self.min.max(other.min);
        let contact_max = self.max.min(other.max);
        let contact_point = (contact_min + contact_max) * 0.5;

        Some(OverlapInfo {
            normal,
            penetration,
            contact_point,
        })
    }
}

/// Geometric contact result produced by [`Aabb::overlap`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OverlapInfo {
    /// Unit normal pointing from box A toward box B.
    pub normal: Vec3,
    /// Penetration depth along `normal`.
    pub penetration: f32,
    /// Approximate midpoint of the overlapping volume.
    pub contact_point: Vec3,
}

/// Symmetric 32x32 collision layer matrix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollisionLayerMatrix {
    masks: [u32; MAX_COLLISION_LAYERS],
}

impl Default for CollisionLayerMatrix {
    fn default() -> Self {
        Self::all_enabled()
    }
}

impl CollisionLayerMatrix {
    /// Creates a matrix where every layer collides with every other layer.
    #[must_use]
    pub fn all_enabled() -> Self {
        Self {
            masks: [u32::MAX; MAX_COLLISION_LAYERS],
        }
    }

    /// Creates a matrix where no layers collide.
    #[must_use]
    pub fn all_disabled() -> Self {
        Self {
            masks: [0; MAX_COLLISION_LAYERS],
        }
    }

    /// Enables or disables collision between `layer_a` and `layer_b` symmetrically.
    ///
    /// Layer indices `>= MAX_COLLISION_LAYERS` are ignored.
    pub fn set_collision(&mut self, layer_a: u8, layer_b: u8, enabled: bool) {
        let a = usize::from(layer_a);
        let b = usize::from(layer_b);
        if a >= MAX_COLLISION_LAYERS || b >= MAX_COLLISION_LAYERS {
            return;
        }
        let bit_b = 1u32 << b;
        let bit_a = 1u32 << a;
        if enabled {
            self.masks[a] |= bit_b;
            self.masks[b] |= bit_a;
        } else {
            self.masks[a] &= !bit_b;
            self.masks[b] &= !bit_a;
        }
    }

    /// Returns `true` if `layer_a` and `layer_b` are allowed to collide in the matrix.
    #[must_use]
    pub fn can_collide(&self, layer_a: u8, layer_b: u8) -> bool {
        let a = usize::from(layer_a);
        let b = usize::from(layer_b);
        if a >= MAX_COLLISION_LAYERS || b >= MAX_COLLISION_LAYERS {
            return false;
        }
        (self.masks[a] & (1u32 << b)) != 0
    }

    /// Returns the raw interaction bitmask for `layer`, or `0` if out of range.
    #[must_use]
    pub fn layer_mask(&self, layer: u8) -> u32 {
        self.masks.get(usize::from(layer)).copied().unwrap_or(0)
    }

    /// Replaces the raw interaction bitmask for `layer`.
    ///
    /// This does not automatically mirror bits onto other rows; prefer
    /// [`Self::set_collision`] when symmetric updates are desired.
    pub fn set_layer_mask(&mut self, layer: u8, mask: u32) {
        if let Some(slot) = self.masks.get_mut(usize::from(layer)) {
            *slot = mask;
        }
    }

    /// Evaluates both the global layer matrix and each body's per-collider bitmask.
    #[must_use]
    pub fn should_collide(&self, layer_a: u8, mask_a: u32, layer_b: u8, mask_b: u32) -> bool {
        if !self.can_collide(layer_a, layer_b) {
            return false;
        }
        let bit_a = 1u32 << usize::from(layer_a);
        let bit_b = 1u32 << usize::from(layer_b);
        (mask_a & bit_b) != 0 && (mask_b & bit_a) != 0
    }
}

/// Axis-aligned box collider attached to a [`Rigidbody`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoxCollider {
    /// Half-extents along local X, Y, Z axes.
    pub half_extents: Vec3,
    /// Offset from the owning body's position.
    pub offset: Vec3,
    /// When `true`, overlaps emit trigger events without physical impulse response.
    pub is_trigger: bool,
    /// Collision layer index (`0..32`).
    pub layer: u8,
    /// Per-collider interaction mask filtered alongside [`CollisionLayerMatrix`].
    pub collision_mask: u32,
}

impl Default for BoxCollider {
    fn default() -> Self {
        Self {
            half_extents: Vec3::splat(0.5),
            offset: Vec3::ZERO,
            is_trigger: false,
            layer: 0,
            collision_mask: u32::MAX,
        }
    }
}

impl BoxCollider {
    /// Creates a solid box collider with the given half-extents.
    #[must_use]
    pub fn solid(half_extents: Vec3) -> Self {
        Self {
            half_extents: half_extents.max(Vec3::ZERO),
            ..Self::default()
        }
    }

    /// Creates a trigger box collider with the given half-extents.
    #[must_use]
    pub fn trigger(half_extents: Vec3) -> Self {
        Self {
            half_extents: half_extents.max(Vec3::ZERO),
            is_trigger: true,
            ..Self::default()
        }
    }

    /// Computes the world-space AABB for a body located at `body_position`.
    #[must_use]
    pub fn world_aabb(&self, body_position: Vec3) -> Aabb {
        Aabb::from_center_half_extents(body_position + self.offset, self.half_extents)
    }
}

/// Rigid body state simulated by [`PhysicsRuntime`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rigidbody {
    /// Assigned identifier (populated when inserted into [`PhysicsRuntime`]).
    pub id: BodyId,
    /// Motion/mass classification.
    pub body_type: BodyType,
    /// World-space position of the body origin.
    pub position: Vec3,
    /// Linear velocity in world units per second.
    pub linear_velocity: Vec3,
    /// Accumulated force to be integrated during the next fixed step.
    pub force_accumulator: Vec3,
    /// Mass in kilograms. Ignored (infinite mass) for static/kinematic bodies.
    pub mass: f32,
    /// Bounciness coefficient in `[0.0, 1.0]`.
    pub restitution: f32,
    /// Coulomb-like tangential friction coefficient in `[0.0, 1.0]`.
    pub friction: f32,
    /// Linear velocity damping factor applied per second in `[0.0, 1.0]`.
    pub linear_damping: f32,
    /// Multiplier applied to world gravity for this body.
    pub gravity_scale: f32,
    /// Whether world gravity affects this body.
    pub use_gravity: bool,
    /// Whether the body participates in simulation and queries.
    pub enabled: bool,
    /// Attached box collider or trigger volume.
    pub collider: BoxCollider,
}

impl Default for Rigidbody {
    fn default() -> Self {
        Self {
            id: BodyId(0),
            body_type: BodyType::Dynamic,
            position: Vec3::ZERO,
            linear_velocity: Vec3::ZERO,
            force_accumulator: Vec3::ZERO,
            mass: 1.0,
            restitution: 0.2,
            friction: 0.4,
            linear_damping: 0.0,
            gravity_scale: 1.0,
            use_gravity: true,
            enabled: true,
            collider: BoxCollider::default(),
        }
    }
}

impl Rigidbody {
    /// Creates a dynamic rigidbody with the given position, half-extents, and mass.
    #[must_use]
    pub fn new_dynamic(position: Vec3, half_extents: Vec3, mass: f32) -> Self {
        Self {
            body_type: BodyType::Dynamic,
            position,
            mass: mass.max(0.0),
            collider: BoxCollider::solid(half_extents),
            ..Self::default()
        }
    }

    /// Creates a static solid collider body.
    #[must_use]
    pub fn new_static(position: Vec3, half_extents: Vec3) -> Self {
        Self {
            body_type: BodyType::Static,
            position,
            mass: 0.0,
            use_gravity: false,
            collider: BoxCollider::solid(half_extents),
            ..Self::default()
        }
    }

    /// Creates a kinematic solid collider body.
    #[must_use]
    pub fn new_kinematic(position: Vec3, half_extents: Vec3) -> Self {
        Self {
            body_type: BodyType::Kinematic,
            position,
            mass: 0.0,
            use_gravity: false,
            collider: BoxCollider::solid(half_extents),
            ..Self::default()
        }
    }

    /// Creates a static trigger volume.
    #[must_use]
    pub fn new_trigger(position: Vec3, half_extents: Vec3) -> Self {
        Self {
            body_type: BodyType::Static,
            position,
            mass: 0.0,
            use_gravity: false,
            collider: BoxCollider::trigger(half_extents),
            ..Self::default()
        }
    }

    /// Returns inverse mass (`0.0` for static, kinematic, trigger-only, or non-positive mass).
    #[must_use]
    pub fn inverse_mass(&self) -> f32 {
        match self.body_type {
            BodyType::Dynamic if self.mass > f32::EPSILON && self.mass.is_finite() => {
                1.0 / self.mass
            }
            _ => 0.0,
        }
    }

    /// Accumulates a continuous world-space force to be applied on the next fixed step.
    pub fn apply_force(&mut self, force: Vec3) {
        if self.body_type == BodyType::Dynamic && force.is_finite() {
            self.force_accumulator += force;
        }
    }

    /// Immediately applies a linear impulse (`Δv = impulse * inv_mass`).
    pub fn apply_impulse(&mut self, impulse: Vec3) {
        let inv_mass = self.inverse_mass();
        if inv_mass > 0.0 && impulse.is_finite() {
            self.linear_velocity += impulse * inv_mass;
        }
    }

    /// Clears all accumulated forces on the body.
    pub fn clear_forces(&mut self) {
        self.force_accumulator = Vec3::ZERO;
    }

    /// Returns the world-space AABB for this body's collider.
    #[must_use]
    pub fn world_aabb(&self) -> Aabb {
        self.collider.world_aabb(self.position)
    }
}

/// Contact manifold generated for a solid-solid collision pair.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ContactManifold {
    /// First body in the pair (canonical order `body_a <= body_b`).
    pub body_a: BodyId,
    /// Second body in the pair.
    pub body_b: BodyId,
    /// Unit contact normal pointing from `body_a` toward `body_b`.
    pub normal: Vec3,
    /// Penetration depth along `normal`.
    pub penetration: f32,
    /// Approximate contact point in world space.
    pub contact_point: Vec3,
}

/// Lifecycle phase for collision and trigger events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CollisionEventKind {
    /// Overlap started during this step.
    Enter,
    /// Overlap persisted from the previous step.
    Stay,
    /// Overlap ended during this step.
    Exit,
}

/// Event emitted for a solid-solid contact pair.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CollisionEvent {
    /// First body in the pair.
    pub body_a: BodyId,
    /// Second body in the pair.
    pub body_b: BodyId,
    /// Event phase.
    pub kind: CollisionEventKind,
    /// Contact normal pointing from `body_a` toward `body_b` (zero on `Exit`).
    pub normal: Vec3,
    /// Penetration depth (zero on `Exit`).
    pub penetration: f32,
    /// Approximate contact point (zero on `Exit`).
    pub contact_point: Vec3,
}

/// Event emitted when a body overlaps a trigger volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TriggerEvent {
    /// Trigger volume body ID.
    pub trigger: BodyId,
    /// Overlapping body ID.
    pub other: BodyId,
    /// Event phase.
    pub kind: CollisionEventKind,
}

/// Configuration parameters for [`PhysicsRuntime`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsConfig {
    /// Duration of one fixed physics substep in seconds.
    pub fixed_dt: f32,
    /// Maximum substeps executed during a single [`PhysicsRuntime::update`] call.
    pub max_substeps: u32,
    /// Maximum frame delta time accepted per update to avoid spiral-of-death.
    pub max_frame_dt: f32,
    /// Constant world-space gravitational acceleration.
    pub gravity: Vec3,
    /// Fraction of positional penetration resolved per substep (`0.0..=1.0`).
    pub position_correction_percent: f32,
    /// Allowed penetration slop before positional correction is applied.
    pub position_correction_slop: f32,
    /// Number of sequential impulse solver iterations per fixed substep.
    pub solver_iterations: u32,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            fixed_dt: 1.0 / 60.0,
            max_substeps: 8,
            max_frame_dt: 0.25,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            position_correction_percent: 0.8,
            position_correction_slop: 0.005,
            solver_iterations: 4,
        }
    }
}

/// Summary returned by [`PhysicsRuntime::step_fixed`] and [`PhysicsRuntime::update`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StepReport {
    /// Number of fixed substeps executed during the call.
    pub substeps_run: u32,
    /// Solid contact manifolds generated during the last substep executed.
    pub contacts: Vec<ContactManifold>,
    /// All collision enter/stay/exit events emitted across the executed substeps.
    pub collision_events: Vec<CollisionEvent>,
    /// All trigger enter/stay/exit events emitted across the executed substeps.
    pub trigger_events: Vec<TriggerEvent>,
    /// Number of currently overlapping trigger pairs after the call.
    pub active_trigger_pairs: usize,
    /// Interpolation alpha in `[0.0, 1.0]` for rendering between previous and current state.
    pub accumulator_alpha: f32,
}

/// Fixed-timestep physics runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsRuntime {
    config: PhysicsConfig,
    layers: CollisionLayerMatrix,
    bodies: BTreeMap<BodyId, Rigidbody>,
    previous_positions: BTreeMap<BodyId, Vec3>,
    active_collisions: BTreeSet<(BodyId, BodyId)>,
    active_triggers: BTreeSet<(BodyId, BodyId)>,
    next_id: u64,
    accumulator: f32,
    step_count: u64,
}

impl Default for PhysicsRuntime {
    fn default() -> Self {
        Self::new(PhysicsConfig::default())
    }
}

impl PhysicsRuntime {
    /// Creates a new empty runtime with the provided configuration.
    #[must_use]
    pub fn new(mut config: PhysicsConfig) -> Self {
        if !config.fixed_dt.is_finite() || config.fixed_dt <= 0.0 {
            config.fixed_dt = 1.0 / 60.0;
        }
        if config.max_substeps == 0 {
            config.max_substeps = 1;
        }
        if !config.max_frame_dt.is_finite() || config.max_frame_dt < 0.0 {
            config.max_frame_dt = 0.25;
        }
        config.position_correction_percent = config.position_correction_percent.clamp(0.0, 1.0);
        config.position_correction_slop = config.position_correction_slop.max(0.0);
        if config.solver_iterations == 0 {
            config.solver_iterations = 1;
        }

        Self {
            config,
            layers: CollisionLayerMatrix::all_enabled(),
            bodies: BTreeMap::new(),
            previous_positions: BTreeMap::new(),
            active_collisions: BTreeSet::new(),
            active_triggers: BTreeSet::new(),
            next_id: 1,
            accumulator: 0.0,
            step_count: 0,
        }
    }

    /// Returns a reference to the runtime configuration.
    #[must_use]
    pub fn config(&self) -> &PhysicsConfig {
        &self.config
    }

    /// Returns the world gravity vector.
    #[must_use]
    pub fn gravity(&self) -> Vec3 {
        self.config.gravity
    }

    /// Updates the world gravity vector.
    pub fn set_gravity(&mut self, gravity: Vec3) {
        if gravity.is_finite() {
            self.config.gravity = gravity;
        }
    }

    /// Returns an immutable reference to the collision layer matrix.
    #[must_use]
    pub fn layers(&self) -> &CollisionLayerMatrix {
        &self.layers
    }

    /// Returns a mutable reference to the collision layer matrix.
    pub fn layers_mut(&mut self) -> &mut CollisionLayerMatrix {
        &mut self.layers
    }

    /// Returns the total number of fixed substeps executed since creation.
    #[must_use]
    pub fn step_count(&self) -> u64 {
        self.step_count
    }

    /// Registers a rigidbody, assigns it a unique [`BodyId`], and returns that ID.
    pub fn add_body(&mut self, mut body: Rigidbody) -> BodyId {
        let id = BodyId(self.next_id);
        self.next_id += 1;
        body.id = id;
        body.restitution = body.restitution.clamp(0.0, 1.0);
        body.friction = body.friction.clamp(0.0, 1.0);
        body.linear_damping = body.linear_damping.clamp(0.0, 1.0);
        body.collider.half_extents = body.collider.half_extents.max(Vec3::ZERO);
        self.previous_positions.insert(id, body.position);
        self.bodies.insert(id, body);
        id
    }

    /// Removes a body and purges any tracked contact/trigger pairs involving it.
    pub fn remove_body(&mut self, id: BodyId) -> Option<Rigidbody> {
        self.previous_positions.remove(&id);
        self.active_collisions.retain(|&(a, b)| a != id && b != id);
        self.active_triggers.retain(|&(a, b)| a != id && b != id);
        self.bodies.remove(&id)
    }

    /// Returns an immutable reference to a body by ID.
    #[must_use]
    pub fn get_body(&self, id: BodyId) -> Option<&Rigidbody> {
        self.bodies.get(&id)
    }

    /// Returns a mutable reference to a body by ID.
    pub fn get_body_mut(&mut self, id: BodyId) -> Option<&mut Rigidbody> {
        self.bodies.get_mut(&id)
    }

    /// Returns the number of registered bodies.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Iterates over all registered bodies in deterministic ID order.
    pub fn bodies(&self) -> impl Iterator<Item = &Rigidbody> {
        self.bodies.values()
    }

    /// Applies a continuous force to `id`. Returns `false` if the body does not exist.
    pub fn apply_force(&mut self, id: BodyId, force: Vec3) -> bool {
        if let Some(body) = self.bodies.get_mut(&id) {
            body.apply_force(force);
            true
        } else {
            false
        }
    }

    /// Applies an instantaneous linear impulse to `id`. Returns `false` if missing.
    pub fn apply_impulse(&mut self, id: BodyId, impulse: Vec3) -> bool {
        if let Some(body) = self.bodies.get_mut(&id) {
            body.apply_impulse(impulse);
            true
        } else {
            false
        }
    }

    /// Returns the render-interpolated position between the previous and current fixed steps.
    #[must_use]
    pub fn interpolated_position(&self, id: BodyId) -> Option<Vec3> {
        let body = self.bodies.get(&id)?;
        let prev = self
            .previous_positions
            .get(&id)
            .copied()
            .unwrap_or(body.position);
        let alpha = (self.accumulator / self.config.fixed_dt).clamp(0.0, 1.0);
        Some(prev.lerp(body.position, alpha))
    }

    /// Clears the accumulated frame time used for fixed-timestep catch-up.
    pub fn reset_accumulator(&mut self) {
        self.accumulator = 0.0;
    }

    /// Returns all enabled bodies whose world AABB intersects `aabb` and matches `layer_mask`.
    #[must_use]
    pub fn query_aabb(&self, aabb: &Aabb, layer_mask: u32) -> Vec<BodyId> {
        self.bodies
            .values()
            .filter(|body| {
                body.enabled
                    && body.collider.layer < MAX_COLLISION_LAYERS as u8
                    && (layer_mask & (1u32 << usize::from(body.collider.layer))) != 0
                    && body.world_aabb().intersects(aabb)
            })
            .map(|body| body.id)
            .collect()
    }

    /// Advances the simulation using a variable frame delta time and fixed substeps.
    pub fn update(&mut self, frame_dt: f32) -> StepReport {
        if frame_dt.is_finite() && frame_dt > 0.0 {
            self.accumulator += frame_dt.min(self.config.max_frame_dt);
        }

        let mut report = StepReport::default();
        let fixed_dt = self.config.fixed_dt;

        while self.accumulator >= fixed_dt && report.substeps_run < self.config.max_substeps {
            let sub = self.step_fixed();
            report.substeps_run += 1;
            report.contacts = sub.contacts;
            report.collision_events.extend(sub.collision_events);
            report.trigger_events.extend(sub.trigger_events);
            self.accumulator -= fixed_dt;
        }

        if report.substeps_run == self.config.max_substeps && self.accumulator >= fixed_dt {
            self.accumulator = 0.0;
        }

        report.active_trigger_pairs = self.active_triggers.len();
        report.accumulator_alpha = (self.accumulator / fixed_dt).clamp(0.0, 1.0);
        report
    }

    /// Executes exactly one fixed timestep substep.
    pub fn step_fixed(&mut self) -> StepReport {
        self.step_fixed_with(|_| ()).0
    }

    /// Run a pose-constraint pass after prediction, before collision detection.
    /// Existing callers keep the same fixed-step path.
    pub fn step_fixed_with<T>(&mut self, project: impl FnOnce(&mut Self) -> T) -> (StepReport, T) {
        let dt = self.config.fixed_dt;
        let gravity = self.config.gravity;

        // 1. Snapshot previous positions and integrate forces -> velocity -> position.
        for body in self.bodies.values_mut() {
            self.previous_positions.insert(body.id, body.position);
            if !body.enabled {
                body.clear_forces();
                continue;
            }

            match body.body_type {
                BodyType::Dynamic => {
                    let inv_mass = body.inverse_mass();
                    if inv_mass > 0.0 {
                        let mut accel = body.force_accumulator * inv_mass;
                        if body.use_gravity {
                            accel += gravity * body.gravity_scale;
                        }
                        body.linear_velocity += accel * dt;
                        let damping = (1.0 - body.linear_damping * dt).clamp(0.0, 1.0);
                        body.linear_velocity *= damping;
                        body.position += body.linear_velocity * dt;
                    }
                    body.clear_forces();
                }
                BodyType::Kinematic => {
                    body.position += body.linear_velocity * dt;
                    body.clear_forces();
                }
                BodyType::Static => {
                    body.clear_forces();
                }
            }
        }

        let projected = project(self);

        // 2. Narrowphase detection across enabled bodies filtered by collision layers.
        let ids: Vec<BodyId> = self.bodies.keys().copied().collect();
        let mut contacts = Vec::new();
        let mut new_collisions = BTreeSet::new();
        let mut new_triggers = BTreeSet::new();

        for i in 0..ids.len() {
            let id_a = ids[i];
            let Some(body_a) = self.bodies.get(&id_a) else {
                continue;
            };
            if !body_a.enabled {
                continue;
            }
            let aabb_a = body_a.world_aabb();
            let trigger_a = body_a.collider.is_trigger;
            let layer_a = body_a.collider.layer;
            let mask_a = body_a.collider.collision_mask;
            let static_a = body_a.body_type == BodyType::Static;

            for &id_b in &ids[i + 1..] {
                let Some(body_b) = self.bodies.get(&id_b) else {
                    continue;
                };
                if !body_b.enabled {
                    continue;
                }
                if !self.layers.should_collide(
                    layer_a,
                    mask_a,
                    body_b.collider.layer,
                    body_b.collider.collision_mask,
                ) {
                    continue;
                }

                let trigger_b = body_b.collider.is_trigger;
                // Skip static-static solid pairs; triggers still fire if either is a trigger.
                if static_a && body_b.body_type == BodyType::Static && !trigger_a && !trigger_b {
                    continue;
                }

                let aabb_b = body_b.world_aabb();
                let Some(overlap) = aabb_a.overlap(&aabb_b) else {
                    continue;
                };

                if trigger_a || trigger_b {
                    let pair = if trigger_a && !trigger_b {
                        (id_a, id_b)
                    } else if trigger_b && !trigger_a {
                        (id_b, id_a)
                    } else {
                        canonical_pair(id_a, id_b)
                    };
                    new_triggers.insert(pair);
                } else {
                    let pair = canonical_pair(id_a, id_b);
                    new_collisions.insert(pair);
                    contacts.push(ContactManifold {
                        body_a: pair.0,
                        body_b: pair.1,
                        normal: overlap.normal,
                        penetration: overlap.penetration,
                        contact_point: overlap.contact_point,
                    });
                }
            }
        }

        // 3. Solve solid impulses iteratively, then apply positional correction.
        for _ in 0..self.config.solver_iterations {
            for contact in &contacts {
                self.resolve_impulse(contact);
            }
        }
        for contact in &contacts {
            self.resolve_position(contact);
        }

        // 4. Emit collision and trigger lifecycle events.
        let mut collision_events = Vec::new();
        for contact in &contacts {
            let pair = (contact.body_a, contact.body_b);
            let kind = if self.active_collisions.contains(&pair) {
                CollisionEventKind::Stay
            } else {
                CollisionEventKind::Enter
            };
            collision_events.push(CollisionEvent {
                body_a: contact.body_a,
                body_b: contact.body_b,
                kind,
                normal: contact.normal,
                penetration: contact.penetration,
                contact_point: contact.contact_point,
            });
        }
        for &(body_a, body_b) in self.active_collisions.difference(&new_collisions) {
            collision_events.push(CollisionEvent {
                body_a,
                body_b,
                kind: CollisionEventKind::Exit,
                normal: Vec3::ZERO,
                penetration: 0.0,
                contact_point: Vec3::ZERO,
            });
        }

        let mut trigger_events = Vec::new();
        for &(trigger, other) in &new_triggers {
            let kind = if self.active_triggers.contains(&(trigger, other)) {
                CollisionEventKind::Stay
            } else {
                CollisionEventKind::Enter
            };
            trigger_events.push(TriggerEvent {
                trigger,
                other,
                kind,
            });
        }
        for &(trigger, other) in self.active_triggers.difference(&new_triggers) {
            trigger_events.push(TriggerEvent {
                trigger,
                other,
                kind: CollisionEventKind::Exit,
            });
        }

        self.active_collisions = new_collisions;
        self.active_triggers = new_triggers;
        self.step_count += 1;

        (
            StepReport {
                substeps_run: 1,
                contacts,
                collision_events,
                trigger_events,
                active_trigger_pairs: self.active_triggers.len(),
                accumulator_alpha: (self.accumulator / dt).clamp(0.0, 1.0),
            },
            projected,
        )
    }

    fn resolve_impulse(&mut self, contact: &ContactManifold) {
        let Some(a) = self.bodies.get(&contact.body_a) else {
            return;
        };
        let Some(b) = self.bodies.get(&contact.body_b) else {
            return;
        };

        let inv_mass_a = a.inverse_mass();
        let inv_mass_b = b.inverse_mass();
        let inv_mass_sum = inv_mass_a + inv_mass_b;
        if inv_mass_sum <= 0.0 {
            return;
        }

        let vel_a = a.linear_velocity;
        let vel_b = b.linear_velocity;
        let relative_vel = vel_b - vel_a;
        let vel_along_normal = relative_vel.dot(contact.normal);
        if vel_along_normal > 0.0 {
            return;
        }

        let restitution = a.restitution.min(b.restitution);
        let j = -(1.0 + restitution) * vel_along_normal / inv_mass_sum;
        let normal_impulse = contact.normal * j;

        let friction = a.friction.min(b.friction);
        let tangent_raw = relative_vel - contact.normal * vel_along_normal;
        let tangent_len_sq = tangent_raw.length_squared();
        let friction_impulse = if tangent_len_sq > 1e-8 && friction > 0.0 {
            let tangent = tangent_raw / tangent_len_sq.sqrt();
            let jt = -relative_vel.dot(tangent) / inv_mass_sum;
            let max_friction = j * friction;
            tangent * jt.clamp(-max_friction, max_friction)
        } else {
            Vec3::ZERO
        };

        let total_impulse = normal_impulse + friction_impulse;

        if let Some(a_mut) = self.bodies.get_mut(&contact.body_a)
            && inv_mass_a > 0.0
        {
            a_mut.linear_velocity -= total_impulse * inv_mass_a;
        }
        if let Some(b_mut) = self.bodies.get_mut(&contact.body_b)
            && inv_mass_b > 0.0
        {
            b_mut.linear_velocity += total_impulse * inv_mass_b;
        }
    }

    fn resolve_position(&mut self, contact: &ContactManifold) {
        let Some(a) = self.bodies.get(&contact.body_a) else {
            return;
        };
        let Some(b) = self.bodies.get(&contact.body_b) else {
            return;
        };

        let inv_mass_a = a.inverse_mass();
        let inv_mass_b = b.inverse_mass();
        let inv_mass_sum = inv_mass_a + inv_mass_b;
        if inv_mass_sum <= 0.0 {
            return;
        }

        let correction_depth =
            (contact.penetration - self.config.position_correction_slop).max(0.0);
        if correction_depth <= 0.0 {
            return;
        }

        let correction = contact.normal
            * (correction_depth / inv_mass_sum * self.config.position_correction_percent);

        if let Some(a_mut) = self.bodies.get_mut(&contact.body_a)
            && inv_mass_a > 0.0
        {
            a_mut.position -= correction * inv_mass_a;
        }
        if let Some(b_mut) = self.bodies.get_mut(&contact.body_b)
            && inv_mass_b > 0.0
        {
            b_mut.position += correction * inv_mass_b;
        }
    }
}

fn canonical_pair(a: BodyId, b: BodyId) -> (BodyId, BodyId) {
    if a <= b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn layer_matrix_symmetric_toggle_and_bounds() {
        let mut matrix = CollisionLayerMatrix::all_enabled();
        assert!(matrix.can_collide(0, 3));
        assert!(matrix.can_collide(3, 0));

        matrix.set_collision(0, 3, false);
        assert!(!matrix.can_collide(0, 3));
        assert!(!matrix.can_collide(3, 0));

        // Out-of-range layers fail safely.
        matrix.set_collision(0, 40, true);
        assert!(!matrix.can_collide(0, 40));
        assert_eq!(matrix.layer_mask(32), 0);

        // Per-collider mask further restricts collision.
        matrix.set_collision(1, 2, true);
        assert!(!matrix.should_collide(1, 1 << 1, 2, u32::MAX));
        assert!(matrix.should_collide(1, 1 << 2, 2, 1 << 1));
    }

    #[test]
    fn aabb_overlap_picks_minimum_translation_axis() {
        let a = Aabb::from_center_half_extents(Vec3::ZERO, Vec3::splat(1.0));
        let b = Aabb::from_center_half_extents(Vec3::new(0.0, 1.8, 0.0), Vec3::splat(1.0));
        let overlap = a.overlap(&b).expect("boxes should overlap");
        assert!(approx_eq(overlap.normal.y, 1.0, 1e-5));
        assert!(approx_eq(overlap.penetration, 0.2, 1e-5));

        let c = Aabb::from_center_half_extents(Vec3::new(5.0, 0.0, 0.0), Vec3::splat(1.0));
        assert!(a.overlap(&c).is_none());
    }

    #[test]
    fn gravity_accelerates_dynamic_body_deterministically() {
        let mut rt = PhysicsRuntime::new(PhysicsConfig {
            fixed_dt: 1.0 / 60.0,
            gravity: Vec3::new(0.0, -10.0, 0.0),
            ..PhysicsConfig::default()
        });
        let id = rt.add_body(Rigidbody::new_dynamic(
            Vec3::new(0.0, 10.0, 0.0),
            Vec3::splat(0.5),
            2.0,
        ));

        for _ in 0..60 {
            rt.step_fixed();
        }

        let body = rt.get_body(id).unwrap();
        assert!(approx_eq(body.linear_velocity.y, -10.0, 0.05));
        assert!(body.position.y < 10.0);
        assert_eq!(rt.step_count(), 60);
    }

    #[test]
    fn fixed_timestep_update_accumulates_and_interpolates() {
        let mut rt = PhysicsRuntime::new(PhysicsConfig {
            fixed_dt: 0.1,
            max_substeps: 4,
            gravity: Vec3::ZERO,
            ..PhysicsConfig::default()
        });
        let mut body = Rigidbody::new_dynamic(Vec3::ZERO, Vec3::splat(0.5), 1.0);
        body.use_gravity = false;
        body.linear_velocity = Vec3::new(10.0, 0.0, 0.0);
        let id = rt.add_body(body);

        let r1 = rt.update(0.05);
        assert_eq!(r1.substeps_run, 0);
        assert!(approx_eq(r1.accumulator_alpha, 0.5, 1e-4));

        let r2 = rt.update(0.10);
        assert_eq!(r2.substeps_run, 1);
        assert!(approx_eq(r2.accumulator_alpha, 0.5, 1e-4));
        assert!(approx_eq(rt.get_body(id).unwrap().position.x, 1.0, 1e-4));

        // Interpolated position between prev (0.0) and curr (1.0) at alpha 0.5.
        let interp = rt.interpolated_position(id).unwrap();
        assert!(approx_eq(interp.x, 0.5, 1e-4));
    }

    #[test]
    fn elastic_head_on_collision_conserves_momentum() {
        let mut rt = PhysicsRuntime::new(PhysicsConfig {
            fixed_dt: 1.0 / 120.0,
            gravity: Vec3::ZERO,
            ..PhysicsConfig::default()
        });
        let mut a = Rigidbody::new_dynamic(Vec3::new(-0.9, 0.0, 0.0), Vec3::splat(0.5), 1.0);
        a.use_gravity = false;
        a.restitution = 1.0;
        a.friction = 0.0;
        a.linear_velocity = Vec3::new(4.0, 0.0, 0.0);

        let mut b = Rigidbody::new_dynamic(Vec3::new(0.9, 0.0, 0.0), Vec3::splat(0.5), 1.0);
        b.use_gravity = false;
        b.restitution = 1.0;
        b.friction = 0.0;
        b.linear_velocity = Vec3::new(-2.0, 0.0, 0.0);

        let id_a = rt.add_body(a);
        let id_b = rt.add_body(b);

        let p_before = rt.get_body(id_a).unwrap().linear_velocity.x
            + rt.get_body(id_b).unwrap().linear_velocity.x;

        let mut saw_enter = false;
        for _ in 0..30 {
            let report = rt.step_fixed();
            if report
                .collision_events
                .iter()
                .any(|e| e.kind == CollisionEventKind::Enter)
            {
                saw_enter = true;
            }
        }

        let va_after = rt.get_body(id_a).unwrap().linear_velocity.x;
        let vb_after = rt.get_body(id_b).unwrap().linear_velocity.x;
        assert!(saw_enter);
        assert!(approx_eq(va_after + vb_after, p_before, 1e-3));
        assert!(va_after < 0.0 && vb_after > 0.0);
    }

    #[test]
    fn dynamic_body_bounces_and_rests_on_static_floor() {
        let mut rt = PhysicsRuntime::new(PhysicsConfig {
            fixed_dt: 1.0 / 60.0,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            ..PhysicsConfig::default()
        });
        rt.add_body(Rigidbody::new_static(
            Vec3::new(0.0, -0.5, 0.0),
            Vec3::new(10.0, 0.5, 10.0),
        ));
        let mut box_body = Rigidbody::new_dynamic(Vec3::new(0.0, 2.0, 0.0), Vec3::splat(0.5), 1.0);
        box_body.restitution = 0.0;
        let box_id = rt.add_body(box_body);

        for _ in 0..180 {
            rt.step_fixed();
        }

        let settled = rt.get_body(box_id).unwrap();
        assert!(
            settled.position.y >= 0.45 && settled.position.y <= 0.55,
            "expected box center near y=0.5, got {}",
            settled.position.y
        );
    }

    #[test]
    fn trigger_volume_emits_enter_stay_exit_without_impulse() {
        let mut rt = PhysicsRuntime::new(PhysicsConfig {
            fixed_dt: 0.1,
            gravity: Vec3::ZERO,
            ..PhysicsConfig::default()
        });
        let trigger_id = rt.add_body(Rigidbody::new_trigger(Vec3::ZERO, Vec3::splat(1.0)));

        let mut mover = Rigidbody::new_dynamic(Vec3::new(-2.0, 0.0, 0.0), Vec3::splat(0.5), 1.0);
        mover.use_gravity = false;
        mover.linear_velocity = Vec3::new(10.0, 0.0, 0.0);
        let mover_id = rt.add_body(mover);

        // x = -1.0 -> overlaps (enter)
        let r1 = rt.step_fixed();
        assert_eq!(
            r1.trigger_events,
            vec![TriggerEvent {
                trigger: trigger_id,
                other: mover_id,
                kind: CollisionEventKind::Enter,
            }]
        );
        assert!(approx_eq(
            rt.get_body(mover_id).unwrap().linear_velocity.x,
            10.0,
            1e-5
        ));

        // x = 0.0 -> still inside (stay)
        let r2 = rt.step_fixed();
        assert_eq!(r2.trigger_events[0].kind, CollisionEventKind::Stay);

        // Advance out of trigger volume -> exit
        let _ = rt.step_fixed(); // x = 1.0
        let r4 = rt.step_fixed(); // x = 2.0
        assert_eq!(r4.trigger_events[0].kind, CollisionEventKind::Exit);
        assert_eq!(r4.active_trigger_pairs, 0);
    }

    #[test]
    fn collision_layer_matrix_blocks_body_collision() {
        let mut rt = PhysicsRuntime::new(PhysicsConfig {
            fixed_dt: 1.0 / 60.0,
            gravity: Vec3::ZERO,
            ..PhysicsConfig::default()
        });
        rt.layers_mut().set_collision(1, 2, false);

        let mut a = Rigidbody::new_dynamic(Vec3::ZERO, Vec3::splat(0.5), 1.0);
        a.use_gravity = false;
        a.collider.layer = 1;
        a.linear_velocity = Vec3::new(5.0, 0.0, 0.0);

        let mut b = Rigidbody::new_dynamic(Vec3::new(0.8, 0.0, 0.0), Vec3::splat(0.5), 1.0);
        b.use_gravity = false;
        b.collider.layer = 2;

        let id_a = rt.add_body(a);
        let id_b = rt.add_body(b);

        let report = rt.step_fixed();
        assert!(report.contacts.is_empty());
        assert!(report.collision_events.is_empty());
        assert!(approx_eq(
            rt.get_body(id_a).unwrap().linear_velocity.x,
            5.0,
            1e-5
        ));
        assert!(approx_eq(
            rt.get_body(id_b).unwrap().linear_velocity.x,
            0.0,
            1e-5
        ));
    }

    #[test]
    fn remove_body_cleans_up_active_pairs_and_query_filters_layers() {
        let mut rt = PhysicsRuntime::default();
        let trigger_id = rt.add_body(Rigidbody::new_trigger(Vec3::ZERO, Vec3::splat(1.0)));
        let mut b = Rigidbody::new_dynamic(Vec3::ZERO, Vec3::splat(0.5), 1.0);
        b.collider.layer = 2;
        let mover_id = rt.add_body(b);

        let _ = rt.step_fixed();
        assert_eq!(
            rt.query_aabb(
                &Aabb::from_center_half_extents(Vec3::ZERO, Vec3::splat(2.0)),
                1 << 2
            ),
            vec![mover_id]
        );
        assert!(rt.remove_body(mover_id).is_some());
        assert_eq!(rt.body_count(), 1);
        assert!(rt.get_body(trigger_id).is_some());
        assert_eq!(rt.step_fixed().active_trigger_pairs, 0);
    }

    #[test]
    fn serde_round_trip_preserves_runtime_state() {
        let mut rt = PhysicsRuntime::default();
        rt.layers_mut().set_collision(0, 4, false);
        let id = rt.add_body(Rigidbody::new_dynamic(
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::splat(0.5),
            2.5,
        ));
        rt.apply_impulse(id, Vec3::new(5.0, 0.0, 0.0));
        rt.step_fixed();

        let json = serde_json::to_string(&rt).expect("serialize runtime");
        let restored: PhysicsRuntime = serde_json::from_str(&json).expect("deserialize runtime");

        assert_eq!(restored.body_count(), 1);
        assert_eq!(restored.step_count(), 1);
        assert!(!restored.layers().can_collide(0, 4));
        assert!(approx_eq(
            restored.get_body(id).unwrap().linear_velocity.x,
            2.0,
            1e-5
        ));
    }
}
