//! Immediate-mode 3D debug line batcher for lines, AABBs, spheres, frustums, and arrows.
//!
//! Vertices are stored as line-list pairs (`PrimitiveTopology::LineList`): every consecutive
//! pair of [`DebugVertex`] values forms one segment. The batch enforces an even vertex cap
//! so partial line segments are never emitted.

use glam::{Mat4, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Default maximum vertex count for [`DebugDrawBatch`] (32,768 line segments).
pub const DEFAULT_MAX_VERTICES: usize = 65_536;

/// Default segment count per great circle when drawing spheres with [`DebugDrawBatch::sphere`].
pub const DEFAULT_SPHERE_SEGMENTS: usize = 16;

/// Edge index pairs for an 8-corner box or frustum where `0..4` is the first ring and `4..8` is the second.
const BOX_EDGE_INDICES: [(usize, usize); 12] = [
    (0, 1),
    (1, 2),
    (2, 3),
    (3, 0),
    (4, 5),
    (5, 6),
    (6, 7),
    (7, 4),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// NDC cube corners for WebGPU/Vulkan depth range `z in [0, 1]`.
const NDC_FRUSTUM_CORNERS: [Vec3; 8] = [
    Vec3::new(-1.0, -1.0, 0.0),
    Vec3::new(1.0, -1.0, 0.0),
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(-1.0, 1.0, 0.0),
    Vec3::new(-1.0, -1.0, 1.0),
    Vec3::new(1.0, -1.0, 1.0),
    Vec3::new(1.0, 1.0, 1.0),
    Vec3::new(-1.0, 1.0, 1.0),
];

/// A single vertex for immediate-mode 3D debug line rendering.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DebugVertex {
    /// World-space vertex position.
    pub position: [f32; 3],
    /// Linear RGBA color.
    pub color: [f32; 4],
}

impl DebugVertex {
    /// Creates a new debug vertex from raw position and color arrays.
    #[must_use]
    pub const fn new(position: [f32; 3], color: [f32; 4]) -> Self {
        Self { position, color }
    }

    /// Creates a new debug vertex from `glam` vectors.
    #[must_use]
    pub fn from_vec(position: Vec3, color: Vec4) -> Self {
        Self {
            position: position.to_array(),
            color: color.to_array(),
        }
    }

    /// Returns the vertex position as a [`Vec3`].
    #[must_use]
    pub fn position_vec3(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }

    /// Returns the vertex color as a [`Vec4`].
    #[must_use]
    pub fn color_vec4(&self) -> Vec4 {
        Vec4::from_array(self.color)
    }
}

/// Summary statistics for a [`DebugDrawBatch`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugDrawStats {
    /// Current number of vertices in the batch.
    pub vertex_count: usize,
    /// Current number of complete line segments in the batch.
    pub line_count: usize,
    /// Configured maximum number of vertices (always even).
    pub max_vertices: usize,
    /// Number of line segments dropped since the last [`DebugDrawBatch::clear`] due to capping or invalid input.
    pub dropped_lines: usize,
}

/// CPU-side immediate-mode 3D debug line vertex batcher with a hard vertex cap.
#[derive(Clone, Debug)]
pub struct DebugDrawBatch {
    vertices: Vec<DebugVertex>,
    max_vertices: usize,
    dropped_lines: usize,
}

impl Default for DebugDrawBatch {
    fn default() -> Self {
        Self::with_default_cap()
    }
}

impl DebugDrawBatch {
    /// Creates a new empty batch with the given vertex cap.
    ///
    /// Odd values of `max_vertices` are rounded down to the nearest even number
    /// so every vertex belongs to a complete line segment pair.
    #[must_use]
    pub fn new(max_vertices: usize) -> Self {
        Self {
            vertices: Vec::new(),
            max_vertices: max_vertices & !1,
            dropped_lines: 0,
        }
    }

    /// Creates a new empty batch using [`DEFAULT_MAX_VERTICES`].
    #[must_use]
    pub fn with_default_cap() -> Self {
        Self::new(DEFAULT_MAX_VERTICES)
    }

    /// Removes all queued vertices and resets [`Self::dropped_lines`] to zero.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.dropped_lines = 0;
    }

    /// Returns the queued line-list vertices.
    #[must_use]
    pub fn vertices(&self) -> &[DebugVertex] {
        &self.vertices
    }

    /// Returns the current number of queued vertices.
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Returns the current number of complete line segments (`vertex_count / 2`).
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.vertices.len() / 2
    }

    /// Returns the configured maximum vertex count (always even).
    #[must_use]
    pub fn max_vertices(&self) -> usize {
        self.max_vertices
    }

    /// Returns how many line segments were dropped since creation or the last [`Self::clear`].
    #[must_use]
    pub fn dropped_lines(&self) -> usize {
        self.dropped_lines
    }

    /// Returns how many additional line segments fit before hitting the vertex cap.
    #[must_use]
    pub fn remaining_lines(&self) -> usize {
        self.max_vertices.saturating_sub(self.vertices.len()) / 2
    }

    /// Returns `true` if no vertices are currently queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    /// Returns `true` if no additional line segment can fit in the batch.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.vertices.len() + 2 > self.max_vertices
    }

    /// Returns a snapshot of batch counts and cap statistics.
    #[must_use]
    pub fn stats(&self) -> DebugDrawStats {
        DebugDrawStats {
            vertex_count: self.vertex_count(),
            line_count: self.line_count(),
            max_vertices: self.max_vertices,
            dropped_lines: self.dropped_lines,
        }
    }

    /// Updates the vertex cap (rounded down to even).
    ///
    /// If the new cap is smaller than the current vertex count, queued vertices
    /// are truncated to the new cap while keeping line pairs intact.
    pub fn set_max_vertices(&mut self, max_vertices: usize) {
        let aligned = max_vertices & !1;
        self.max_vertices = aligned;
        if self.vertices.len() > aligned {
            self.vertices.truncate(aligned);
        }
    }

    /// Appends a single line segment from `start` to `end`.
    ///
    /// Returns `false` (and increments [`Self::dropped_lines`]) if either endpoint
    /// is non-finite or if adding the line would exceed the vertex cap.
    pub fn line(&mut self, start: Vec3, end: Vec3, color: Vec4) -> bool {
        if !start.is_finite() || !end.is_finite() || self.vertices.len() + 2 > self.max_vertices {
            self.dropped_lines += 1;
            return false;
        }
        self.vertices.push(DebugVertex::from_vec(start, color));
        self.vertices.push(DebugVertex::from_vec(end, color));
        true
    }

    /// Appends a connected sequence of line segments through `points`.
    ///
    /// When `closed` is `true` and there are at least 2 points, a closing segment
    /// connects the last point back to the first.
    /// Returns `true` if all segments were emitted, or `false` if any segment was dropped.
    pub fn polyline(&mut self, points: &[Vec3], closed: bool, color: Vec4) -> bool {
        if points.len() < 2 {
            return true;
        }
        let mut all_ok = true;
        for pair in points.windows(2) {
            all_ok &= self.line(pair[0], pair[1], color);
        }
        if closed {
            all_ok &= self.line(points[points.len() - 1], points[0], color);
        }
        all_ok
    }

    /// Appends the 12 wireframe edges of an axis-aligned bounding box.
    ///
    /// Component-wise min/max are normalized automatically if bounds are swapped.
    /// Returns `false` if either bound is non-finite or if any edge is dropped.
    pub fn aabb(&mut self, min: Vec3, max: Vec3, color: Vec4) -> bool {
        if !min.is_finite() || !max.is_finite() {
            return false;
        }
        let lo = min.min(max);
        let hi = min.max(max);
        let corners = [
            Vec3::new(lo.x, lo.y, lo.z),
            Vec3::new(hi.x, lo.y, lo.z),
            Vec3::new(hi.x, hi.y, lo.z),
            Vec3::new(lo.x, hi.y, lo.z),
            Vec3::new(lo.x, lo.y, hi.z),
            Vec3::new(hi.x, lo.y, hi.z),
            Vec3::new(hi.x, hi.y, hi.z),
            Vec3::new(lo.x, hi.y, hi.z),
        ];
        self.emit_box_edges(&corners, color)
    }

    /// Appends a wireframe sphere made of three orthogonal great circles (XY, XZ, YZ).
    ///
    /// `segments` is clamped to a minimum of 3 per circle.
    /// Returns `false` if `center` is non-finite, `radius` is non-positive or non-finite,
    /// or if any segment is dropped due to the vertex cap.
    pub fn sphere(&mut self, center: Vec3, radius: f32, segments: usize, color: Vec4) -> bool {
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return false;
        }
        let segs = segments.max(3);
        let step = std::f32::consts::TAU / segs as f32;
        let mut all_ok = true;

        for i in 0..segs {
            let a0 = i as f32 * step;
            let a1 = if i + 1 == segs {
                0.0
            } else {
                (i + 1) as f32 * step
            };
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();

            // XY plane circle.
            all_ok &= self.line(
                center + Vec3::new(c0 * radius, s0 * radius, 0.0),
                center + Vec3::new(c1 * radius, s1 * radius, 0.0),
                color,
            );
            // XZ plane circle.
            all_ok &= self.line(
                center + Vec3::new(c0 * radius, 0.0, s0 * radius),
                center + Vec3::new(c1 * radius, 0.0, s1 * radius),
                color,
            );
            // YZ plane circle.
            all_ok &= self.line(
                center + Vec3::new(0.0, c0 * radius, s0 * radius),
                center + Vec3::new(0.0, c1 * radius, s1 * radius),
                color,
            );
        }

        all_ok
    }

    /// Appends the 12 wireframe edges of a frustum from its 8 world-space corners.
    ///
    /// Indices `0..4` form the near plane ring and indices `4..8` form the matching far plane ring.
    /// Returns `false` if any corner is non-finite or if any edge is dropped.
    pub fn frustum_corners(&mut self, corners: &[Vec3; 8], color: Vec4) -> bool {
        if corners.iter().any(|c| !c.is_finite()) {
            return false;
        }
        self.emit_box_edges(corners, color)
    }

    /// Appends the 12 wireframe edges of a view-projection frustum.
    ///
    /// Unprojects the 8 NDC corners for WebGPU/Vulkan depth range `z in [0, 1]`.
    /// Returns `false` if `view_proj` is singular/non-finite or if any edge is dropped.
    pub fn frustum(&mut self, view_proj: Mat4, color: Vec4) -> bool {
        let det = view_proj.determinant();
        if !det.is_finite() || det.abs() < 1e-12 {
            return false;
        }
        let inv = view_proj.inverse();
        let mut corners = [Vec3::ZERO; 8];
        for (slot, ndc) in corners.iter_mut().zip(NDC_FRUSTUM_CORNERS) {
            let world = inv * ndc.extend(1.0);
            if !world.is_finite() || world.w.abs() < 1e-12 {
                return false;
            }
            *slot = world.truncate() / world.w;
        }
        self.frustum_corners(&corners, color)
    }

    /// Appends a 3D arrow consisting of a shaft line and 4 arrowhead fins.
    ///
    /// `head_length` is clamped to the shaft length. If `head_length <= 0.0`,
    /// only the shaft line is emitted.
    /// Returns `false` if endpoints are non-finite, the shaft is degenerate, or any line is dropped.
    pub fn arrow(&mut self, start: Vec3, end: Vec3, head_length: f32, color: Vec4) -> bool {
        if !start.is_finite() || !end.is_finite() || !head_length.is_finite() {
            return false;
        }
        let delta = end - start;
        let len = delta.length();
        if !len.is_finite() || len <= 1e-6 {
            return false;
        }

        let mut all_ok = self.line(start, end, color);
        if head_length <= 0.0 {
            return all_ok;
        }

        let dir = delta / len;
        let head_len = head_length.min(len);
        let head_radius = head_len * 0.35;
        let base = end - dir * head_len;

        let ref_axis = if dir.y.abs() < 0.99 { Vec3::Y } else { Vec3::X };
        let side = dir.cross(ref_axis).normalize();
        let up = side.cross(dir).normalize();

        all_ok &= self.line(end, base + side * head_radius, color);
        all_ok &= self.line(end, base - side * head_radius, color);
        all_ok &= self.line(end, base + up * head_radius, color);
        all_ok &= self.line(end, base - up * head_radius, color);

        all_ok
    }

    /// Appends RGB coordinate axes (`+X` red, `+Y` green, `+Z` blue) rooted at `origin`.
    pub fn axes(&mut self, origin: Vec3, scale: f32) -> bool {
        if !origin.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return false;
        }
        let mut all_ok = true;
        all_ok &= self.line(
            origin,
            origin + Vec3::X * scale,
            Vec4::new(1.0, 0.0, 0.0, 1.0),
        );
        all_ok &= self.line(
            origin,
            origin + Vec3::Y * scale,
            Vec4::new(0.0, 1.0, 0.0, 1.0),
        );
        all_ok &= self.line(
            origin,
            origin + Vec3::Z * scale,
            Vec4::new(0.0, 0.0, 1.0, 1.0),
        );
        all_ok
    }

    fn emit_box_edges(&mut self, corners: &[Vec3; 8], color: Vec4) -> bool {
        let mut all_ok = true;
        for (a, b) in BOX_EDGE_INDICES {
            all_ok &= self.line(corners[a], corners[b], color);
        }
        all_ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Vec4 = Vec4::ONE;

    #[test]
    fn default_batch_is_empty_and_even_capped() {
        let batch = DebugDrawBatch::default();
        assert!(batch.is_empty());
        assert!(!batch.is_full());
        assert_eq!(batch.vertex_count(), 0);
        assert_eq!(batch.line_count(), 0);
        assert_eq!(batch.dropped_lines(), 0);
        assert_eq!(batch.max_vertices(), DEFAULT_MAX_VERTICES);
        assert_eq!(batch.remaining_lines(), DEFAULT_MAX_VERTICES / 2);
    }

    #[test]
    fn odd_cap_rounds_down_to_even() {
        let batch = DebugDrawBatch::new(5);
        assert_eq!(batch.max_vertices(), 4);
        assert_eq!(batch.remaining_lines(), 2);
    }

    #[test]
    fn zero_cap_drops_every_line() {
        let mut batch = DebugDrawBatch::new(0);
        assert!(batch.is_full());
        assert!(!batch.line(Vec3::ZERO, Vec3::X, WHITE));
        assert_eq!(batch.vertex_count(), 0);
        assert_eq!(batch.dropped_lines(), 1);
    }

    #[test]
    fn cap_enforces_exact_limit_and_clear_resets() {
        let mut batch = DebugDrawBatch::new(4);
        assert!(batch.line(Vec3::ZERO, Vec3::X, WHITE));
        assert!(batch.line(Vec3::ZERO, Vec3::Y, WHITE));
        assert!(batch.is_full());
        assert!(!batch.line(Vec3::ZERO, Vec3::Z, WHITE));
        assert_eq!(batch.vertex_count(), 4);
        assert_eq!(batch.line_count(), 2);
        assert_eq!(batch.dropped_lines(), 1);

        let stats = batch.stats();
        assert_eq!(
            stats,
            DebugDrawStats {
                vertex_count: 4,
                line_count: 2,
                max_vertices: 4,
                dropped_lines: 1,
            }
        );

        batch.clear();
        assert!(batch.is_empty());
        assert_eq!(batch.dropped_lines(), 0);
        assert_eq!(batch.remaining_lines(), 2);
    }

    #[test]
    fn set_max_vertices_truncates_to_even_boundary() {
        let mut batch = DebugDrawBatch::new(20);
        for i in 0..5 {
            assert!(batch.line(Vec3::new(i as f32, 0.0, 0.0), Vec3::Y, WHITE));
        }
        assert_eq!(batch.vertex_count(), 10);

        batch.set_max_vertices(7);
        assert_eq!(batch.max_vertices(), 6);
        assert_eq!(batch.vertex_count(), 6);
        assert_eq!(batch.line_count(), 3);
    }

    #[test]
    fn rejects_non_finite_line_endpoints() {
        let mut batch = DebugDrawBatch::new(16);
        assert!(!batch.line(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::X, WHITE));
        assert!(!batch.line(Vec3::ZERO, Vec3::new(f32::INFINITY, 0.0, 0.0), WHITE));
        assert_eq!(batch.vertex_count(), 0);
        assert_eq!(batch.dropped_lines(), 2);
    }

    #[test]
    fn polyline_open_closed_and_short_slices() {
        let mut batch = DebugDrawBatch::new(32);
        assert!(batch.polyline(&[], true, WHITE));
        assert!(batch.polyline(&[Vec3::ZERO], true, WHITE));
        assert_eq!(batch.line_count(), 0);

        let pts = [Vec3::ZERO, Vec3::X, Vec3::Y];
        assert!(batch.polyline(&pts, false, WHITE));
        assert_eq!(batch.line_count(), 2);

        batch.clear();
        assert!(batch.polyline(&pts, true, WHITE));
        assert_eq!(batch.line_count(), 3);
    }

    #[test]
    fn aabb_emits_twelve_edges_and_normalizes_bounds() {
        let mut ordered = DebugDrawBatch::new(64);
        let mut swapped = DebugDrawBatch::new(64);
        let lo = Vec3::new(-1.0, -2.0, -3.0);
        let hi = Vec3::new(4.0, 5.0, 6.0);

        assert!(ordered.aabb(lo, hi, WHITE));
        assert!(swapped.aabb(hi, lo, WHITE));
        assert_eq!(ordered.line_count(), 12);
        assert_eq!(ordered.vertex_count(), 24);
        assert_eq!(ordered.vertices(), swapped.vertices());
    }

    #[test]
    fn aabb_partial_cap_keeps_even_vertices() {
        let mut batch = DebugDrawBatch::new(8); // 4 lines max
        assert!(!batch.aabb(Vec3::ZERO, Vec3::ONE, WHITE));
        assert_eq!(batch.line_count(), 4);
        assert_eq!(batch.vertex_count(), 8);
        assert_eq!(batch.dropped_lines(), 8);
    }

    #[test]
    fn sphere_emits_three_great_circles_and_validates_inputs() {
        let mut batch = DebugDrawBatch::new(256);
        assert!(!batch.sphere(Vec3::ZERO, 0.0, 8, WHITE));
        assert!(!batch.sphere(Vec3::ZERO, -2.0, 8, WHITE));
        assert!(!batch.sphere(Vec3::new(f32::NAN, 0.0, 0.0), 1.0, 8, WHITE));
        assert_eq!(batch.line_count(), 0);

        // segments < 3 clamps to 3 per circle -> 9 lines total.
        assert!(batch.sphere(Vec3::ZERO, 1.0, 1, WHITE));
        assert_eq!(batch.line_count(), 9);

        batch.clear();
        assert!(batch.sphere(
            Vec3::new(1.0, 2.0, 3.0),
            2.5,
            DEFAULT_SPHERE_SEGMENTS,
            WHITE
        ));
        assert_eq!(batch.line_count(), 3 * DEFAULT_SPHERE_SEGMENTS);
        assert!(
            batch
                .vertices()
                .iter()
                .all(|v| v.position_vec3().is_finite())
        );
    }

    #[test]
    fn frustum_unprojects_perspective_and_rejects_singular() {
        let mut batch = DebugDrawBatch::new(64);
        assert!(!batch.frustum(Mat4::ZERO, WHITE));
        assert_eq!(batch.line_count(), 0);

        let proj = Mat4::perspective_rh(60_f32.to_radians(), 16.0 / 9.0, 0.5, 100.0);
        let view = Mat4::look_at_rh(Vec3::new(0.0, 2.0, 5.0), Vec3::ZERO, Vec3::Y);
        assert!(batch.frustum(proj * view, WHITE));
        assert_eq!(batch.line_count(), 12);
        assert!(
            batch
                .vertices()
                .iter()
                .all(|v| v.position_vec3().is_finite())
        );
    }

    #[test]
    fn arrow_handles_y_axis_and_clamps_head_length() {
        let mut batch = DebugDrawBatch::new(64);
        assert!(!batch.arrow(Vec3::ZERO, Vec3::ZERO, 0.2, WHITE));
        assert_eq!(batch.line_count(), 0);

        // Straight up along +Y exercises the alternate reference axis.
        assert!(batch.arrow(Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0), 5.0, WHITE));
        assert_eq!(batch.line_count(), 5);
        assert!(
            batch
                .vertices()
                .iter()
                .all(|v| v.position_vec3().is_finite())
        );

        batch.clear();
        // Zero head length emits only the shaft.
        assert!(batch.arrow(Vec3::ZERO, Vec3::X, 0.0, WHITE));
        assert_eq!(batch.line_count(), 1);
    }

    #[test]
    fn axes_emits_three_colored_basis_lines() {
        let mut batch = DebugDrawBatch::new(16);
        assert!(!batch.axes(Vec3::ZERO, 0.0));
        assert!(batch.axes(Vec3::new(1.0, 2.0, 3.0), 2.0));
        assert_eq!(batch.line_count(), 3);
        assert_eq!(batch.vertices()[0].color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(batch.vertices()[2].color, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(batch.vertices()[4].color, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn vertex_and_stats_serde_round_trip() {
        let v = DebugVertex::from_vec(Vec3::new(1.0, 2.0, 3.0), Vec4::new(0.25, 0.5, 0.75, 1.0));
        let json = serde_json::to_string(&v).expect("serialize DebugVertex");
        let back: DebugVertex = serde_json::from_str(&json).expect("deserialize DebugVertex");
        assert_eq!(v, back);

        let stats = DebugDrawStats {
            vertex_count: 10,
            line_count: 5,
            max_vertices: 100,
            dropped_lines: 2,
        };
        let stats_json = serde_json::to_string(&stats).expect("serialize DebugDrawStats");
        let stats_back: DebugDrawStats =
            serde_json::from_str(&stats_json).expect("deserialize DebugDrawStats");
        assert_eq!(stats, stats_back);
    }
}
