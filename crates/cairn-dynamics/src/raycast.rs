//! Analytical ray-primitive intersection helpers.
//!
//! Provides slab ray-AABB, quadratic ray-sphere, ray-plane, Möller–Trumbore
//! ray-triangle, and exact interval-union ray-capsule intersection routines.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Default numerical tolerance for parallel-ray and degeneracy checks.
pub const RAY_EPSILON: f32 = 1e-6;

/// A 3D ray defined by an origin and direction vector.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl Ray {
    /// Creates a ray, normalizing `dir` (or leaving it zero if degenerate).
    pub fn new(origin: Vec3, dir: Vec3) -> Self {
        Self {
            origin,
            dir: dir.normalize_or_zero(),
        }
    }

    /// Creates a ray without normalizing `dir`.
    pub fn new_raw(origin: Vec3, dir: Vec3) -> Self {
        Self { origin, dir }
    }

    /// Creates a normalized ray starting at `start` pointing toward `end`.
    pub fn from_points(start: Vec3, end: Vec3) -> Self {
        Self::new(start, end - start)
    }

    /// Evaluates the point along the ray at parameter `t`.
    pub fn at(self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }
}

/// Closest intersection result for standard ray-primitive queries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RayHit {
    /// Distance parameter along the ray (`ray.origin + ray.dir * t`).
    pub t: f32,
    /// World-space intersection point.
    pub point: Vec3,
    /// Unit surface normal at the intersection point.
    pub normal: Vec3,
}

/// Intersection result for Möller–Trumbore ray-triangle queries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TriangleHit {
    /// Distance parameter along the ray (`ray.origin + ray.dir * t`).
    pub t: f32,
    /// World-space intersection point.
    pub point: Vec3,
    /// Unit triangle normal at the intersection point.
    pub normal: Vec3,
    /// Barycentric coordinate associated with vertex `v1`.
    pub u: f32,
    /// Barycentric coordinate associated with vertex `v2`.
    pub v: f32,
}

impl TriangleHit {
    /// Returns full barycentric weights `(w, u, v)` for `(v0, v1, v2)`.
    pub fn barycentric(self) -> Vec3 {
        Vec3::new(1.0 - self.u - self.v, self.u, self.v)
    }
}

/// Axis-aligned bounding box defined by minimum and maximum corners.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    /// Creates an AABB, canonicalizing `min <= max` per component.
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self {
            min: min.min(max),
            max: min.max(max),
        }
    }

    /// Creates an AABB from a center point and half-extents.
    pub fn from_center_half_extents(center: Vec3, half_extents: Vec3) -> Self {
        let he = half_extents.abs();
        Self {
            min: center - he,
            max: center + he,
        }
    }

    /// Returns the center point of the AABB.
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the side lengths of the AABB.
    pub fn size(self) -> Vec3 {
        self.max - self.min
    }

    /// Returns `true` if `point` lies inside or on the boundary of the AABB.
    pub fn contains_point(self, point: Vec3) -> bool {
        let min_v = self.min.min(self.max);
        let max_v = self.min.max(self.max);
        point.x >= min_v.x
            && point.x <= max_v.x
            && point.y >= min_v.y
            && point.y <= max_v.y
            && point.z >= min_v.z
            && point.z <= max_v.z
    }
}

/// Sphere defined by a center point and non-negative radius.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
}

impl Sphere {
    /// Creates a sphere, clamping negative radii to `0.0`.
    pub fn new(center: Vec3, radius: f32) -> Self {
        Self {
            center,
            radius: radius.max(0.0),
        }
    }
}

/// Infinite plane satisfying `normal.dot(p) == distance`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Plane {
    pub normal: Vec3,
    pub distance: f32,
}

impl Plane {
    /// Creates a plane with a normalized `normal`.
    pub fn new(normal: Vec3, distance: f32) -> Self {
        Self {
            normal: normal.normalize_or_zero(),
            distance,
        }
    }

    /// Creates a plane passing through `point` with the given `normal`.
    pub fn from_point_normal(point: Vec3, normal: Vec3) -> Self {
        let n = normal.normalize_or_zero();
        Self {
            normal: n,
            distance: n.dot(point),
        }
    }

    /// Returns the signed distance from `point` to the plane.
    pub fn signed_distance(self, point: Vec3) -> f32 {
        self.normal.dot(point) - self.distance
    }
}

/// Capsule defined by a line segment `[start, end]` and non-negative radius.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Capsule {
    pub start: Vec3,
    pub end: Vec3,
    pub radius: f32,
}

impl Capsule {
    /// Creates a capsule, clamping negative radii to `0.0`.
    pub fn new(start: Vec3, end: Vec3, radius: f32) -> Self {
        Self {
            start,
            end,
            radius: radius.max(0.0),
        }
    }
}

/// Intersects a ray with an AABB using the slab method.
///
/// Handles rays parallel to one or more axes without producing `NaN`.
/// If the ray originates inside the AABB, returns the exit intersection with its
/// outward face normal.
pub fn ray_aabb(ray: Ray, aabb: Aabb) -> Option<RayHit> {
    let min_v = aabb.min.min(aabb.max);
    let max_v = aabb.min.max(aabb.max);

    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;
    let mut enter_axis: usize = 0;
    let mut enter_sign: f32 = -1.0;
    let mut exit_axis: usize = 0;
    let mut exit_sign: f32 = 1.0;

    let origins = [ray.origin.x, ray.origin.y, ray.origin.z];
    let dirs = [ray.dir.x, ray.dir.y, ray.dir.z];
    let mins = [min_v.x, min_v.y, min_v.z];
    let maxs = [max_v.x, max_v.y, max_v.z];

    for axis in 0..3 {
        let o = origins[axis];
        let d = dirs[axis];
        let bmin = mins[axis];
        let bmax = maxs[axis];

        if d.abs() <= RAY_EPSILON {
            if o < bmin || o > bmax {
                return None;
            }
            continue;
        }

        let inv_d = 1.0 / d;
        let mut t1 = (bmin - o) * inv_d;
        let mut t2 = (bmax - o) * inv_d;
        let mut s1 = -1.0_f32;
        let mut s2 = 1.0_f32;

        if t1 > t2 {
            core::mem::swap(&mut t1, &mut t2);
            core::mem::swap(&mut s1, &mut s2);
        }

        if t1 > t_min {
            t_min = t1;
            enter_axis = axis;
            enter_sign = s1;
        }
        if t2 < t_max {
            t_max = t2;
            exit_axis = axis;
            exit_sign = s2;
        }

        if t_min > t_max {
            return None;
        }
    }

    if t_max < 0.0 || (!t_min.is_finite() && !t_max.is_finite()) {
        return None;
    }

    let (t, axis, sign) = if t_min >= 0.0 {
        (t_min, enter_axis, enter_sign)
    } else {
        (t_max, exit_axis, exit_sign)
    };

    if !t.is_finite() {
        return None;
    }

    let mut normal = Vec3::ZERO;
    normal[axis] = sign;

    Some(RayHit {
        t,
        point: ray.at(t),
        normal,
    })
}

/// Convenience wrapper returning only the hit distance `t` for a ray-AABB test.
pub fn ray_aabb_distance(ray: Ray, aabb: Aabb) -> Option<f32> {
    ray_aabb(ray, aabb).map(|hit| hit.t)
}

/// Returns the entry and exit parameters `(t0, t1)` of a ray-sphere intersection.
fn sphere_interval(ray: Ray, center: Vec3, radius: f32) -> Option<(f32, f32)> {
    let r = radius.max(0.0);
    let a = ray.dir.dot(ray.dir);
    if a <= RAY_EPSILON * RAY_EPSILON {
        return None;
    }

    let oc = ray.origin - center;
    let half_b = oc.dot(ray.dir);
    let c = oc.dot(oc) - r * r;
    let discriminant = half_b * half_b - a * c;
    if discriminant < 0.0 {
        return None;
    }

    let sqrt_d = discriminant.sqrt();
    let t0 = (-half_b - sqrt_d) / a;
    let t1 = (-half_b + sqrt_d) / a;
    Some((t0, t1))
}

fn sphere_normal(point: Vec3, center: Vec3, radius: f32, ray_dir: Vec3) -> Vec3 {
    if radius > RAY_EPSILON {
        (point - center) / radius
    } else {
        (-ray_dir).normalize_or_zero()
    }
}

/// Intersects a ray with a sphere analytically.
///
/// Works with both unit and non-unit ray directions. If the ray originates
/// inside the sphere, returns the exit intersection with its outward normal.
pub fn ray_sphere(ray: Ray, sphere: Sphere) -> Option<RayHit> {
    let (t0, t1) = sphere_interval(ray, sphere.center, sphere.radius)?;
    if t1 < 0.0 {
        return None;
    }

    let t = if t0 >= 0.0 { t0 } else { t1 };
    let point = ray.at(t);
    let normal = sphere_normal(point, sphere.center, sphere.radius, ray.dir);

    Some(RayHit { t, point, normal })
}

/// Intersects a ray with an infinite double-sided plane.
///
/// Returns `None` if the ray is parallel to the plane, the plane normal is
/// degenerate, or the intersection lies behind the ray origin (`t < 0`). The
/// returned normal is oriented to face against the ray direction.
pub fn ray_plane(ray: Ray, plane: Plane) -> Option<RayHit> {
    if plane.normal.length_squared() <= RAY_EPSILON * RAY_EPSILON {
        return None;
    }

    let denom = plane.normal.dot(ray.dir);
    if denom.abs() <= RAY_EPSILON {
        return None;
    }

    let t = (plane.distance - plane.normal.dot(ray.origin)) / denom;
    if t < 0.0 {
        return None;
    }

    let normal = if denom < 0.0 {
        plane.normal
    } else {
        -plane.normal
    };

    Some(RayHit {
        t,
        point: ray.at(t),
        normal,
    })
}

/// Intersects a ray with a triangle using the Möller–Trumbore algorithm.
///
/// Counter-clockwise winding `(v0, v1, v2)` defines the front face. When
/// `backface_cull` is `false`, back-facing hits are accepted with a flipped
/// normal facing against the incoming ray.
pub fn ray_triangle(
    ray: Ray,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
    backface_cull: bool,
) -> Option<TriangleHit> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let pvec = ray.dir.cross(e2);
    let det = e1.dot(pvec);

    if backface_cull {
        if det <= RAY_EPSILON {
            return None;
        }
    } else if det.abs() <= RAY_EPSILON {
        return None;
    }

    let inv_det = 1.0 / det;
    let tvec = ray.origin - v0;
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }

    let qvec = tvec.cross(e1);
    let v = ray.dir.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }

    let t = e2.dot(qvec) * inv_det;
    if t < 0.0 {
        return None;
    }

    let raw_normal = e1.cross(e2).normalize_or_zero();
    if raw_normal == Vec3::ZERO {
        return None;
    }

    let normal = if !backface_cull && det < 0.0 {
        -raw_normal
    } else {
        raw_normal
    };

    Some(TriangleHit {
        t,
        point: ray.at(t),
        normal,
        u,
        v,
    })
}

/// Intersects a ray with a capsule by taking the convex union of its cylinder
/// body and endpoint spheres.
///
/// Correctly handles rays starting inside the capsule (returning the farthest
/// exit point along the ray with its outward normal) as well as degenerate
/// zero-length capsules (falling back to a sphere test).
pub fn ray_capsule(ray: Ray, capsule: Capsule) -> Option<RayHit> {
    let ab = capsule.end - capsule.start;
    let ab_len_sq = ab.length_squared();
    let r = capsule.radius.max(0.0);

    if ab_len_sq <= RAY_EPSILON * RAY_EPSILON {
        return ray_sphere(ray, Sphere::new(capsule.start, r));
    }

    let mut min_hit: Option<(f32, Vec3)> = None;
    let mut max_hit: Option<(f32, Vec3)> = None;

    let mut record = |t: f32, normal: Vec3| {
        if min_hit.is_none_or(|(best_t, _)| t < best_t) {
            min_hit = Some((t, normal));
        }
        if max_hit.is_none_or(|(best_t, _)| t > best_t) {
            max_hit = Some((t, normal));
        }
    };

    // Endpoint spheres.
    for center in [capsule.start, capsule.end] {
        if let Some((t0, t1)) = sphere_interval(ray, center, r) {
            record(t0, sphere_normal(ray.at(t0), center, r, ray.dir));
            record(t1, sphere_normal(ray.at(t1), center, r, ray.dir));
        }
    }

    // Finite cylinder side wall between `start` and `end`.
    let ab_len = ab_len_sq.sqrt();
    let axis = ab / ab_len;
    let ao = ray.origin - capsule.start;
    let d_dot_a = ray.dir.dot(axis);
    let ao_dot_a = ao.dot(axis);

    let d_perp = ray.dir - axis * d_dot_a;
    let ao_perp = ao - axis * ao_dot_a;

    let qa = d_perp.dot(d_perp);
    if qa > RAY_EPSILON * RAY_EPSILON {
        let qhb = ao_perp.dot(d_perp);
        let qc = ao_perp.dot(ao_perp) - r * r;
        let disc = qhb * qhb - qa * qc;
        if disc >= 0.0 {
            let sqrt_d = disc.sqrt();
            let t0 = (-qhb - sqrt_d) / qa;
            let t1 = (-qhb + sqrt_d) / qa;
            for t in [t0, t1] {
                let h = ao_dot_a + t * d_dot_a;
                if (0.0..=ab_len).contains(&h) {
                    let point = ray.at(t);
                    let spine = capsule.start + axis * h;
                    let normal = sphere_normal(point, spine, r, ray.dir);
                    record(t, normal);
                }
            }
        }
    }

    let (t_min, n_min) = min_hit?;
    let (t_max, n_max) = max_hit?;

    if t_max < 0.0 {
        return None;
    }

    let (t, normal) = if t_min >= 0.0 {
        (t_min, n_min)
    } else {
        (t_max, n_max)
    };

    Some(RayHit {
        t,
        point: ray.at(t),
        normal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn assert_vec3_approx(actual: Vec3, expected: Vec3) {
        assert!(
            (actual - expected).length() <= EPS,
            "expected {expected:?}, got {actual:?}"
        );
    }

    fn assert_f32_approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= EPS,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn aabb_hit_front_and_back_faces() {
        let box_ = Aabb::from_center_half_extents(Vec3::ZERO, Vec3::ONE);

        let hit = ray_aabb(Ray::new(Vec3::new(-5.0, 0.0, 0.0), Vec3::X), box_).unwrap();
        assert_f32_approx(hit.t, 4.0);
        assert_vec3_approx(hit.point, Vec3::new(-1.0, 0.0, 0.0));
        assert_vec3_approx(hit.normal, -Vec3::X);

        let hit_pos = ray_aabb(Ray::new(Vec3::new(4.0, 0.5, -0.5), -Vec3::X), box_).unwrap();
        assert_f32_approx(hit_pos.t, 3.0);
        assert_vec3_approx(hit_pos.point, Vec3::new(1.0, 0.5, -0.5));
        assert_vec3_approx(hit_pos.normal, Vec3::X);

        assert_f32_approx(
            ray_aabb_distance(Ray::new(Vec3::new(-5.0, 0.0, 0.0), Vec3::X), box_).unwrap(),
            4.0,
        );
    }

    #[test]
    fn aabb_origin_inside_returns_exit() {
        let box_ = Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0));
        let hit = ray_aabb(Ray::new(Vec3::ZERO, Vec3::Y), box_).unwrap();
        assert_f32_approx(hit.t, 1.0);
        assert_vec3_approx(hit.point, Vec3::Y);
        assert_vec3_approx(hit.normal, Vec3::Y);
    }

    #[test]
    fn aabb_parallel_miss_behind_and_zero_dir() {
        let box_ = Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0));
        // Parallel outside.
        assert!(ray_aabb(Ray::new(Vec3::new(0.0, 2.0, 0.0), Vec3::X), box_).is_none());
        // Entirely behind ray.
        assert!(ray_aabb(Ray::new(Vec3::new(5.0, 0.0, 0.0), Vec3::X), box_).is_none());
        // Zero direction inside and outside.
        assert!(ray_aabb(Ray::new_raw(Vec3::ZERO, Vec3::ZERO), box_).is_none());
        assert!(ray_aabb(Ray::new_raw(Vec3::splat(5.0), Vec3::ZERO), box_).is_none());
    }

    #[test]
    fn aabb_canonicalizes_swapped_bounds() {
        let box_ = Aabb::new(Vec3::splat(2.0), Vec3::splat(-2.0));
        assert_vec3_approx(box_.min, Vec3::splat(-2.0));
        assert_vec3_approx(box_.max, Vec3::splat(2.0));
        assert!(box_.contains_point(Vec3::ZERO));
        assert!(!box_.contains_point(Vec3::new(3.0, 0.0, 0.0)));
    }

    #[test]
    fn sphere_hit_tangent_inside_and_miss() {
        let sphere = Sphere::new(Vec3::new(0.0, 0.0, 5.0), 2.0);

        let hit = ray_sphere(Ray::new(Vec3::ZERO, Vec3::Z), sphere).unwrap();
        assert_f32_approx(hit.t, 3.0);
        assert_vec3_approx(hit.point, Vec3::new(0.0, 0.0, 3.0));
        assert_vec3_approx(hit.normal, -Vec3::Z);

        // Tangent hit.
        let tangent = ray_sphere(Ray::new(Vec3::new(2.0, 0.0, 0.0), Vec3::Z), sphere).unwrap();
        assert_f32_approx(tangent.t, 5.0);
        assert_vec3_approx(tangent.normal, Vec3::X);

        // Origin inside sphere returns exit.
        let inside = ray_sphere(Ray::new(Vec3::new(0.0, 0.0, 5.0), Vec3::Y), sphere).unwrap();
        assert_f32_approx(inside.t, 2.0);
        assert_vec3_approx(inside.point, Vec3::new(0.0, 2.0, 5.0));
        assert_vec3_approx(inside.normal, Vec3::Y);

        // Non-unit ray direction scales t accordingly.
        let scaled =
            ray_sphere(Ray::new_raw(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0)), sphere).unwrap();
        assert_f32_approx(scaled.t, 1.5);
        assert_vec3_approx(scaled.point, Vec3::new(0.0, 0.0, 3.0));

        // Miss and behind.
        assert!(ray_sphere(Ray::new(Vec3::new(3.0, 0.0, 0.0), Vec3::Z), sphere).is_none());
        assert!(ray_sphere(Ray::new(Vec3::ZERO, -Vec3::Z), sphere).is_none());
        assert!(ray_sphere(Ray::new_raw(Vec3::ZERO, Vec3::ZERO), sphere).is_none());
    }

    #[test]
    fn plane_hit_parallel_behind_and_double_sided() {
        let plane = Plane::from_point_normal(Vec3::new(0.0, 3.0, 0.0), Vec3::Y);
        assert_f32_approx(plane.signed_distance(Vec3::new(10.0, 5.0, -4.0)), 2.0);

        let hit_top = ray_plane(Ray::new(Vec3::new(1.0, 7.0, 2.0), -Vec3::Y), plane).unwrap();
        assert_f32_approx(hit_top.t, 4.0);
        assert_vec3_approx(hit_top.point, Vec3::new(1.0, 3.0, 2.0));
        assert_vec3_approx(hit_top.normal, Vec3::Y);

        let hit_bottom = ray_plane(Ray::new(Vec3::ZERO, Vec3::Y), plane).unwrap();
        assert_f32_approx(hit_bottom.t, 3.0);
        assert_vec3_approx(hit_bottom.normal, -Vec3::Y);

        assert!(ray_plane(Ray::new(Vec3::ZERO, Vec3::X), plane).is_none());
        assert!(ray_plane(Ray::new(Vec3::new(0.0, 7.0, 0.0), Vec3::Y), plane).is_none());
        assert!(ray_plane(Ray::new(Vec3::ZERO, Vec3::Y), Plane::new(Vec3::ZERO, 0.0)).is_none());
    }

    #[test]
    fn triangle_hit_barycentric_culling_and_degeneracy() {
        let v0 = Vec3::new(0.0, 0.0, 0.0);
        let v1 = Vec3::new(1.0, 0.0, 0.0);
        let v2 = Vec3::new(0.0, 1.0, 0.0);

        let ray = Ray::new(Vec3::new(0.25, 0.25, 2.0), -Vec3::Z);
        let hit = ray_triangle(ray, v0, v1, v2, true).unwrap();
        assert_f32_approx(hit.t, 2.0);
        assert_vec3_approx(hit.point, Vec3::new(0.25, 0.25, 0.0));
        assert_vec3_approx(hit.normal, Vec3::Z);
        assert_vec3_approx(hit.barycentric(), Vec3::new(0.5, 0.25, 0.25));

        // Back-face culling.
        let back_ray = Ray::new(Vec3::new(0.25, 0.25, -2.0), Vec3::Z);
        assert!(ray_triangle(back_ray, v0, v1, v2, true).is_none());
        let back_hit = ray_triangle(back_ray, v0, v1, v2, false).unwrap();
        assert_f32_approx(back_hit.t, 2.0);
        assert_vec3_approx(back_hit.normal, -Vec3::Z);

        // Edge hit and outside miss.
        let edge_hit = ray_triangle(
            Ray::new(Vec3::new(0.5, 0.5, 1.0), -Vec3::Z),
            v0,
            v1,
            v2,
            false,
        )
        .unwrap();
        assert_f32_approx(edge_hit.u + edge_hit.v, 1.0);
        assert!(
            ray_triangle(
                Ray::new(Vec3::new(0.6, 0.6, 1.0), -Vec3::Z),
                v0,
                v1,
                v2,
                false
            )
            .is_none()
        );

        // Collinear degenerate triangle.
        assert!(ray_triangle(ray, v0, v1, Vec3::new(2.0, 0.0, 0.0), false).is_none());
    }

    #[test]
    fn capsule_body_caps_inside_and_degenerate() {
        let cap = Capsule::new(Vec3::new(0.0, -2.0, 0.0), Vec3::new(0.0, 2.0, 0.0), 1.0);

        // Side cylinder wall hit.
        let wall = ray_capsule(Ray::new(Vec3::new(5.0, 0.0, 0.0), -Vec3::X), cap).unwrap();
        assert_f32_approx(wall.t, 4.0);
        assert_vec3_approx(wall.point, Vec3::new(1.0, 0.0, 0.0));
        assert_vec3_approx(wall.normal, Vec3::X);

        // Top hemisphere cap hit.
        let top = ray_capsule(Ray::new(Vec3::new(0.0, 6.0, 0.0), -Vec3::Y), cap).unwrap();
        assert_f32_approx(top.t, 3.0);
        assert_vec3_approx(top.point, Vec3::new(0.0, 3.0, 0.0));
        assert_vec3_approx(top.normal, Vec3::Y);

        // Bottom hemisphere cap hit.
        let bot = ray_capsule(Ray::new(Vec3::new(0.0, -5.0, 0.0), Vec3::Y), cap).unwrap();
        assert_f32_approx(bot.t, 2.0);
        assert_vec3_approx(bot.point, Vec3::new(0.0, -3.0, 0.0));
        assert_vec3_approx(bot.normal, -Vec3::Y);

        // Ray starting inside bottom cap pointing up exits top cap.
        let inside = ray_capsule(Ray::new(Vec3::new(0.0, -2.0, 0.0), Vec3::Y), cap).unwrap();
        assert_f32_approx(inside.t, 5.0);
        assert_vec3_approx(inside.point, Vec3::new(0.0, 3.0, 0.0));
        assert_vec3_approx(inside.normal, Vec3::Y);

        // Miss and behind.
        assert!(ray_capsule(Ray::new(Vec3::new(2.0, 0.0, 0.0), Vec3::Y), cap).is_none());
        assert!(ray_capsule(Ray::new(Vec3::new(5.0, 0.0, 0.0), Vec3::X), cap).is_none());

        // Zero-length capsule degenerates to sphere.
        let deg = Capsule::new(Vec3::ZERO, Vec3::ZERO, 2.0);
        let deg_hit = ray_capsule(Ray::new(Vec3::new(0.0, 0.0, -5.0), Vec3::Z), deg).unwrap();
        assert_f32_approx(deg_hit.t, 3.0);
        assert_vec3_approx(deg_hit.normal, -Vec3::Z);
    }

    #[test]
    fn ray_and_hit_types_roundtrip_serde() {
        let ray = Ray::from_points(Vec3::ZERO, Vec3::new(0.0, 0.0, 10.0));
        let json = serde_json::to_string(&ray).unwrap();
        let decoded: Ray = serde_json::from_str(&json).unwrap();
        assert_eq!(ray, decoded);
    }
}
