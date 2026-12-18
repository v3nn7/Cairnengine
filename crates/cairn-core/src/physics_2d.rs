//! Lightweight 2D rigidbody/AABB physics world (`PhysicsWorld2D`).

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Axis-aligned bounding box in 2D space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Aabb2D {
    pub min: Vec2,
    pub max: Vec2,
}

impl Aabb2D {
    /// Creates a normalized AABB ensuring `min <= max` on both axes.
    pub fn new(a: Vec2, b: Vec2) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Creates an AABB centered at `center` with non-negative `half_extents`.
    pub fn from_center_half_extents(center: Vec2, half_extents: Vec2) -> Self {
        let he = half_extents.abs();
        Self {
            min: center - he,
            max: center + he,
        }
    }

    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    pub fn half_extents(&self) -> Vec2 {
        (self.max - self.min) * 0.5
    }

    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    pub fn contains_point(&self, point: Vec2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    /// Returns `true` if `self` and `other` have positive overlap on both axes.
    pub fn intersects(&self, other: &Aabb2D) -> bool {
        self.min.x < other.max.x
            && self.max.x > other.min.x
            && self.min.y < other.max.y
            && self.max.y > other.min.y
    }

    /// Computes the smallest enclosing AABB containing both `self` and `other`.
    pub fn union(&self, other: &Aabb2D) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    /// If overlapping, returns `(normal, penetration)` where `normal` points from `self` toward `other`.
    pub fn overlap_normal_depth(&self, other: &Aabb2D) -> Option<(Vec2, f32)> {
        let delta = other.center() - self.center();
        let combined = self.half_extents() + other.half_extents();
        let overlap_x = combined.x - delta.x.abs();
        if overlap_x <= 0.0 {
            return None;
        }
        let overlap_y = combined.y - delta.y.abs();
        if overlap_y <= 0.0 {
            return None;
        }

        if overlap_x < overlap_y {
            let nx = if delta.x < 0.0 { -1.0 } else { 1.0 };
            Some((Vec2::new(nx, 0.0), overlap_x))
        } else {
            let ny = if delta.y < 0.0 { -1.0 } else { 1.0 };
            Some((Vec2::new(0.0, ny), overlap_y))
        }
    }

    /// Computes the center of the overlapping region if `self` and `other` intersect.
    pub fn overlap_center(&self, other: &Aabb2D) -> Option<Vec2> {
        let min = self.min.max(other.min);
        let max = self.max.min(other.max);
        if min.x < max.x && min.y < max.y {
            Some((min + max) * 0.5)
        } else {
            None
        }
    }
}

/// Contact manifold produced by an overlapping pair of `Body2D` AABBs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Contact2D {
    pub body_a: u64,
    pub body_b: u64,
    /// Unit normal pointing from `body_a` toward `body_b`.
    pub normal: Vec2,
    /// Positive overlap depth along `normal`.
    pub penetration: f32,
    /// Approximate world-space contact point.
    pub point: Vec2,
}

/// A 2D rigidbody with an axis-aligned box collider.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Body2D {
    pub id: u64,
    pub position: Vec2,
    pub velocity: Vec2,
    pub half_extents: Vec2,
    pub mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub drag: f32,
    pub use_gravity: bool,
    pub is_static: bool,
    pub is_trigger: bool,
}

impl Default for Body2D {
    fn default() -> Self {
        Self {
            id: 0,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            half_extents: Vec2::splat(0.5),
            mass: 1.0,
            restitution: 0.0,
            friction: 0.2,
            drag: 0.0,
            use_gravity: true,
            is_static: false,
            is_trigger: false,
        }
    }
}

impl Body2D {
    pub fn dynamic(id: u64, position: Vec2, half_extents: Vec2, mass: f32) -> Self {
        Self {
            id,
            position,
            half_extents: half_extents.abs(),
            mass: mass.max(0.0),
            ..Self::default()
        }
    }

    pub fn static_box(id: u64, position: Vec2, half_extents: Vec2) -> Self {
        Self {
            id,
            position,
            half_extents: half_extents.abs(),
            mass: 0.0,
            use_gravity: false,
            is_static: true,
            ..Self::default()
        }
    }

    pub fn inv_mass(&self) -> f32 {
        if self.is_static || self.mass <= 0.0 {
            0.0
        } else {
            1.0 / self.mass
        }
    }

    pub fn aabb(&self) -> Aabb2D {
        Aabb2D::from_center_half_extents(self.position, self.half_extents)
    }

    pub fn apply_impulse(&mut self, impulse: Vec2) {
        let inv_m = self.inv_mass();
        if inv_m > 0.0 {
            self.velocity += impulse * inv_m;
        }
    }

    pub fn apply_force(&mut self, force: Vec2, dt: f32) {
        let inv_m = self.inv_mass();
        if inv_m > 0.0 && dt > 0.0 {
            self.velocity += force * inv_m * dt;
        }
    }
}

/// Lightweight 2D physics simulation world with gravity, velocity integration,
/// and iterative AABB overlap separation and impulse resolution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsWorld2D {
    pub gravity: Vec2,
    pub solver_iterations: usize,
    pub bodies: Vec<Body2D>,
    next_id: u64,
}

impl Default for PhysicsWorld2D {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsWorld2D {
    pub fn new() -> Self {
        Self {
            gravity: Vec2::new(0.0, -9.81),
            solver_iterations: 4,
            bodies: Vec::new(),
            next_id: 1,
        }
    }

    pub fn with_gravity(gravity: Vec2) -> Self {
        Self {
            gravity,
            ..Self::new()
        }
    }

    /// Inserts a body into the world and returns its ID.
    /// Advances the internal ID generator past `body.id` to avoid future collisions.
    pub fn add_body(&mut self, body: Body2D) -> u64 {
        let id = body.id;
        if id >= self.next_id {
            self.next_id = id + 1;
        }
        self.bodies.push(body);
        id
    }

    pub fn spawn_dynamic(&mut self, position: Vec2, half_extents: Vec2, mass: f32) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.bodies
            .push(Body2D::dynamic(id, position, half_extents, mass));
        id
    }

    pub fn spawn_static(&mut self, position: Vec2, half_extents: Vec2) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.bodies
            .push(Body2D::static_box(id, position, half_extents));
        id
    }

    pub fn remove_body(&mut self, id: u64) -> Option<Body2D> {
        let idx = self.bodies.iter().position(|b| b.id == id)?;
        Some(self.bodies.swap_remove(idx))
    }

    pub fn body(&self, id: u64) -> Option<&Body2D> {
        self.bodies.iter().find(|b| b.id == id)
    }

    pub fn body_mut(&mut self, id: u64) -> Option<&mut Body2D> {
        self.bodies.iter_mut().find(|b| b.id == id)
    }

    pub fn clear(&mut self) {
        self.bodies.clear();
        self.next_id = 1;
    }

    /// Detects all currently overlapping body pairs.
    pub fn detect_contacts(&self) -> Vec<Contact2D> {
        let mut contacts = Vec::new();
        let len = self.bodies.len();
        for i in 0..len {
            let a = &self.bodies[i];
            let aabb_a = a.aabb();
            for j in (i + 1)..len {
                let b = &self.bodies[j];
                if a.is_static && b.is_static {
                    continue;
                }
                let aabb_b = b.aabb();
                if let Some((normal, penetration)) = aabb_a.overlap_normal_depth(&aabb_b) {
                    let point = aabb_a
                        .overlap_center(&aabb_b)
                        .unwrap_or_else(|| (a.position + b.position) * 0.5);
                    contacts.push(Contact2D {
                        body_a: a.id,
                        body_b: b.id,
                        normal,
                        penetration,
                        point,
                    });
                }
            }
        }
        contacts
    }

    /// Advances the simulation by `dt` seconds (clamped to `[0.0, 0.1]`) and returns
    /// the contacts detected after integration.
    pub fn step(&mut self, dt: f32) -> Vec<Contact2D> {
        let dt = dt.clamp(0.0, 0.1);
        if dt <= 0.0 {
            return Vec::new();
        }

        // Integrate acceleration, linear drag, and positions.
        for body in &mut self.bodies {
            if body.is_static {
                continue;
            }
            if body.use_gravity {
                body.velocity += self.gravity * dt;
            }
            let drag_factor = (1.0 - body.drag.max(0.0) * dt).clamp(0.0, 1.0);
            body.velocity *= drag_factor;
            body.position += body.velocity * dt;
        }

        let contacts = self.detect_contacts();
        if contacts.is_empty() {
            return contacts;
        }

        let iterations = self.solver_iterations.max(1);
        let len = self.bodies.len();
        for _ in 0..iterations {
            for i in 0..len {
                for j in (i + 1)..len {
                    self.resolve_pair(i, j);
                }
            }
        }

        contacts
    }

    fn resolve_pair(&mut self, i: usize, j: usize) {
        let (a, b) = if i < j {
            let (left, right) = self.bodies.split_at_mut(j);
            (&mut left[i], &mut right[0])
        } else {
            return;
        };

        if a.is_trigger || b.is_trigger {
            return;
        }

        let inv_mass_a = a.inv_mass();
        let inv_mass_b = b.inv_mass();
        let inv_mass_sum = inv_mass_a + inv_mass_b;
        if inv_mass_sum <= 0.0 {
            return;
        }

        let Some((normal, penetration)) = a.aabb().overlap_normal_depth(&b.aabb()) else {
            return;
        };

        // Positional separation proportional to inverse mass.
        let correction = (penetration / inv_mass_sum) * normal;
        a.position -= correction * inv_mass_a;
        b.position += correction * inv_mass_b;

        // Relative velocity along the contact normal.
        let rv = b.velocity - a.velocity;
        let vel_along_normal = rv.dot(normal);
        if vel_along_normal >= 0.0 {
            return;
        }

        let restitution = a.restitution.min(b.restitution).clamp(0.0, 1.0);
        let j_normal = -(1.0 + restitution) * vel_along_normal / inv_mass_sum;
        let normal_impulse = j_normal * normal;
        a.velocity -= normal_impulse * inv_mass_a;
        b.velocity += normal_impulse * inv_mass_b;

        // Coulomb friction along the tangent axis.
        let rv_after = b.velocity - a.velocity;
        let tangent_raw = rv_after - rv_after.dot(normal) * normal;
        if tangent_raw.length_squared() > 1e-8 {
            let tangent = tangent_raw.normalize();
            let jt_unclamped = -rv_after.dot(tangent) / inv_mass_sum;
            let mu = (a.friction.max(0.0) * b.friction.max(0.0))
                .sqrt()
                .clamp(0.0, 1.0);
            let max_friction = j_normal * mu;
            let jt = jt_unclamped.clamp(-max_friction, max_friction);
            let friction_impulse = jt * tangent;
            a.velocity -= friction_impulse * inv_mass_a;
            b.velocity += friction_impulse * inv_mass_b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aabb_overlap_and_normal() {
        let a = Aabb2D::from_center_half_extents(Vec2::new(0.0, 0.0), Vec2::splat(1.0));
        let b = Aabb2D::from_center_half_extents(Vec2::new(1.5, 0.0), Vec2::splat(1.0));
        assert!(a.intersects(&b));
        let (normal, depth) = a.overlap_normal_depth(&b).unwrap();
        assert!((normal - Vec2::X).length() < 1e-5);
        assert!((depth - 0.5).abs() < 1e-5);

        let c = Aabb2D::from_center_half_extents(Vec2::new(3.0, 0.0), Vec2::splat(1.0));
        assert!(!a.intersects(&c));
        assert!(a.overlap_normal_depth(&c).is_none());
    }

    #[test]
    fn dynamic_body_lands_on_static_floor() {
        let mut world = PhysicsWorld2D::new();
        world.spawn_static(Vec2::new(0.0, -0.5), Vec2::new(10.0, 0.5));
        let box_id = world.spawn_dynamic(Vec2::new(0.0, 3.0), Vec2::splat(0.5), 1.0);

        for _ in 0..180 {
            world.step(1.0 / 60.0);
        }

        let b = world.body(box_id).unwrap();
        assert!((b.position.y - 0.5).abs() < 1e-3, "pos.y={}", b.position.y);
        assert!(b.velocity.y.abs() < 1e-3, "vel.y={}", b.velocity.y);
    }

    #[test]
    fn elastic_bounce_reverses_velocity() {
        let mut world = PhysicsWorld2D::with_gravity(Vec2::ZERO);
        let floor_id = world.spawn_static(Vec2::new(0.0, -0.5), Vec2::new(5.0, 0.5));
        world.body_mut(floor_id).unwrap().restitution = 1.0;

        let ball_id = world.spawn_dynamic(Vec2::new(0.0, 0.55), Vec2::splat(0.5), 1.0);
        let ball = world.body_mut(ball_id).unwrap();
        ball.velocity = Vec2::new(0.0, -4.0);
        ball.restitution = 1.0;
        ball.friction = 0.0;

        let contacts = world.step(1.0 / 60.0);
        assert_eq!(contacts.len(), 1);
        let ball = world.body(ball_id).unwrap();
        assert!(ball.position.y >= 0.5 - 1e-4);
        assert!(
            (ball.velocity.y - 4.0).abs() < 1e-3,
            "vel.y={}",
            ball.velocity.y
        );
    }

    #[test]
    fn head_on_dynamic_collision_conserves_momentum() {
        let mut world = PhysicsWorld2D::with_gravity(Vec2::ZERO);
        let a_id = world.spawn_dynamic(Vec2::new(-0.6, 0.0), Vec2::splat(0.5), 2.0);
        let b_id = world.spawn_dynamic(Vec2::new(0.6, 0.0), Vec2::splat(0.5), 1.0);

        {
            let a = world.body_mut(a_id).unwrap();
            a.velocity = Vec2::new(3.0, 0.0);
            a.restitution = 1.0;
            a.friction = 0.0;
        }
        {
            let b = world.body_mut(b_id).unwrap();
            b.velocity = Vec2::new(-1.0, 0.0);
            b.restitution = 1.0;
            b.friction = 0.0;
        }

        let initial_p = 2.0 * 3.0 + 1.0 * (-1.0);
        for _ in 0..20 {
            world.step(1.0 / 60.0);
        }

        let a = world.body(a_id).unwrap();
        let b = world.body(b_id).unwrap();
        let final_p = a.mass * a.velocity.x + b.mass * b.velocity.x;
        assert!((final_p - initial_p).abs() < 1e-3);
        assert!(!a.aabb().intersects(&b.aabb()));
        assert!(b.velocity.x > a.velocity.x);
    }

    #[test]
    fn trigger_reports_contact_without_separating() {
        let mut world = PhysicsWorld2D::with_gravity(Vec2::ZERO);
        let trigger_id = world.spawn_static(Vec2::ZERO, Vec2::splat(1.0));
        world.body_mut(trigger_id).unwrap().is_trigger = true;

        let mover_id = world.spawn_dynamic(Vec2::new(-0.5, 0.0), Vec2::splat(0.5), 1.0);
        world.body_mut(mover_id).unwrap().velocity = Vec2::new(1.0, 0.0);

        let contacts = world.step(0.1);
        assert_eq!(contacts.len(), 1);
        let mover = world.body(mover_id).unwrap();
        assert!((mover.position.x - (-0.4)).abs() < 1e-5);
        assert!((mover.velocity.x - 1.0).abs() < 1e-5);
    }

    #[test]
    fn tangential_friction_slows_sliding_body() {
        let mut world = PhysicsWorld2D::new();
        let floor_id = world.spawn_static(Vec2::new(0.0, -0.5), Vec2::new(20.0, 0.5));
        world.body_mut(floor_id).unwrap().friction = 0.8;

        let id = world.spawn_dynamic(Vec2::new(0.0, 0.5), Vec2::splat(0.5), 1.0);
        let body = world.body_mut(id).unwrap();
        body.velocity = Vec2::new(5.0, 0.0);
        body.friction = 0.8;

        for _ in 0..60 {
            world.step(1.0 / 60.0);
        }

        let body = world.body(id).unwrap();
        assert!(body.velocity.x < 1.0, "vel.x={}", body.velocity.x);
        assert!(body.velocity.x >= 0.0);
    }
}
