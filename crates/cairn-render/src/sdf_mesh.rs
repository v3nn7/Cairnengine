//! Analytical signed distance field (SDF) primitives, smooth CSG combinators,
//! and finite-difference normal evaluation.
//!
//! All distance functions follow the standard convention where negative values
//! lie inside the surface, zero lies on the surface, and positive values lie
//! outside the surface.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Default step size used by finite-difference normal evaluators when no
/// positive epsilon is supplied.
pub const DEFAULT_NORMAL_EPSILON: f32 = 1.0e-4;

/// Exact signed distance to a sphere centered at the origin with the given `radius`.
#[inline]
#[must_use]
pub fn sd_sphere(p: Vec3, radius: f32) -> f32 {
    p.length() - radius
}

/// Exact signed distance to an axis-aligned box centered at the origin with
/// the given `half_extents` along each axis.
#[inline]
#[must_use]
pub fn sd_box(p: Vec3, half_extents: Vec3) -> f32 {
    let q = p.abs() - half_extents.abs();
    q.max(Vec3::ZERO).length() + q.x.max(q.y).max(q.z).min(0.0)
}

/// Exact signed distance to a torus centered at the origin lying in the XZ plane
/// (symmetric about the Y axis).
///
/// - `major_radius`: distance from the origin to the center of the tube.
/// - `minor_radius`: radius of the tube cross-section.
#[inline]
#[must_use]
pub fn sd_torus(p: Vec3, major_radius: f32, minor_radius: f32) -> f32 {
    let radial = p.x.hypot(p.z) - major_radius;
    radial.hypot(p.y) - minor_radius
}

/// Exact signed distance to a capsule defined by line segment `[a, b]` and `radius`.
///
/// When `a == b`, this degrades cleanly to a sphere centered at `a`.
#[inline]
#[must_use]
pub fn sd_capsule(p: Vec3, a: Vec3, b: Vec3, radius: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = ba.dot(ba);
    let h = if denom > 0.0 {
        (pa.dot(ba) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (pa - ba * h).length() - radius
}

/// Polynomial smooth minimum (smooth boolean union) of two signed distances.
///
/// A smoothing radius `k <= 0.0` falls back to the hard union `d1.min(d2)`.
#[inline]
#[must_use]
pub fn op_smooth_union(d1: f32, d2: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return d1.min(d2);
    }
    let h = (0.5 + 0.5 * (d2 - d1) / k).clamp(0.0, 1.0);
    d2 * (1.0 - h) + d1 * h - k * h * (1.0 - h)
}

/// Polynomial smooth subtraction that carves `cutout` out of `base` (`base \ cutout`).
///
/// A smoothing radius `k <= 0.0` falls back to the hard subtraction `base.max(-cutout)`.
#[inline]
#[must_use]
pub fn op_smooth_subtract(base: f32, cutout: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return base.max(-cutout);
    }
    let h = (0.5 - 0.5 * (base + cutout) / k).clamp(0.0, 1.0);
    base * (1.0 - h) + (-cutout) * h + k * h * (1.0 - h)
}

/// Evaluates the unit surface normal at `p` using the 4-tap tetrahedron
/// finite-difference stencil.
///
/// If `eps <= 0.0` or non-finite, [`DEFAULT_NORMAL_EPSILON`] is used. If the
/// estimated gradient has zero length (for example at an exact symmetry point),
/// [`Vec3::ZERO`] is returned.
#[must_use]
pub fn evaluate_normal<F>(sdf: F, p: Vec3, eps: f32) -> Vec3
where
    F: Fn(Vec3) -> f32,
{
    let e = if eps.is_finite() && eps > 0.0 {
        eps
    } else {
        DEFAULT_NORMAL_EPSILON
    };
    const K0: Vec3 = Vec3::new(1.0, -1.0, -1.0);
    const K1: Vec3 = Vec3::new(-1.0, -1.0, 1.0);
    const K2: Vec3 = Vec3::new(-1.0, 1.0, -1.0);
    const K3: Vec3 = Vec3::new(1.0, 1.0, 1.0);

    let grad =
        K0 * sdf(p + K0 * e) + K1 * sdf(p + K1 * e) + K2 * sdf(p + K2 * e) + K3 * sdf(p + K3 * e);
    grad.normalize_or_zero()
}

/// Evaluates the unit surface normal at `p` using 6-tap central finite differences.
///
/// If `eps <= 0.0` or non-finite, [`DEFAULT_NORMAL_EPSILON`] is used. If the
/// estimated gradient has zero length, [`Vec3::ZERO`] is returned.
#[must_use]
pub fn evaluate_normal_central<F>(sdf: F, p: Vec3, eps: f32) -> Vec3
where
    F: Fn(Vec3) -> f32,
{
    let e = if eps.is_finite() && eps > 0.0 {
        eps
    } else {
        DEFAULT_NORMAL_EPSILON
    };
    let dx = sdf(p + Vec3::X * e) - sdf(p - Vec3::X * e);
    let dy = sdf(p + Vec3::Y * e) - sdf(p - Vec3::Y * e);
    let dz = sdf(p + Vec3::Z * e) - sdf(p - Vec3::Z * e);
    Vec3::new(dx, dy, dz).normalize_or_zero()
}

/// Composable, serializable analytical SDF expression tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SdfNode {
    /// Sphere centered at the local origin.
    Sphere { radius: f32 },
    /// Axis-aligned box centered at the local origin.
    Box { half_extents: Vec3 },
    /// Torus centered at the local origin in the XZ plane.
    Torus {
        major_radius: f32,
        minor_radius: f32,
    },
    /// Capsule along segment `[a, b]` with tube `radius`.
    Capsule { a: Vec3, b: Vec3, radius: f32 },
    /// Translates `child` by `offset` in parent space.
    Translate { offset: Vec3, child: Box<SdfNode> },
    /// Smooth boolean union of `a` and `b` with smoothing radius `k`.
    SmoothUnion {
        k: f32,
        a: Box<SdfNode>,
        b: Box<SdfNode>,
    },
    /// Smooth subtraction carving `cutout` out of `base` with smoothing radius `k`.
    SmoothSubtract {
        k: f32,
        base: Box<SdfNode>,
        cutout: Box<SdfNode>,
    },
}

impl SdfNode {
    /// Evaluates the signed distance at world-space point `p`.
    #[must_use]
    pub fn evaluate(&self, p: Vec3) -> f32 {
        match self {
            Self::Sphere { radius } => sd_sphere(p, *radius),
            Self::Box { half_extents } => sd_box(p, *half_extents),
            Self::Torus {
                major_radius,
                minor_radius,
            } => sd_torus(p, *major_radius, *minor_radius),
            Self::Capsule { a, b, radius } => sd_capsule(p, *a, *b, *radius),
            Self::Translate { offset, child } => child.evaluate(p - *offset),
            Self::SmoothUnion { k, a, b } => op_smooth_union(a.evaluate(p), b.evaluate(p), *k),
            Self::SmoothSubtract { k, base, cutout } => {
                op_smooth_subtract(base.evaluate(p), cutout.evaluate(p), *k)
            }
        }
    }

    /// Evaluates the unit surface normal at `p` using the tetrahedron
    /// finite-difference stencil.
    #[must_use]
    pub fn normal(&self, p: Vec3, eps: f32) -> Vec3 {
        evaluate_normal(|q| self.evaluate(q), p, eps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOL: f32 = 1.0e-4;

    fn assert_near(actual: f32, expected: f32, tol: f32) {
        assert!(
            (actual - expected).abs() <= tol,
            "expected {expected}, got {actual} (diff = {})",
            (actual - expected).abs()
        );
    }

    fn assert_vec3_near(actual: Vec3, expected: Vec3, tol: f32) {
        let diff = (actual - expected).length();
        assert!(
            diff <= tol,
            "expected {expected:?}, got {actual:?} (diff = {diff})"
        );
    }

    #[test]
    fn sphere_distances() {
        assert_near(sd_sphere(Vec3::ZERO, 2.0), -2.0, TOL);
        assert_near(sd_sphere(Vec3::new(2.0, 0.0, 0.0), 2.0), 0.0, TOL);
        assert_near(sd_sphere(Vec3::new(0.0, 5.0, 0.0), 2.0), 3.0, TOL);
        assert_near(sd_sphere(Vec3::new(1.0, 2.0, 2.0), 3.0), 0.0, TOL);
        assert_near(sd_sphere(Vec3::new(3.0, 4.0, 0.0), 0.0), 5.0, TOL);
    }

    #[test]
    fn box_distances_inside_surface_and_outside() {
        let half = Vec3::new(1.0, 2.0, 3.0);
        // Deep interior: nearest face is X at distance 1.0.
        assert_near(sd_box(Vec3::ZERO, half), -1.0, TOL);
        // Interior closer to Y face.
        assert_near(sd_box(Vec3::new(0.0, 1.75, 0.0), half), -0.25, TOL);
        // On faces.
        assert_near(sd_box(Vec3::new(1.0, 0.0, 0.0), half), 0.0, TOL);
        assert_near(sd_box(Vec3::new(0.0, -2.0, 0.0), half), 0.0, TOL);
        assert_near(sd_box(Vec3::new(0.0, 0.0, 3.0), half), 0.0, TOL);
        // Outside face.
        assert_near(sd_box(Vec3::new(2.5, 0.0, 0.0), half), 1.5, TOL);
        // Outside corner: delta = (1, 1, 1), length = sqrt(3).
        assert_near(sd_box(Vec3::new(2.0, 3.0, 4.0), half), 3.0_f32.sqrt(), TOL);
        // Negative half_extents behave symmetrically.
        assert_near(sd_box(Vec3::new(2.5, 0.0, 0.0), -half), 1.5, TOL);
        // Degenerate zero box equals distance to origin.
        assert_near(sd_box(Vec3::new(3.0, 4.0, 0.0), Vec3::ZERO), 5.0, TOL);
    }

    #[test]
    fn torus_distances() {
        let major = 3.0;
        let minor = 0.5;
        // Origin lies in the hole; nearest tube surface is major - minor.
        assert_near(sd_torus(Vec3::ZERO, major, minor), major - minor, TOL);
        // Centerline of tube is inside at -minor.
        assert_near(
            sd_torus(Vec3::new(major, 0.0, 0.0), major, minor),
            -minor,
            TOL,
        );
        assert_near(
            sd_torus(Vec3::new(0.0, 0.0, -major), major, minor),
            -minor,
            TOL,
        );
        // Outer equator surface.
        assert_near(
            sd_torus(Vec3::new(major + minor, 0.0, 0.0), major, minor),
            0.0,
            TOL,
        );
        // Inner equator surface.
        assert_near(
            sd_torus(Vec3::new(major - minor, 0.0, 0.0), major, minor),
            0.0,
            TOL,
        );
        // Top of tube above centerline.
        assert_near(
            sd_torus(Vec3::new(major, minor, 0.0), major, minor),
            0.0,
            TOL,
        );
        // Outside above tube.
        assert_near(
            sd_torus(Vec3::new(major, minor + 1.25, 0.0), major, minor),
            1.25,
            TOL,
        );
    }

    #[test]
    fn capsule_distances_and_degenerate_segment() {
        let a = Vec3::new(0.0, -1.0, 0.0);
        let b = Vec3::new(0.0, 1.0, 0.0);
        let r = 0.5;
        assert_near(sd_capsule(Vec3::ZERO, a, b, r), -r, TOL);
        assert_near(sd_capsule(a, a, b, r), -r, TOL);
        assert_near(sd_capsule(b, a, b, r), -r, TOL);
        assert_near(sd_capsule(Vec3::new(r, 0.0, 0.0), a, b, r), 0.0, TOL);
        assert_near(sd_capsule(Vec3::new(0.0, 1.0 + r, 0.0), a, b, r), 0.0, TOL);
        assert_near(sd_capsule(Vec3::new(0.0, -2.5, 0.0), a, b, r), 1.0, TOL);

        // Degenerate zero-length segment matches sphere.
        let p = Vec3::new(1.0, 2.0, 2.0);
        let center = Vec3::new(1.0, 0.0, 0.0);
        let d_cap = sd_capsule(p, center, center, r);
        let d_sph = sd_sphere(p - center, r);
        assert!(d_cap.is_finite());
        assert_near(d_cap, d_sph, TOL);
    }

    #[test]
    fn smooth_union_and_hard_fallback() {
        // Hard union when k <= 0.
        assert_near(op_smooth_union(1.0, 3.0, 0.0), 1.0, TOL);
        assert_near(op_smooth_union(3.0, 1.0, -0.5), 1.0, TOL);
        // Smooth union is strictly smaller than min inside the blend band.
        let s = op_smooth_union(0.2, 0.2, 0.8);
        assert!(s < 0.2);
        assert_near(s, 0.2 - 0.25 * 0.8, TOL);
        // Symmetry.
        assert_near(
            op_smooth_union(0.3, 0.5, 0.6),
            op_smooth_union(0.5, 0.3, 0.6),
            TOL,
        );
        // Outside blend band equals exact min.
        assert_near(op_smooth_union(0.1, 5.0, 0.5), 0.1, TOL);
        assert_near(op_smooth_union(5.0, 0.1, 0.5), 0.1, TOL);
    }

    #[test]
    fn smooth_subtract_and_hard_fallback() {
        // Hard subtraction: max(base, -cutout).
        assert_near(op_smooth_subtract(-1.0, -0.2, 0.0), 0.2, TOL);
        assert_near(op_smooth_subtract(1.0, 2.0, -1.0), 1.0, TOL);
        assert_near(op_smooth_subtract(-2.0, 1.0, 0.0), -1.0, TOL);
        // Smooth subtraction rounds outward in the blend band.
        let s = op_smooth_subtract(0.0, 0.0, 0.8);
        assert!(s > 0.0);
        assert_near(s, 0.25 * 0.8, TOL);
        // Outside blend band matches hard subtraction.
        assert_near(op_smooth_subtract(5.0, 0.5, 0.5), 5.0, TOL);
        assert_near(op_smooth_subtract(-5.0, -2.0, 0.5), 2.0, TOL);
    }

    #[test]
    fn normal_evaluators_match_analytical_sphere_and_handle_edge_cases() {
        let dir = Vec3::new(1.0, 2.0, -2.0).normalize();
        let p = dir * 1.5;

        let n_tet = evaluate_normal(|q| sd_sphere(q, 1.5), p, 1.0e-3);
        let n_cen = evaluate_normal_central(|q| sd_sphere(q, 1.5), p, 1.0e-3);

        assert_vec3_near(n_tet, dir, 1.0e-3);
        assert_vec3_near(n_cen, dir, 1.0e-3);
        assert_near(n_tet.length(), 1.0, TOL);

        // Non-positive / non-finite eps falls back cleanly.
        let n_fallback = evaluate_normal(|q| sd_sphere(q, 1.5), p, 0.0);
        assert_vec3_near(n_fallback, dir, 1.0e-3);
        let n_nan_eps = evaluate_normal(|q| sd_sphere(q, 1.5), p, f32::NAN);
        assert_vec3_near(n_nan_eps, dir, 1.0e-3);

        // Exact symmetry center has zero gradient -> ZERO vector (no NaN).
        let n_origin = evaluate_normal(|q| sd_sphere(q, 1.5), Vec3::ZERO, 1.0e-3);
        assert_eq!(n_origin, Vec3::ZERO);
        let n_origin_cen = evaluate_normal_central(|q| sd_sphere(q, 1.5), Vec3::ZERO, 1.0e-3);
        assert_eq!(n_origin_cen, Vec3::ZERO);
    }

    #[test]
    fn sdf_node_tree_evaluation_and_serde_roundtrip() {
        let scene = SdfNode::SmoothSubtract {
            k: 0.2,
            base: Box::new(SdfNode::SmoothUnion {
                k: 0.3,
                a: Box::new(SdfNode::Box {
                    half_extents: Vec3::splat(1.0),
                }),
                b: Box::new(SdfNode::Translate {
                    offset: Vec3::new(0.8, 0.0, 0.0),
                    child: Box::new(SdfNode::Sphere { radius: 0.9 }),
                }),
            }),
            cutout: Box::new(SdfNode::Translate {
                offset: Vec3::new(0.0, 0.5, 0.0),
                child: Box::new(SdfNode::Capsule {
                    a: Vec3::new(0.0, -1.0, 0.0),
                    b: Vec3::new(0.0, 1.0, 0.0),
                    radius: 0.35,
                }),
            }),
        };

        let json = serde_json::to_string(&scene).expect("serialize SdfNode");
        let decoded: SdfNode = serde_json::from_str(&json).expect("deserialize SdfNode");
        assert_eq!(scene, decoded);

        let sample = Vec3::new(0.2, 0.6, 0.4);
        assert_near(scene.evaluate(sample), decoded.evaluate(sample), TOL);

        let n = scene.normal(Vec3::new(1.7, 0.0, 0.0), 1.0e-3);
        assert!(n.is_finite());
        assert_near(n.length(), 1.0, 1.0e-3);
        assert!(n.x > 0.9);
    }
}
