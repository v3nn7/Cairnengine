//! Quadric error metric (QEM) accumulator and edge-collapse cost evaluator.
//!
//! Implements the Garland-Heckbert (1997) 4x4 symmetric quadric matrix representation
//! using 10 `f64` upper-triangular coefficients for numerical stability when summing
//! plane constraints and solving for optimal edge-collapse positions.

use std::ops::{Add, AddAssign, Mul, Sub, SubAssign};

use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Default determinant threshold below which a quadric's 3x3 linear system is treated as singular.
pub const DEFAULT_DET_EPSILON: f64 = 1e-12;

/// Minimum squared cross-product magnitude for a triangle normal to be considered non-degenerate.
const MIN_AREA_NORMAL_SQ: f64 = 1e-24;

/// Symmetric 4x4 Garland-Heckbert quadric error matrix stored as 10 upper-triangular coefficients.
///
/// Matrix layout:
/// ```text
/// [ a00  a01  a02  a03 ]
/// [ a01  a11  a12  a13 ]
/// [ a02  a12  a22  a23 ]
/// [ a03  a13  a23  a33 ]
/// ```
///
/// For a homogeneous point `v = (x, y, z, 1)^T`, the squared algebraic error is `v^T Q v`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Quadric {
    pub a00: f64,
    pub a01: f64,
    pub a02: f64,
    pub a03: f64,
    pub a11: f64,
    pub a12: f64,
    pub a13: f64,
    pub a22: f64,
    pub a23: f64,
    pub a33: f64,
}

impl Quadric {
    /// All-zero quadric matrix.
    pub const ZERO: Self = Self {
        a00: 0.0,
        a01: 0.0,
        a02: 0.0,
        a03: 0.0,
        a11: 0.0,
        a12: 0.0,
        a13: 0.0,
        a22: 0.0,
        a23: 0.0,
        a33: 0.0,
    };

    /// Constructs a fundamental quadric `p * p^T` from plane equation `a*x + b*y + c*z + d = 0`.
    #[must_use]
    pub const fn from_plane(a: f64, b: f64, c: f64, d: f64) -> Self {
        Self {
            a00: a * a,
            a01: a * b,
            a02: a * c,
            a03: a * d,
            a11: b * b,
            a12: b * c,
            a13: b * d,
            a22: c * c,
            a23: c * d,
            a33: d * d,
        }
    }

    /// Constructs a plane quadric from a normal and a point lying on the plane.
    ///
    /// Returns [`Quadric::ZERO`] if `normal` has near-zero length or contains non-finite values.
    #[must_use]
    pub fn from_normal_point(normal: Vec3, point: Vec3) -> Self {
        let n = normal.as_dvec3();
        let len_sq = n.length_squared();
        if !len_sq.is_finite() || len_sq <= MIN_AREA_NORMAL_SQ {
            return Self::ZERO;
        }
        let unit = n / len_sq.sqrt();
        let d = -unit.dot(point.as_dvec3());
        Self::from_plane(unit.x, unit.y, unit.z, d)
    }

    /// Constructs a unit-normal plane quadric from a triangle `(v0, v1, v2)`.
    ///
    /// Returns [`Quadric::ZERO`] for degenerate or non-finite triangles.
    #[must_use]
    pub fn from_triangle(v0: Vec3, v1: Vec3, v2: Vec3) -> Self {
        let p0 = v0.as_dvec3();
        let e1 = v1.as_dvec3() - p0;
        let e2 = v2.as_dvec3() - p0;
        let cross = e1.cross(e2);
        let len_sq = cross.length_squared();
        if !len_sq.is_finite() || len_sq <= MIN_AREA_NORMAL_SQ {
            return Self::ZERO;
        }
        let n = cross / len_sq.sqrt();
        let d = -n.dot(p0);
        Self::from_plane(n.x, n.y, n.z, d)
    }

    /// Constructs an area-weighted plane quadric from a triangle `(v0, v1, v2)`.
    ///
    /// Weighting by triangle area (`0.5 * |e1 x e2|`) reduces bias toward densely tessellated
    /// small triangles during simplification. Returns [`Quadric::ZERO`] for degenerate triangles.
    #[must_use]
    pub fn from_triangle_area_weighted(v0: Vec3, v1: Vec3, v2: Vec3) -> Self {
        let p0 = v0.as_dvec3();
        let e1 = v1.as_dvec3() - p0;
        let e2 = v2.as_dvec3() - p0;
        let cross = e1.cross(e2);
        let len_sq = cross.length_squared();
        if !len_sq.is_finite() || len_sq <= MIN_AREA_NORMAL_SQ {
            return Self::ZERO;
        }
        let len = len_sq.sqrt();
        let area = 0.5 * len;
        let n = cross / len;
        let d = -n.dot(p0);
        Self::from_plane(n.x, n.y, n.z, d).scale(area)
    }

    /// Constructs a weighted perpendicular constraint plane for an open/boundary edge.
    ///
    /// Helps preserve mesh silhouettes and borders by penalizing movement off the boundary edge
    /// perpendicular to the incident face normal. Returns [`Quadric::ZERO`] if inputs are degenerate.
    #[must_use]
    pub fn from_boundary_edge(v0: Vec3, v1: Vec3, face_normal: Vec3, weight: f64) -> Self {
        if !weight.is_finite() || weight <= 0.0 {
            return Self::ZERO;
        }
        let p0 = v0.as_dvec3();
        let edge = v1.as_dvec3() - p0;
        let edge_len_sq = edge.length_squared();
        if !edge_len_sq.is_finite() || edge_len_sq <= MIN_AREA_NORMAL_SQ {
            return Self::ZERO;
        }
        let perp = edge.cross(face_normal.as_dvec3());
        let perp_len_sq = perp.length_squared();
        if !perp_len_sq.is_finite() || perp_len_sq <= MIN_AREA_NORMAL_SQ {
            return Self::ZERO;
        }
        let n = perp / perp_len_sq.sqrt();
        let d = -n.dot(p0);
        Self::from_plane(n.x, n.y, n.z, d).scale(weight)
    }

    /// Returns `true` if all 10 matrix coefficients are finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.a00.is_finite()
            && self.a01.is_finite()
            && self.a02.is_finite()
            && self.a03.is_finite()
            && self.a11.is_finite()
            && self.a12.is_finite()
            && self.a13.is_finite()
            && self.a22.is_finite()
            && self.a23.is_finite()
            && self.a33.is_finite()
    }

    /// Scales every coefficient by `factor`.
    #[must_use]
    pub const fn scale(self, factor: f64) -> Self {
        Self {
            a00: self.a00 * factor,
            a01: self.a01 * factor,
            a02: self.a02 * factor,
            a03: self.a03 * factor,
            a11: self.a11 * factor,
            a12: self.a12 * factor,
            a13: self.a13 * factor,
            a22: self.a22 * factor,
            a23: self.a23 * factor,
            a33: self.a33 * factor,
        }
    }

    /// Expands the symmetric representation into a full row-major 4x4 matrix.
    #[must_use]
    pub const fn to_matrix4(self) -> [[f64; 4]; 4] {
        [
            [self.a00, self.a01, self.a02, self.a03],
            [self.a01, self.a11, self.a12, self.a13],
            [self.a02, self.a12, self.a22, self.a23],
            [self.a03, self.a13, self.a23, self.a33],
        ]
    }

    /// Evaluates the raw quadric error `v^T Q v` for a 3D point `p` in `f64` precision.
    #[must_use]
    pub fn evaluate_dvec3(self, p: DVec3) -> f64 {
        let x = p.x;
        let y = p.y;
        let z = p.z;
        x * (self.a00 * x + 2.0 * self.a01 * y + 2.0 * self.a02 * z + 2.0 * self.a03)
            + y * (self.a11 * y + 2.0 * self.a12 * z + 2.0 * self.a13)
            + z * (self.a22 * z + 2.0 * self.a23)
            + self.a33
    }

    /// Evaluates the raw quadric error `v^T Q v` for a `Vec3` point.
    #[must_use]
    pub fn evaluate(self, p: Vec3) -> f64 {
        self.evaluate_dvec3(p.as_dvec3())
    }

    /// Evaluates the quadric error clamped to `>= 0.0` to suppress tiny negative rounding noise.
    #[must_use]
    pub fn evaluate_clamped(self, p: Vec3) -> f64 {
        self.evaluate(p).max(0.0)
    }

    /// Solves for the stationary point minimizing `v^T Q v` using the upper-left 3x3 block.
    ///
    /// Returns `None` if the matrix is non-finite or its determinant magnitude is `<= det_epsilon`.
    #[must_use]
    pub fn optimal_position(self, det_epsilon: f64) -> Option<DVec3> {
        if !self.is_finite() {
            return None;
        }

        // Cofactors of the symmetric 3x3 upper-left block A.
        let c00 = self.a11 * self.a22 - self.a12 * self.a12;
        let c01 = self.a02 * self.a12 - self.a01 * self.a22;
        let c02 = self.a01 * self.a12 - self.a02 * self.a11;
        let c11 = self.a00 * self.a22 - self.a02 * self.a02;
        let c12 = self.a01 * self.a02 - self.a00 * self.a12;
        let c22 = self.a00 * self.a11 - self.a01 * self.a01;

        let det = self.a00 * c00 + self.a01 * c01 + self.a02 * c02;
        if !det.is_finite() || det.abs() <= det_epsilon {
            return None;
        }

        // Solve A * x = -b where b = (a03, a13, a23).
        let inv_det = -1.0 / det;
        let x = (c00 * self.a03 + c01 * self.a13 + c02 * self.a23) * inv_det;
        let y = (c01 * self.a03 + c11 * self.a13 + c12 * self.a23) * inv_det;
        let z = (c02 * self.a03 + c12 * self.a13 + c22 * self.a23) * inv_det;

        let result = DVec3::new(x, y, z);
        if result.is_finite() {
            Some(result)
        } else {
            None
        }
    }
}

impl Add for Quadric {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self {
            a00: self.a00 + rhs.a00,
            a01: self.a01 + rhs.a01,
            a02: self.a02 + rhs.a02,
            a03: self.a03 + rhs.a03,
            a11: self.a11 + rhs.a11,
            a12: self.a12 + rhs.a12,
            a13: self.a13 + rhs.a13,
            a22: self.a22 + rhs.a22,
            a23: self.a23 + rhs.a23,
            a33: self.a33 + rhs.a33,
        }
    }
}

impl AddAssign for Quadric {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl Sub for Quadric {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self {
            a00: self.a00 - rhs.a00,
            a01: self.a01 - rhs.a01,
            a02: self.a02 - rhs.a02,
            a03: self.a03 - rhs.a03,
            a11: self.a11 - rhs.a11,
            a12: self.a12 - rhs.a12,
            a13: self.a13 - rhs.a13,
            a22: self.a22 - rhs.a22,
            a23: self.a23 - rhs.a23,
            a33: self.a33 - rhs.a33,
        }
    }
}

impl SubAssign for Quadric {
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

impl Mul<f64> for Quadric {
    type Output = Self;

    fn mul(self, rhs: f64) -> Self::Output {
        self.scale(rhs)
    }
}

/// Strategy selected for placing the collapsed vertex of an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CollapseStrategy {
    /// Exact stationary point solved from the combined quadric.
    Optimal,
    /// Midpoint of the two endpoint positions (fallback when singular or clamped).
    Midpoint,
    /// Position of the first endpoint `v0`.
    EndpointA,
    /// Position of the second endpoint `v1`.
    EndpointB,
}

/// Result of evaluating a single candidate edge collapse `(v0, v1)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EdgeCollapseCandidate {
    /// First vertex index of the edge.
    pub v0: u32,
    /// Second vertex index of the edge.
    pub v1: u32,
    /// Chosen placement position after collapsing the edge.
    pub target: Vec3,
    /// Clamped non-negative quadric error at `target`.
    pub cost: f64,
    /// Which placement strategy yielded the lowest cost.
    pub strategy: CollapseStrategy,
}

impl EdgeCollapseCandidate {
    /// Total-order comparator over `cost`, breaking ties deterministically by `(v0, v1)`.
    #[must_use]
    pub fn cmp_cost(&self, other: &Self) -> std::cmp::Ordering {
        self.cost
            .total_cmp(&other.cost)
            .then_with(|| self.v0.cmp(&other.v0))
            .then_with(|| self.v1.cmp(&other.v1))
    }
}

/// Per-vertex quadric accumulator and edge-collapse cost evaluator.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QuadricAccumulator {
    quadrics: Vec<Quadric>,
}

impl QuadricAccumulator {
    /// Creates a zero-initialized accumulator for `vertex_count` vertices.
    #[must_use]
    pub fn new(vertex_count: usize) -> Self {
        Self {
            quadrics: vec![Quadric::ZERO; vertex_count],
        }
    }

    /// Builds per-vertex quadrics from an indexed triangle list using unit-normal face planes.
    #[must_use]
    pub fn from_mesh(positions: &[Vec3], indices: &[u32]) -> Self {
        let mut acc = Self::new(positions.len());
        for tri in indices.as_chunks::<3>().0 {
            acc.add_triangle(tri[0], tri[1], tri[2], positions);
        }
        acc
    }

    /// Builds per-vertex quadrics from an indexed triangle list using area-weighted face planes.
    #[must_use]
    pub fn from_mesh_area_weighted(positions: &[Vec3], indices: &[u32]) -> Self {
        let mut acc = Self::new(positions.len());
        for tri in indices.as_chunks::<3>().0 {
            acc.add_triangle_area_weighted(tri[0], tri[1], tri[2], positions);
        }
        acc
    }

    /// Number of vertices tracked by this accumulator.
    #[must_use]
    pub fn len(&self) -> usize {
        self.quadrics.len()
    }

    /// Returns `true` if no vertices are tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.quadrics.is_empty()
    }

    /// Resets all accumulated vertex quadrics to zero while preserving capacity.
    pub fn clear(&mut self) {
        self.quadrics.fill(Quadric::ZERO);
    }

    /// Returns the accumulated quadric for `vertex`, or `None` if out of bounds.
    #[must_use]
    pub fn quadric(&self, vertex: u32) -> Option<Quadric> {
        self.quadrics.get(vertex as usize).copied()
    }

    /// Adds a plane constraint quadric to `vertex` if it is in bounds.
    pub fn add_plane(&mut self, vertex: u32, a: f64, b: f64, c: f64, d: f64) {
        if let Some(q) = self.quadrics.get_mut(vertex as usize) {
            *q += Quadric::from_plane(a, b, c, d);
        }
    }

    /// Adds an arbitrary quadric matrix to `vertex` if it is in bounds.
    pub fn add_quadric(&mut self, vertex: u32, quadric: Quadric) {
        if let Some(q) = self.quadrics.get_mut(vertex as usize) {
            *q += quadric;
        }
    }

    /// Accumulates a triangle's unit-normal plane quadric into all three of its vertices.
    ///
    /// Returns `false` if any index is out of bounds or the triangle is degenerate.
    pub fn add_triangle(&mut self, v0: u32, v1: u32, v2: u32, positions: &[Vec3]) -> bool {
        let (Some(&p0), Some(&p1), Some(&p2)) = (
            positions.get(v0 as usize),
            positions.get(v1 as usize),
            positions.get(v2 as usize),
        ) else {
            return false;
        };
        if v0 as usize >= self.quadrics.len()
            || v1 as usize >= self.quadrics.len()
            || v2 as usize >= self.quadrics.len()
        {
            return false;
        }
        let q = Quadric::from_triangle(p0, p1, p2);
        if q == Quadric::ZERO {
            return false;
        }
        self.quadrics[v0 as usize] += q;
        self.quadrics[v1 as usize] += q;
        self.quadrics[v2 as usize] += q;
        true
    }

    /// Accumulates an area-weighted triangle plane quadric into all three of its vertices.
    ///
    /// Returns `false` if any index is out of bounds or the triangle is degenerate.
    pub fn add_triangle_area_weighted(
        &mut self,
        v0: u32,
        v1: u32,
        v2: u32,
        positions: &[Vec3],
    ) -> bool {
        let (Some(&p0), Some(&p1), Some(&p2)) = (
            positions.get(v0 as usize),
            positions.get(v1 as usize),
            positions.get(v2 as usize),
        ) else {
            return false;
        };
        if v0 as usize >= self.quadrics.len()
            || v1 as usize >= self.quadrics.len()
            || v2 as usize >= self.quadrics.len()
        {
            return false;
        }
        let q = Quadric::from_triangle_area_weighted(p0, p1, p2);
        if q == Quadric::ZERO {
            return false;
        }
        self.quadrics[v0 as usize] += q;
        self.quadrics[v1 as usize] += q;
        self.quadrics[v2 as usize] += q;
        true
    }

    /// Accumulates a weighted boundary-edge constraint plane into both endpoint vertices.
    ///
    /// Returns `false` if indices are out of bounds, weight is non-positive, or geometry is degenerate.
    pub fn add_boundary_edge(
        &mut self,
        v0: u32,
        v1: u32,
        face_normal: Vec3,
        positions: &[Vec3],
        weight: f64,
    ) -> bool {
        let (Some(&p0), Some(&p1)) = (positions.get(v0 as usize), positions.get(v1 as usize))
        else {
            return false;
        };
        if v0 as usize >= self.quadrics.len() || v1 as usize >= self.quadrics.len() {
            return false;
        }
        let q = Quadric::from_boundary_edge(p0, p1, face_normal, weight);
        if q == Quadric::ZERO {
            return false;
        }
        self.quadrics[v0 as usize] += q;
        self.quadrics[v1 as usize] += q;
        true
    }

    /// Merges `remove`'s accumulated quadric into `keep` and resets `remove` to zero.
    ///
    /// Returns the merged quadric for `keep`, or `None` if either index is out of bounds.
    pub fn merge_vertices(&mut self, keep: u32, remove: u32) -> Option<Quadric> {
        let keep_idx = keep as usize;
        let rem_idx = remove as usize;
        if keep_idx >= self.quadrics.len() || rem_idx >= self.quadrics.len() {
            return None;
        }
        if keep_idx == rem_idx {
            return Some(self.quadrics[keep_idx]);
        }
        let removed_q = self.quadrics[rem_idx];
        self.quadrics[rem_idx] = Quadric::ZERO;
        self.quadrics[keep_idx] += removed_q;
        Some(self.quadrics[keep_idx])
    }

    /// Evaluates the collapse cost and target position for edge `(v0, v1)` using default settings.
    #[must_use]
    pub fn evaluate_collapse(
        &self,
        v0: u32,
        v1: u32,
        p0: Vec3,
        p1: Vec3,
    ) -> Option<EdgeCollapseCandidate> {
        self.evaluate_collapse_with_options(v0, v1, p0, p1, DEFAULT_DET_EPSILON, None)
    }

    /// Evaluates the collapse cost and target position for edge `(v0, v1)`.
    ///
    /// First attempts to solve the combined quadric's optimal stationary point. If the system is
    /// singular (determinant magnitude `<= det_epsilon`) or the solved point exceeds
    /// `max_displacement_factor * edge_length` from the edge midpoint, falls back to evaluating
    /// the midpoint and both endpoints, selecting the candidate with the lowest clamped error.
    ///
    /// Returns `None` if either vertex index is out of bounds or `v0 == v1`.
    #[must_use]
    pub fn evaluate_collapse_with_options(
        &self,
        v0: u32,
        v1: u32,
        p0: Vec3,
        p1: Vec3,
        det_epsilon: f64,
        max_displacement_factor: Option<f64>,
    ) -> Option<EdgeCollapseCandidate> {
        if v0 == v1 {
            return None;
        }
        let q0 = self.quadric(v0)?;
        let q1 = self.quadric(v1)?;
        let combined = q0 + q1;

        let mid = (p0 + p1) * 0.5;
        let edge_len = p0.distance(p1) as f64;

        let mut best = EdgeCollapseCandidate {
            v0,
            v1,
            target: mid,
            cost: combined.evaluate_clamped(mid),
            strategy: CollapseStrategy::Midpoint,
        };

        let cost_a = combined.evaluate_clamped(p0);
        if cost_a < best.cost {
            best = EdgeCollapseCandidate {
                v0,
                v1,
                target: p0,
                cost: cost_a,
                strategy: CollapseStrategy::EndpointA,
            };
        }

        let cost_b = combined.evaluate_clamped(p1);
        if cost_b < best.cost {
            best = EdgeCollapseCandidate {
                v0,
                v1,
                target: p1,
                cost: cost_b,
                strategy: CollapseStrategy::EndpointB,
            };
        }

        if let Some(opt_d) = combined.optimal_position(det_epsilon) {
            let within_bound = match max_displacement_factor {
                Some(factor) if factor.is_finite() && factor >= 0.0 => {
                    let dist = opt_d.distance(mid.as_dvec3());
                    dist <= factor * edge_len
                }
                _ => true,
            };
            if within_bound {
                let opt = opt_d.as_vec3();
                if opt.is_finite() {
                    let cost_opt = combined.evaluate_clamped(opt);
                    if cost_opt <= best.cost {
                        best = EdgeCollapseCandidate {
                            v0,
                            v1,
                            target: opt,
                            cost: cost_opt,
                            strategy: CollapseStrategy::Optimal,
                        };
                    }
                }
            }
        }

        Some(best)
    }

    /// Evaluates a slice of candidate edges and returns them sorted ascending by collapse cost.
    #[must_use]
    pub fn rank_edges(
        &self,
        edges: &[(u32, u32)],
        positions: &[Vec3],
    ) -> Vec<EdgeCollapseCandidate> {
        let mut ranked = Vec::with_capacity(edges.len());
        for &(v0, v1) in edges {
            let (Some(&p0), Some(&p1)) = (positions.get(v0 as usize), positions.get(v1 as usize))
            else {
                continue;
            };
            if let Some(candidate) = self.evaluate_collapse(v0, v1, p0, p1) {
                ranked.push(candidate);
            }
        }
        ranked.sort_by(EdgeCollapseCandidate::cmp_cost);
        ranked
    }
}

/// Extracts sorted, deduplicated undirected edges `(min, max)` from a triangle index buffer.
///
/// Degenerate self-edges (`a == b`) and trailing incomplete indices are skipped.
#[must_use]
pub fn extract_unique_edges(indices: &[u32]) -> Vec<(u32, u32)> {
    let mut edges = Vec::with_capacity(indices.len());
    for tri in indices.as_chunks::<3>().0 {
        for &(a, b) in &[(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if a != b {
                edges.push((a.min(b), a.max(b)));
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    edges
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn plane_quadric_evaluates_signed_distance_squared() {
        // Plane z = 2 => 0*x + 0*y + 1*z - 2 = 0
        let q = Quadric::from_plane(0.0, 0.0, 1.0, -2.0);
        assert!(approx_eq(q.evaluate(Vec3::new(3.0, -5.0, 2.0)), 0.0, 1e-12));
        assert!(approx_eq(q.evaluate(Vec3::new(0.0, 0.0, 5.0)), 9.0, 1e-12));
        assert!(approx_eq(q.evaluate(Vec3::new(1.0, 2.0, -1.0)), 9.0, 1e-12));
    }

    #[test]
    fn matrix4_expansion_is_symmetric() {
        let q = Quadric::from_plane(1.0, -2.0, 3.0, -4.0);
        let m = q.to_matrix4();
        for r in 0..4 {
            for c in 0..4 {
                assert_eq!(m[r][c], m[c][r], "mismatch at ({r}, {c})");
            }
        }
    }

    #[test]
    fn quadric_arithmetic_add_sub_scale() {
        let q1 = Quadric::from_plane(1.0, 0.0, 0.0, 0.0);
        let q2 = Quadric::from_plane(0.0, 1.0, 0.0, 0.0);
        let mut sum = q1 + q2;
        assert!(approx_eq(
            sum.evaluate(Vec3::new(3.0, 4.0, 99.0)),
            25.0,
            1e-12
        ));

        sum -= q2;
        assert_eq!(sum, q1);

        let scaled = q1 * 3.0;
        assert!(approx_eq(
            scaled.evaluate(Vec3::new(2.0, 0.0, 0.0)),
            12.0,
            1e-12
        ));

        sum += q2;
        assert_eq!(sum, q1 + q2);
    }

    #[test]
    fn optimal_position_recovers_three_plane_corner() {
        // Intersection of x = 1, y = 2, z = -3
        let q = Quadric::from_plane(1.0, 0.0, 0.0, -1.0)
            + Quadric::from_plane(0.0, 1.0, 0.0, -2.0)
            + Quadric::from_plane(0.0, 0.0, 1.0, 3.0);

        let opt = q
            .optimal_position(DEFAULT_DET_EPSILON)
            .expect("non-singular corner should solve");
        assert!(approx_eq(opt.x, 1.0, 1e-12));
        assert!(approx_eq(opt.y, 2.0, 1e-12));
        assert!(approx_eq(opt.z, -3.0, 1e-12));
        assert!(approx_eq(q.evaluate_dvec3(opt), 0.0, 1e-12));
    }

    #[test]
    fn optimal_position_returns_none_for_singular_single_plane() {
        let q = Quadric::from_plane(0.0, 1.0, 0.0, -1.0);
        assert!(q.optimal_position(DEFAULT_DET_EPSILON).is_none());
    }

    #[test]
    fn degenerate_triangle_and_normal_yield_zero_quadric() {
        let p = Vec3::new(1.0, 2.0, 3.0);
        assert_eq!(Quadric::from_triangle(p, p, p), Quadric::ZERO);
        assert_eq!(
            Quadric::from_triangle(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ),
            Quadric::ZERO
        );
        assert_eq!(Quadric::from_triangle_area_weighted(p, p, p), Quadric::ZERO);
        assert_eq!(Quadric::from_normal_point(Vec3::ZERO, p), Quadric::ZERO);
        assert_eq!(
            Quadric::from_normal_point(Vec3::new(f32::NAN, 0.0, 0.0), p),
            Quadric::ZERO
        );
    }

    #[test]
    fn area_weighted_triangle_scales_with_area() {
        let v0 = Vec3::ZERO;
        let v1 = Vec3::new(2.0, 0.0, 0.0);
        let v2 = Vec3::new(0.0, 3.0, 0.0);
        // Area = 0.5 * 2 * 3 = 3.0
        let unit = Quadric::from_triangle(v0, v1, v2);
        let weighted = Quadric::from_triangle_area_weighted(v0, v1, v2);
        let probe = Vec3::new(0.0, 0.0, 2.0);
        assert!(approx_eq(unit.evaluate(probe), 4.0, 1e-12));
        assert!(approx_eq(weighted.evaluate(probe), 12.0, 1e-12));
    }

    #[test]
    fn boundary_edge_penalizes_off_border_movement() {
        let v0 = Vec3::new(0.0, 0.0, 0.0);
        let v1 = Vec3::new(2.0, 0.0, 0.0);
        let q = Quadric::from_boundary_edge(v0, v1, Vec3::Z, 100.0);
        // Moving along the edge keeps zero error.
        assert!(approx_eq(q.evaluate(Vec3::new(1.0, 0.0, 0.0)), 0.0, 1e-12));
        // Moving perpendicular off the edge in the face plane incurs weighted squared error.
        assert!(approx_eq(
            q.evaluate(Vec3::new(1.0, 1.0, 0.0)),
            100.0,
            1e-12
        ));
        // Non-positive weight produces ZERO.
        assert_eq!(
            Quadric::from_boundary_edge(v0, v1, Vec3::Z, 0.0),
            Quadric::ZERO
        );
    }

    #[test]
    fn coplanar_quad_edge_collapse_has_zero_cost() {
        let positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let indices = vec![0, 1, 2, 0, 2, 3];
        let acc = QuadricAccumulator::from_mesh(&positions, &indices);

        let candidate = acc
            .evaluate_collapse(0, 2, positions[0], positions[2])
            .expect("valid edge");
        assert!(approx_eq(candidate.cost, 0.0, 1e-12));
        assert_eq!(candidate.strategy, CollapseStrategy::Midpoint);
    }

    #[test]
    fn optimal_strategy_preferred_on_corner_merge() {
        let mut acc = QuadricAccumulator::new(2);
        // Vertex 0 lies on x=0 and y=0 planes; vertex 1 lies on z=0 plane.
        // Unique minimum is the origin (0, 0, 0) even though endpoints are elsewhere.
        acc.add_plane(0, 1.0, 0.0, 0.0, 0.0);
        acc.add_plane(0, 0.0, 1.0, 0.0, 0.0);
        acc.add_plane(1, 0.0, 0.0, 1.0, 0.0);

        let p0 = Vec3::new(0.0, 0.0, 1.0);
        let p1 = Vec3::new(1.0, 1.0, 0.0);
        let c = acc.evaluate_collapse(0, 1, p0, p1).expect("valid edge");
        assert_eq!(c.strategy, CollapseStrategy::Optimal);
        assert!(c.target.distance(Vec3::ZERO) < 1e-5);
        assert!(approx_eq(c.cost, 0.0, 1e-12));
    }

    #[test]
    fn displacement_limit_falls_back_from_distant_optimal() {
        let mut acc = QuadricAccumulator::new(2);
        // Optimal point is (10, 0, 0), far from edge between (0,0,0) and (0,1,0).
        acc.add_plane(0, 1.0, 0.0, 0.0, -10.0);
        acc.add_plane(0, 0.0, 1.0, 0.0, 0.0);
        acc.add_plane(1, 0.0, 0.0, 1.0, 0.0);

        let p0 = Vec3::new(0.0, 0.0, 0.0);
        let p1 = Vec3::new(0.0, 1.0, 0.0);
        let c = acc
            .evaluate_collapse_with_options(0, 1, p0, p1, DEFAULT_DET_EPSILON, Some(2.0))
            .expect("valid edge");
        assert_ne!(c.strategy, CollapseStrategy::Optimal);
        assert!(c.cost > 0.0);
    }

    #[test]
    fn merge_vertices_accumulates_and_clears_removed() {
        let mut acc = QuadricAccumulator::new(3);
        acc.add_plane(0, 1.0, 0.0, 0.0, 0.0);
        acc.add_plane(1, 0.0, 1.0, 0.0, 0.0);

        let merged = acc.merge_vertices(0, 1).expect("in-bounds merge");
        assert_eq!(acc.quadric(0), Some(merged));
        assert_eq!(acc.quadric(1), Some(Quadric::ZERO));
        assert!(approx_eq(
            merged.evaluate(Vec3::new(3.0, 4.0, 0.0)),
            25.0,
            1e-12
        ));

        // Self-merge is a no-op.
        assert_eq!(acc.merge_vertices(0, 0), Some(merged));
        // Out-of-bounds merge returns None.
        assert!(acc.merge_vertices(0, 99).is_none());
    }

    #[test]
    fn rank_edges_sorts_ascending_and_skips_invalid() {
        let positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        ];
        let indices = vec![0, 1, 2, 1, 3, 2];
        let mut acc = QuadricAccumulator::from_mesh(&positions, &indices);
        // Add a strong orthogonal constraint on vertex 3 so edges touching 3 cost more.
        acc.add_plane(3, 10.0, 0.0, 0.0, -50.0);

        let edges = extract_unique_edges(&indices);
        assert_eq!(edges.len(), 5);

        let mut query = edges.clone();
        query.push((0, 0)); // self-edge ignored
        query.push((0, 99)); // out-of-bounds ignored

        let ranked = acc.rank_edges(&query, &positions);
        assert_eq!(ranked.len(), 5);
        for pair in ranked.windows(2) {
            assert!(pair[0].cost <= pair[1].cost);
        }
        assert!(approx_eq(ranked[0].cost, 0.0, 1e-12));
    }

    #[test]
    fn serde_round_trip_preserves_accumulator() {
        let mut acc = QuadricAccumulator::new(2);
        acc.add_plane(0, 0.6, 0.8, 0.0, -1.5);
        acc.add_plane(1, 0.0, 0.0, 1.0, 2.0);

        let json = serde_json::to_string(&acc).expect("serialize");
        let decoded: QuadricAccumulator = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded.quadric(0), acc.quadric(0));
        assert_eq!(decoded.quadric(1), acc.quadric(1));
    }
}
