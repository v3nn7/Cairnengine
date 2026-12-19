use glam::{Mat4, Vec3, Vec4};

/// A normalized clipping plane in world space (`normal.dot(p) + d >= 0` is inside).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f32,
}

impl Plane {
    /// Constructs a normalized plane from a homogeneous clip-space plane vector.
    ///
    /// If the normal length is near zero or non-finite, returns a zero plane.
    pub fn from_vec4(v: Vec4) -> Self {
        let normal = v.truncate();
        let len = normal.length();
        if len > 1.0e-6 && len.is_finite() {
            let inv = len.recip();
            Self {
                normal: normal * inv,
                d: v.w * inv,
            }
        } else {
            Self {
                normal: Vec3::ZERO,
                d: 0.0,
            }
        }
    }

    /// Returns the signed Euclidean distance from `point` to this plane.
    ///
    /// Positive values lie on the inside (inward normal) half-space.
    #[inline]
    pub fn signed_distance(&self, point: Vec3) -> f32 {
        self.normal.dot(point) + self.d
    }
}

/// Axis-aligned bounding box represented by center and half-extents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub center: Vec3,
    pub extents: Vec3,
}

impl Aabb {
    /// Creates an AABB from a center point and half-extents (stored as non-negative).
    pub fn new(center: Vec3, extents: Vec3) -> Self {
        Self {
            center,
            extents: extents.abs(),
        }
    }

    /// Creates an AABB from minimum and maximum corners.
    pub fn from_min_max(min: Vec3, max: Vec3) -> Self {
        let lo = min.min(max);
        let hi = min.max(max);
        Self {
            center: (lo + hi) * 0.5,
            extents: (hi - lo) * 0.5,
        }
    }

    #[inline]
    pub fn min(&self) -> Vec3 {
        self.center - self.extents
    }

    #[inline]
    pub fn max(&self) -> Vec3 {
        self.center + self.extents
    }
}

/// View frustum defined by six inward-facing normalized planes.
///
/// Plane order: `[Left, Right, Bottom, Top, Near, Far]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frustum {
    pub planes: [Plane; 6],
}

impl Frustum {
    /// Extracts the six frustum planes from a view-projection matrix using the
    /// wgpu / `[0, 1]` NDC depth convention (Gribb-Hartmann method).
    pub fn from_view_proj(view_proj: Mat4) -> Self {
        let r0 = view_proj.row(0);
        let r1 = view_proj.row(1);
        let r2 = view_proj.row(2);
        let r3 = view_proj.row(3);

        Self {
            planes: [
                Plane::from_vec4(r3 + r0), // Left
                Plane::from_vec4(r3 - r0), // Right
                Plane::from_vec4(r3 + r1), // Bottom
                Plane::from_vec4(r3 - r1), // Top
                Plane::from_vec4(r2),      // Near (z >= 0)
                Plane::from_vec4(r3 - r2), // Far  (z <= w)
            ],
        }
    }

    /// Returns `true` if `point` lies on or inside all six frustum planes.
    #[inline]
    pub fn contains_point(&self, point: Vec3) -> bool {
        self.planes
            .iter()
            .all(|plane| plane.signed_distance(point) >= 0.0)
    }

    /// Returns `true` if `aabb` intersects or lies inside the frustum.
    ///
    /// Uses the projected-radius (center/extents) test against each plane.
    #[inline]
    pub fn intersects_aabb(&self, aabb: &Aabb) -> bool {
        let extents = aabb.extents.abs();
        for plane in &self.planes {
            let r = extents.x * plane.normal.x.abs()
                + extents.y * plane.normal.y.abs()
                + extents.z * plane.normal.z.abs();
            if plane.signed_distance(aabb.center) + r < 0.0 {
                return false;
            }
        }
        true
    }
}

/// Returns the indices of all AABBs that intersect `frustum`, preserving order.
pub fn cull_aabbs(frustum: &Frustum, aabbs: &[Aabb]) -> Vec<usize> {
    aabbs
        .iter()
        .enumerate()
        .filter_map(|(idx, aabb)| frustum.intersects_aabb(aabb).then_some(idx))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_perspective_frustum() -> Frustum {
        let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let proj = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 16.0 / 9.0, 1.0, 20.0);
        Frustum::from_view_proj(proj * view)
    }

    #[test]
    fn aabb_min_max_round_trip() {
        let aabb = Aabb::from_min_max(Vec3::new(3.0, -2.0, 1.0), Vec3::new(-1.0, 4.0, 5.0));
        assert_eq!(aabb.min(), Vec3::new(-1.0, -2.0, 1.0));
        assert_eq!(aabb.max(), Vec3::new(3.0, 4.0, 5.0));
        assert_eq!(aabb.center, Vec3::new(1.0, 1.0, 3.0));
        assert_eq!(aabb.extents, Vec3::new(2.0, 3.0, 2.0));
    }

    #[test]
    fn perspective_frustum_contains_visible_point_and_rejects_outside() {
        let frustum = test_perspective_frustum();
        assert!(frustum.contains_point(Vec3::ZERO));
        assert!(frustum.contains_point(Vec3::new(0.0, 0.0, -10.0)));
        assert!(!frustum.contains_point(Vec3::new(0.0, 0.0, 6.0))); // behind camera
        assert!(!frustum.contains_point(Vec3::new(0.0, 0.0, 4.5))); // before near plane (z=4)
        assert!(!frustum.contains_point(Vec3::new(0.0, 0.0, -16.0))); // beyond far plane (z=-15)
        assert!(!frustum.contains_point(Vec3::new(50.0, 0.0, 0.0))); // far right
        assert!(!frustum.contains_point(Vec3::new(0.0, -50.0, 0.0))); // far below
    }

    #[test]
    fn cull_aabbs_keeps_inside_and_straddling_and_culls_outside() {
        let frustum = test_perspective_frustum();
        // Camera at z=5 looking toward -Z, near=1 (world z=4), far=20 (world z=-15).
        let aabbs = vec![
            Aabb::new(Vec3::ZERO, Vec3::splat(0.5)), // 0: inside
            Aabb::new(Vec3::new(0.0, 0.0, 10.0), Vec3::splat(1.0)), // 1: behind camera
            Aabb::new(Vec3::new(0.0, 0.0, -15.2), Vec3::splat(0.5)), // 2: straddles far plane
            Aabb::new(Vec3::new(0.0, 0.0, -16.5), Vec3::splat(0.5)), // 3: beyond far plane
            Aabb::new(Vec3::new(0.0, 0.0, 4.2), Vec3::splat(0.5)), // 4: straddles near plane
            Aabb::new(Vec3::new(0.0, 0.0, 4.8), Vec3::splat(0.2)), // 5: before near plane
            Aabb::new(Vec3::new(-40.0, 0.0, 0.0), Vec3::splat(1.0)), // 6: outside left
            Aabb::new(Vec3::new(0.0, 40.0, 0.0), Vec3::splat(1.0)), // 7: outside top
        ];

        let visible = cull_aabbs(&frustum, &aabbs);
        assert_eq!(visible, vec![0, 2, 4]);
    }

    #[test]
    fn orthographic_frustum_culls_accurately() {
        let view = Mat4::look_at_rh(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
        let proj = Mat4::orthographic_rh(-5.0, 5.0, -3.0, 3.0, 2.0, 20.0);
        let frustum = Frustum::from_view_proj(proj * view);

        let aabbs = vec![
            Aabb::new(Vec3::new(4.5, 2.5, 0.0), Vec3::splat(0.2)), // 0: inside
            Aabb::new(Vec3::new(6.0, 0.0, 0.0), Vec3::splat(0.5)), // 1: outside right
            Aabb::new(Vec3::new(0.0, -4.0, 0.0), Vec3::splat(0.5)), // 2: outside bottom
            Aabb::new(Vec3::new(0.0, 0.0, -9.0), Vec3::splat(1.5)), // 3: straddles far (z=-10)
            Aabb::new(Vec3::new(0.0, 0.0, 9.0), Vec3::splat(0.5)), // 4: before near (z=8)
        ];

        assert_eq!(cull_aabbs(&frustum, &aabbs), vec![0, 3]);
    }

    #[test]
    fn plane_handles_zero_vector() {
        let p = Plane::from_vec4(Vec4::ZERO);
        assert_eq!(p.normal, Vec3::ZERO);
        assert_eq!(p.d, 0.0);
        assert_eq!(p.signed_distance(Vec3::new(1.0, 2.0, 3.0)), 0.0);
    }
}
