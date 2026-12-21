//! Extrudes 2D cross-section profiles along 3D cubic Bézier curves using
//! rotation-minimizing (parallel-transport) frames to construct road, pipe,
//! rail, and ribbon triangle meshes.
//!
//! Coordinate convention:
//! Each [`TransportFrame`] forms a right-handed orthonormal basis
//! `(normal, binormal, tangent)` where:
//! - `tangent` (`T`) points forward along the curve.
//! - `binormal` (`B`) is the profile's local `+Y` (up) axis.
//! - `normal` (`N = B × T`) is the profile's local `+X` (right) axis.
//!
//! Counter-clockwise closed profiles and right-to-left open ribbons produce
//! outward/upward-facing counter-clockwise triangles.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

const EPSILON: f32 = 1e-6;

/// A 3D cubic Bézier curve segment defined by four control points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CubicCurve3D {
    pub p0: Vec3,
    pub p1: Vec3,
    pub p2: Vec3,
    pub p3: Vec3,
}

impl CubicCurve3D {
    /// Creates a cubic Bézier curve from start (`p0`), handles (`p1`, `p2`), and end (`p3`).
    #[inline]
    pub const fn new(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3) -> Self {
        Self { p0, p1, p2, p3 }
    }

    /// Creates a straight-line cubic Bézier curve from `start` to `end`.
    #[inline]
    pub fn line(start: Vec3, end: Vec3) -> Self {
        Self {
            p0: start,
            p1: start.lerp(end, 1.0 / 3.0),
            p2: start.lerp(end, 2.0 / 3.0),
            p3: end,
        }
    }

    /// Converts a uniform Catmull-Rom span `(p0, p1, p2, p3)` interpolating from
    /// `p1` to `p2` into an equivalent cubic Bézier curve.
    #[inline]
    pub fn from_catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3) -> Self {
        Self {
            p0: p1,
            p1: p1 + (p2 - p0) / 6.0,
            p2: p2 - (p3 - p1) / 6.0,
            p3: p2,
        }
    }

    /// Evaluates the position `B(t)` for `t` clamped to `[0, 1]`.
    #[inline]
    pub fn position(&self, t: f32) -> Vec3 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        let u2 = u * u;
        let t2 = t * t;
        self.p0 * (u2 * u)
            + self.p1 * (3.0 * u2 * t)
            + self.p2 * (3.0 * u * t2)
            + self.p3 * (t2 * t)
    }

    /// Evaluates the first derivative `B'(t)` for `t` clamped to `[0, 1]`.
    #[inline]
    pub fn derivative(&self, t: f32) -> Vec3 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        (self.p1 - self.p0) * (3.0 * u * u)
            + (self.p2 - self.p1) * (6.0 * u * t)
            + (self.p3 - self.p2) * (3.0 * t * t)
    }

    /// Evaluates the unit tangent vector at `t`, or `Vec3::ZERO` if degenerate.
    #[inline]
    pub fn tangent(&self, t: f32) -> Vec3 {
        let d = self.derivative(t);
        normalize_or_zero(d)
    }

    /// Approximates the curve arc length using uniform chord subdivision.
    pub fn approx_length(&self, subdivisions: usize) -> f32 {
        let steps = subdivisions.max(1);
        let mut prev = self.position(0.0);
        let mut total = 0.0_f32;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let curr = self.position(t);
            total += prev.distance(curr);
            prev = curr;
        }
        total
    }
}

/// An orthonormal parallel-transport frame sampled along a 3D curve.
///
/// The basis `(normal, binormal, tangent)` is right-handed:
/// `normal × binormal = tangent`, `binormal × tangent = normal`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TransportFrame {
    /// World-space position on the curve.
    pub position: Vec3,
    /// Unit forward tangent vector along the curve.
    pub tangent: Vec3,
    /// Unit local `+X` axis (right) perpendicular to `tangent`.
    pub normal: Vec3,
    /// Unit local `+Y` axis (up) perpendicular to `tangent` and `normal`.
    pub binormal: Vec3,
    /// Cumulative arc length from the start of the curve.
    pub distance: f32,
    /// Parameter `t` in `[0, 1]` along the sampled curve or chain.
    pub t: f32,
}

impl TransportFrame {
    /// Transforms a 2D profile point `(x, y)` into world space using optional scaling.
    #[inline]
    pub fn transform_point(&self, p: Vec2, scale: Vec2) -> Vec3 {
        self.position + self.normal * (p.x * scale.x) + self.binormal * (p.y * scale.y)
    }

    /// Transforms a 2D profile normal `(nx, ny)` into a normalized world-space normal,
    /// accounting for non-uniform cross-section scaling.
    #[inline]
    pub fn transform_normal(&self, n: Vec2, scale: Vec2) -> Vec3 {
        let sx = if scale.x.abs() > EPSILON {
            1.0 / scale.x
        } else {
            1.0
        };
        let sy = if scale.y.abs() > EPSILON {
            1.0 / scale.y
        } else {
            1.0
        };
        let world = self.normal * (n.x * sx) + self.binormal * (n.y * sy);
        normalize_or_zero(world)
    }

    /// Returns a copy of this frame rotated around `tangent` by `angle` radians.
    #[inline]
    pub fn with_twist(self, angle: f32) -> Self {
        if angle.abs() <= EPSILON {
            return self;
        }
        let (s, c) = angle.sin_cos();
        let normal = normalize_or_zero(self.normal * c + self.binormal * s);
        let binormal = normalize_or_zero(self.tangent.cross(normal));
        Self {
            normal,
            binormal,
            ..self
        }
    }
}

/// Computes rotation-minimizing (parallel-transport) frames along a single cubic curve
/// using the double-reflection method of Wang et al. (2008).
pub fn compute_parallel_transport_frames(
    curve: &CubicCurve3D,
    segments: usize,
    initial_up: Vec3,
    twist_radians: f32,
) -> Vec<TransportFrame> {
    let segs = segments.max(1);
    let mut positions = Vec::with_capacity(segs + 1);
    let mut tangents = Vec::with_capacity(segs + 1);

    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        positions.push(curve.position(t));
        tangents.push(curve.tangent(t));
    }

    // Repair any zero-length endpoint/interior tangents using neighboring chords.
    fill_degenerate_tangents(&positions, &mut tangents);

    build_frames_from_samples(&positions, &tangents, initial_up, twist_radians)
}

/// Computes continuous parallel-transport frames across a chain of cubic curves.
///
/// Adjacent curves share their boundary sample so frames do not twist or duplicate
/// across segment joins.
pub fn compute_chain_frames(
    curves: &[CubicCurve3D],
    segments_per_curve: usize,
    initial_up: Vec3,
    twist_radians: f32,
) -> Vec<TransportFrame> {
    if curves.is_empty() {
        return Vec::new();
    }
    let segs = segments_per_curve.max(1);
    let total_samples = curves.len() * segs + 1;
    let mut positions = Vec::with_capacity(total_samples);
    let mut tangents = Vec::with_capacity(total_samples);

    for (curve_idx, curve) in curves.iter().enumerate() {
        let start = if curve_idx == 0 { 0 } else { 1 };
        for i in start..=segs {
            let t = i as f32 / segs as f32;
            positions.push(curve.position(t));
            tangents.push(curve.tangent(t));
        }
    }

    fill_degenerate_tangents(&positions, &mut tangents);
    build_frames_from_samples(&positions, &tangents, initial_up, twist_radians)
}

fn fill_degenerate_tangents(positions: &[Vec3], tangents: &mut [Vec3]) {
    let n = positions.len();
    if n == 0 {
        return;
    }
    for i in 0..n {
        if tangents[i].length_squared() > EPSILON * EPSILON {
            continue;
        }
        let dir = if i + 1 < n {
            positions[i + 1] - positions[i]
        } else if i > 0 {
            positions[i] - positions[i - 1]
        } else {
            Vec3::Z
        };
        let norm = normalize_or_zero(dir);
        tangents[i] = if norm.length_squared() > EPSILON * EPSILON {
            norm
        } else if i > 0 {
            tangents[i - 1]
        } else {
            Vec3::Z
        };
    }
}

fn build_frames_from_samples(
    positions: &[Vec3],
    tangents: &[Vec3],
    initial_up: Vec3,
    twist_radians: f32,
) -> Vec<TransportFrame> {
    let n = positions.len();
    if n == 0 {
        return Vec::new();
    }

    let t0 = tangents[0];
    let up_hint = if initial_up.length_squared() > EPSILON * EPSILON {
        initial_up.normalize()
    } else {
        Vec3::Y
    };
    let ref_up = if t0.dot(up_hint).abs() > 0.99 {
        if t0.dot(Vec3::X).abs() > 0.9 {
            Vec3::Z
        } else {
            Vec3::X
        }
    } else {
        up_hint
    };

    let mut normal = normalize_or_zero(ref_up.cross(t0));
    if normal.length_squared() <= EPSILON * EPSILON {
        normal = Vec3::X;
    }
    let mut binormal = normalize_or_zero(t0.cross(normal));

    let mut frames = Vec::with_capacity(n);
    let mut distance = 0.0_f32;
    frames.push(TransportFrame {
        position: positions[0],
        tangent: t0,
        normal,
        binormal,
        distance: 0.0,
        t: 0.0,
    });

    // Double-reflection RMF propagation (Wang et al., 2008).
    for i in 1..n {
        let p_prev = positions[i - 1];
        let p_curr = positions[i];
        let t_prev = tangents[i - 1];
        let t_curr = tangents[i];

        let v1 = p_curr - p_prev;
        distance += v1.length();
        let c1 = v1.dot(v1);

        let (r_l, t_l) = if c1 > EPSILON * EPSILON {
            let r_l = normal - v1 * (2.0 * v1.dot(normal) / c1);
            let t_l = t_prev - v1 * (2.0 * v1.dot(t_prev) / c1);
            (r_l, t_l)
        } else {
            (normal, t_prev)
        };

        let v2 = t_curr - t_l;
        let c2 = v2.dot(v2);
        let next_n = if c2 > EPSILON * EPSILON {
            r_l - v2 * (2.0 * v2.dot(r_l) / c2)
        } else {
            r_l
        };

        normal = normalize_or_zero(next_n - t_curr * next_n.dot(t_curr));
        if normal.length_squared() <= EPSILON * EPSILON {
            normal = frames[i - 1].normal;
        }
        binormal = normalize_or_zero(t_curr.cross(normal));

        let t = if n > 1 {
            i as f32 / (n - 1) as f32
        } else {
            0.0
        };
        frames.push(TransportFrame {
            position: p_curr,
            tangent: t_curr,
            normal,
            binormal,
            distance,
            t,
        });
    }

    if twist_radians.abs() > EPSILON {
        let total_dist = frames.last().map_or(0.0, |f| f.distance);
        for frame in &mut frames {
            let frac = if total_dist > EPSILON {
                frame.distance / total_dist
            } else {
                frame.t
            };
            *frame = frame.with_twist(twist_radians * frac);
        }
    }

    frames
}

/// A single vertex in a 2D cross-section profile.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProfileVertex {
    /// Local 2D position `(x = right/normal, y = up/binormal)`.
    pub position: Vec2,
    /// Unit outward 2D normal at this vertex.
    pub normal: Vec2,
    /// Normalized U coordinate along the profile perimeter in `[0, 1]`.
    pub u: f32,
}

/// A 2D cross-section profile extruded along a 3D curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile2D {
    pub vertices: Vec<ProfileVertex>,
    /// When `true`, the last vertex connects back to the first vertex.
    pub closed: bool,
}

impl Profile2D {
    /// Builds a profile from ordered 2D points, computing arc-length U coordinates
    /// and smooth averaged outward normals.
    ///
    /// For closed profiles, counter-clockwise winding yields outward normals.
    /// For open profiles, right-to-left ordering (`+X` to `-X`) yields `+Y` (up) normals.
    pub fn from_points(points: &[Vec2], closed: bool) -> Self {
        let count = points.len();
        if count < 2 {
            let vertices = points
                .iter()
                .map(|&position| ProfileVertex {
                    position,
                    normal: Vec2::Y,
                    u: 0.0,
                })
                .collect();
            return Self { vertices, closed };
        }

        let seg_count = if closed { count } else { count - 1 };
        let mut seg_normals = Vec::with_capacity(seg_count);
        let mut cum_lengths = Vec::with_capacity(count);
        cum_lengths.push(0.0_f32);

        let mut total_len = 0.0_f32;
        for i in 0..seg_count {
            let a = points[i];
            let b = points[(i + 1) % count];
            let d = b - a;
            let len = d.length();
            total_len += len;
            if i + 1 < count {
                cum_lengths.push(total_len);
            }
            // Outward normal for (dx, dy) in (N, B) basis: (dy, -dx).
            let n = if len > EPSILON {
                Vec2::new(d.y / len, -d.x / len)
            } else {
                Vec2::Y
            };
            seg_normals.push(n);
        }

        let inv_len = if total_len > EPSILON {
            1.0 / total_len
        } else {
            0.0
        };

        let mut vertices = Vec::with_capacity(count);
        for i in 0..count {
            let normal = if closed {
                let prev = seg_normals[(i + seg_count - 1) % seg_count];
                let next = seg_normals[i];
                normalize_vec2_or(prev + next, next)
            } else if i == 0 {
                seg_normals[0]
            } else if i == count - 1 {
                seg_normals[seg_count - 1]
            } else {
                let prev = seg_normals[i - 1];
                let next = seg_normals[i];
                normalize_vec2_or(prev + next, next)
            };

            vertices.push(ProfileVertex {
                position: points[i],
                normal,
                u: cum_lengths[i] * inv_len,
            });
        }

        Self { vertices, closed }
    }

    /// Creates a flat open ribbon profile of the given width facing local `+Y` (up).
    pub fn ribbon(width: f32) -> Self {
        let half = width.max(0.0) * 0.5;
        Self::from_points(&[Vec2::new(half, 0.0), Vec2::new(-half, 0.0)], false)
    }

    /// Creates a closed circular pipe cross-section centered at the origin.
    pub fn pipe(radius: f32, radial_segments: usize) -> Self {
        let r = radius.max(EPSILON);
        let segs = radial_segments.max(3);
        let mut vertices = Vec::with_capacity(segs);
        for i in 0..segs {
            let u = i as f32 / segs as f32;
            let angle = u * TAU;
            let (s, c) = angle.sin_cos();
            let normal = Vec2::new(c, s);
            vertices.push(ProfileVertex {
                position: normal * r,
                normal,
                u,
            });
        }
        Self {
            vertices,
            closed: true,
        }
    }

    /// Creates a closed road deck profile with optional crown height and slab thickness.
    pub fn road(width: f32, thickness: f32, crown: f32) -> Self {
        let hw = width.max(EPSILON) * 0.5;
        let t = thickness.max(EPSILON);
        let c = crown.max(0.0);
        // Counter-clockwise winding so top faces point +Y and bottom faces point -Y.
        let pts = [
            Vec2::new(-hw, -t),
            Vec2::new(hw, -t),
            Vec2::new(hw, 0.0),
            Vec2::new(0.0, c),
            Vec2::new(-hw, 0.0),
        ];
        Self::from_points(&pts, true)
    }

    /// Creates a closed stylized I-beam / T-rail profile.
    pub fn rail(width: f32, height: f32) -> Self {
        let hw = width.max(EPSILON) * 0.5;
        let h = height.max(EPSILON);
        let base_h = h * 0.18;
        let neck_hw = hw * 0.28;
        let head_bottom = h * 0.72;
        let head_hw = hw * 0.62;

        // Counter-clockwise perimeter starting at bottom-left.
        let pts = [
            Vec2::new(-hw, 0.0),
            Vec2::new(hw, 0.0),
            Vec2::new(hw, base_h),
            Vec2::new(neck_hw, base_h),
            Vec2::new(neck_hw, head_bottom),
            Vec2::new(head_hw, head_bottom),
            Vec2::new(head_hw, h),
            Vec2::new(-head_hw, h),
            Vec2::new(-head_hw, head_bottom),
            Vec2::new(-neck_hw, head_bottom),
            Vec2::new(-neck_hw, base_h),
            Vec2::new(-hw, base_h),
        ];
        Self::from_points(&pts, true)
    }

    /// Returns the number of perimeter edge segments in this profile.
    #[inline]
    pub fn segment_count(&self) -> usize {
        if self.vertices.len() < 2 {
            0
        } else if self.closed {
            self.vertices.len()
        } else {
            self.vertices.len() - 1
        }
    }
}

/// Configuration for extruding a [`Profile2D`] along a curve or curve chain.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ExtrudeOptions {
    /// Longitudinal subdivisions per cubic curve segment (clamped to `>= 1`).
    pub segments: usize,
    /// Preferred initial up direction for seeding the parallel-transport frame.
    pub initial_up: Vec3,
    /// Texture coordinate tiling multiplier `(u_scale, v_scale)`.
    pub uv_scale: Vec2,
    /// When `true`, V coordinates scale with arc length; otherwise with normalized `t`.
    pub v_by_arc_length: bool,
    /// When `true`, generates triangle-fan caps at both ends of a closed profile.
    pub cap_ends: bool,
    /// Total twist angle in radians linearly distributed along the extrusion.
    pub twist_radians: f32,
    /// Cross-section scale `(x, y)` at the start of the extrusion.
    pub scale_start: Vec2,
    /// Cross-section scale `(x, y)` at the end of the extrusion.
    pub scale_end: Vec2,
}

impl Default for ExtrudeOptions {
    fn default() -> Self {
        Self {
            segments: 24,
            initial_up: Vec3::Y,
            uv_scale: Vec2::ONE,
            v_by_arc_length: true,
            cap_ends: false,
            twist_radians: 0.0,
            scale_start: Vec2::ONE,
            scale_end: Vec2::ONE,
        }
    }
}

/// Indexed triangle mesh output produced by spline extrusion.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SplineMeshData {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
}

impl SplineMeshData {
    /// Returns an empty mesh with no vertices or indices.
    #[inline]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Returns the number of vertices in this mesh.
    #[inline]
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Returns the number of triangles in this mesh.
    #[inline]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Returns `true` when the mesh contains no triangles.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Computes the axis-aligned bounding box `(min, max)` of all vertex positions.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = *self.positions.first()?;
        let mut min = first;
        let mut max = first;
        for &p in &self.positions[1..] {
            min = min.min(p);
            max = max.max(p);
        }
        Some((min, max))
    }

    /// Recomputes smooth area-weighted vertex normals from the triangle topology.
    pub fn recompute_normals(&mut self) {
        self.normals.clear();
        self.normals.resize(self.positions.len(), Vec3::ZERO);

        for tri in self.indices.as_chunks::<3>().0 {
            let i0 = tri[0] as usize;
            let i1 = tri[1] as usize;
            let i2 = tri[2] as usize;
            if i0 >= self.positions.len()
                || i1 >= self.positions.len()
                || i2 >= self.positions.len()
            {
                continue;
            }
            let e1 = self.positions[i1] - self.positions[i0];
            let e2 = self.positions[i2] - self.positions[i0];
            let face_normal = e1.cross(e2);
            self.normals[i0] += face_normal;
            self.normals[i1] += face_normal;
            self.normals[i2] += face_normal;
        }

        for n in &mut self.normals {
            *n = normalize_or_zero(*n);
        }
    }

    /// Checks basic mesh integrity: matching attribute lengths, finite coordinates,
    /// triangle index count divisible by 3, and all indices within bounds.
    pub fn validate(&self) -> bool {
        let vcount = self.positions.len();
        if self.normals.len() != vcount || self.uvs.len() != vcount {
            return false;
        }
        if !self.indices.len().is_multiple_of(3) {
            return false;
        }
        if self.indices.iter().any(|&idx| (idx as usize) >= vcount) {
            return false;
        }
        self.positions.iter().all(|p| p.is_finite())
            && self.normals.iter().all(|n| n.is_finite())
            && self.uvs.iter().all(|uv| uv.is_finite())
    }
}

/// Extrudes a 2D cross-section `profile` along a single 3D cubic Bézier `curve`.
pub fn extrude_profile(
    curve: &CubicCurve3D,
    profile: &Profile2D,
    options: &ExtrudeOptions,
) -> SplineMeshData {
    if (curve.p1 - curve.p0).length_squared() < 1e-10
        && (curve.p2 - curve.p0).length_squared() < 1e-10
        && (curve.p3 - curve.p0).length_squared() < 1e-10
    {
        return SplineMeshData::default();
    }
    let frames = compute_parallel_transport_frames(
        curve,
        options.segments,
        options.initial_up,
        options.twist_radians,
    );
    extrude_along_frames(&frames, profile, options)
}

/// Extrudes a 2D cross-section `profile` continuously along a chain of cubic curves.
pub fn extrude_chain(
    curves: &[CubicCurve3D],
    profile: &Profile2D,
    options: &ExtrudeOptions,
) -> SplineMeshData {
    if curves.is_empty() {
        return SplineMeshData::empty();
    }
    let frames = compute_chain_frames(
        curves,
        options.segments,
        options.initial_up,
        options.twist_radians,
    );
    extrude_along_frames(&frames, profile, options)
}

/// Extrudes a 2D cross-section `profile` along precomputed parallel-transport `frames`.
pub fn extrude_along_frames(
    frames: &[TransportFrame],
    profile: &Profile2D,
    options: &ExtrudeOptions,
) -> SplineMeshData {
    let pcount = profile.vertices.len();
    let fcount = frames.len();
    if fcount < 2 || pcount < 2 {
        return SplineMeshData::empty();
    }

    let total_dist = frames.last().map_or(0.0, |f| f.distance);
    if total_dist <= EPSILON {
        return SplineMeshData::empty();
    }

    // Closed profiles duplicate the seam vertex so U wraps cleanly from 0.0 to 1.0.
    let ring_stride = if profile.closed { pcount + 1 } else { pcount };
    let seg_count = profile.segment_count();

    let cap_verts = if options.cap_ends && profile.closed {
        (pcount + 1) * 2
    } else {
        0
    };
    let cap_indices = if options.cap_ends && profile.closed {
        pcount * 6
    } else {
        0
    };

    let mut positions = Vec::with_capacity(fcount * ring_stride + cap_verts);
    let mut normals = Vec::with_capacity(fcount * ring_stride + cap_verts);
    let mut uvs = Vec::with_capacity(fcount * ring_stride + cap_verts);
    let mut indices = Vec::with_capacity((fcount - 1) * seg_count * 6 + cap_indices);

    for frame in frames {
        let frac = if total_dist > EPSILON {
            frame.distance / total_dist
        } else {
            frame.t
        };
        let scale = options.scale_start.lerp(options.scale_end, frac);
        let v_coord = if options.v_by_arc_length {
            frame.distance * options.uv_scale.y
        } else {
            frame.t * options.uv_scale.y
        };

        for j in 0..ring_stride {
            let pv = &profile.vertices[j % pcount];
            let u_raw = if profile.closed && j == pcount {
                1.0
            } else {
                pv.u
            };
            positions.push(frame.transform_point(pv.position, scale));
            normals.push(frame.transform_normal(pv.normal, scale));
            uvs.push(Vec2::new(u_raw * options.uv_scale.x, v_coord));
        }
    }

    for i in 0..(fcount - 1) {
        let row_a = i * ring_stride;
        let row_b = (i + 1) * ring_stride;
        for j in 0..seg_count {
            let a = (row_a + j) as u32;
            let b = (row_a + j + 1) as u32;
            let c = (row_b + j) as u32;
            let d = (row_b + j + 1) as u32;
            // Winding produces (b - a) × (c - a) = dP × T = outward normal.
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }

    if options.cap_ends && profile.closed {
        append_cap(
            &frames[0],
            profile,
            options.scale_start,
            true,
            &mut positions,
            &mut normals,
            &mut uvs,
            &mut indices,
        );
        append_cap(
            &frames[fcount - 1],
            profile,
            options.scale_end,
            false,
            &mut positions,
            &mut normals,
            &mut uvs,
            &mut indices,
        );
    }

    SplineMeshData {
        positions,
        normals,
        uvs,
        indices,
    }
}

#[allow(clippy::too_many_arguments)]
fn append_cap(
    frame: &TransportFrame,
    profile: &Profile2D,
    scale: Vec2,
    is_start: bool,
    positions: &mut Vec<Vec3>,
    normals: &mut Vec<Vec3>,
    uvs: &mut Vec<Vec2>,
    indices: &mut Vec<u32>,
) {
    let pcount = profile.vertices.len();
    let cap_normal = if is_start {
        -frame.tangent
    } else {
        frame.tangent
    };

    let centroid = profile
        .vertices
        .iter()
        .fold(Vec2::ZERO, |acc, v| acc + v.position)
        / pcount as f32;

    let center_idx = positions.len() as u32;
    positions.push(frame.transform_point(centroid, scale));
    normals.push(cap_normal);
    uvs.push(Vec2::splat(0.5));

    let ring_start = positions.len() as u32;
    let max_radius = profile
        .vertices
        .iter()
        .map(|v| (v.position - centroid).length())
        .fold(EPSILON, f32::max);

    for pv in &profile.vertices {
        let local = (pv.position - centroid) / (2.0 * max_radius) + Vec2::splat(0.5);
        positions.push(frame.transform_point(pv.position, scale));
        normals.push(cap_normal);
        uvs.push(local);
    }

    for j in 0..pcount {
        let curr = ring_start + j as u32;
        let next = ring_start + ((j + 1) % pcount) as u32;
        if is_start {
            indices.extend_from_slice(&[center_idx, next, curr]);
        } else {
            indices.extend_from_slice(&[center_idx, curr, next]);
        }
    }
}

#[inline]
fn normalize_or_zero(v: Vec3) -> Vec3 {
    let len_sq = v.length_squared();
    if len_sq > EPSILON * EPSILON {
        v / len_sq.sqrt()
    } else {
        Vec3::ZERO
    }
}

#[inline]
fn normalize_vec2_or(v: Vec2, fallback: Vec2) -> Vec2 {
    let len_sq = v.length_squared();
    if len_sq > EPSILON * EPSILON {
        v / len_sq.sqrt()
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn assert_orthonormal_frames(frames: &[TransportFrame]) {
        for (i, f) in frames.iter().enumerate() {
            assert!(
                (f.tangent.length() - 1.0).abs() < 1e-4,
                "frame {i} tangent not unit: {}",
                f.tangent
            );
            assert!(
                (f.normal.length() - 1.0).abs() < 1e-4,
                "frame {i} normal not unit: {}",
                f.normal
            );
            assert!(
                (f.binormal.length() - 1.0).abs() < 1e-4,
                "frame {i} binormal not unit: {}",
                f.binormal
            );
            assert!(f.tangent.dot(f.normal).abs() < 1e-4, "frame {i} T·N != 0");
            assert!(f.tangent.dot(f.binormal).abs() < 1e-4, "frame {i} T·B != 0");
            assert!(f.normal.dot(f.binormal).abs() < 1e-4, "frame {i} N·B != 0");
            let handedness = f.normal.cross(f.binormal).dot(f.tangent);
            assert!(
                (handedness - 1.0).abs() < 1e-4,
                "frame {i} not right-handed: {handedness}"
            );
        }
    }

    #[test]
    fn straight_pipe_with_caps_counts_bounds_and_normals() {
        let curve = CubicCurve3D::line(Vec3::ZERO, Vec3::new(0.0, 0.0, 10.0));
        let profile = Profile2D::pipe(1.5, 8);
        let opts = ExtrudeOptions {
            segments: 4,
            cap_ends: true,
            ..Default::default()
        };

        let mesh = extrude_profile(&curve, &profile, &opts);
        assert!(mesh.validate());

        // 5 rings * (8 + 1 seam vertex) + 2 caps * (8 rim + 1 center)
        assert_eq!(mesh.vertex_count(), 5 * 9 + 18);
        // 4 spans * 8 quads * 2 tris + 2 caps * 8 tris
        assert_eq!(mesh.triangle_count(), 64 + 16);

        let (min, max) = mesh.bounds().expect("mesh should have bounds");
        assert!((min.x + 1.5).abs() < 1e-4);
        assert!((max.x - 1.5).abs() < 1e-4);
        assert!((min.y + 1.5).abs() < 1e-4);
        assert!((max.y - 1.5).abs() < 1e-4);
        assert!(min.z.abs() < 1e-4);
        assert!((max.z - 10.0).abs() < 1e-4);

        // Side-wall vertex normals should point radially outward (matching XY position).
        for i in 0..45 {
            let p = mesh.positions[i];
            let n = mesh.normals[i];
            let expected = Vec3::new(p.x, p.y, 0.0).normalize();
            assert!(n.dot(expected) > 0.999, "bad pipe normal at {i}: {n:?}");
        }

        // First triangle winding must yield outward normal matching vertex normals.
        let i0 = mesh.indices[0] as usize;
        let i1 = mesh.indices[1] as usize;
        let i2 = mesh.indices[2] as usize;
        let tri_n = (mesh.positions[i1] - mesh.positions[i0])
            .cross(mesh.positions[i2] - mesh.positions[i0])
            .normalize();
        assert!(tri_n.dot(mesh.normals[i0]) > 0.9);
    }

    #[test]
    fn road_profile_extrusion_arc_length_uvs() {
        let curve = CubicCurve3D::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(5.0, 1.0, 10.0),
            Vec3::new(10.0, 2.0, 10.0),
        );
        let profile = Profile2D::road(4.0, 0.4, 0.15);
        let opts = ExtrudeOptions {
            segments: 16,
            uv_scale: Vec2::new(2.0, 0.5),
            v_by_arc_length: true,
            ..Default::default()
        };

        let mesh = extrude_profile(&curve, &profile, &opts);
        assert!(mesh.validate());
        assert!(!mesh.is_empty());

        let ring_stride = profile.vertices.len() + 1;
        let mut prev_v = -1.0_f32;
        for ring in 0..=opts.segments {
            let v = mesh.uvs[ring * ring_stride].y;
            assert!(v > prev_v, "V coordinate must strictly increase");
            prev_v = v;
        }
        let approx = curve.approx_length(64);
        assert!((prev_v - approx * opts.uv_scale.y).abs() < 0.25);
    }

    #[test]
    fn ribbon_faces_up_on_straight_curve() {
        let curve = CubicCurve3D::line(Vec3::ZERO, Vec3::new(0.0, 0.0, 6.0));
        let profile = Profile2D::ribbon(2.0);
        let mesh = extrude_profile(&curve, &profile, &ExtrudeOptions::default());

        assert!(mesh.validate());
        for &n in &mesh.normals {
            assert!(n.dot(Vec3::Y) > 0.999, "expected +Y normal, got {n:?}");
        }
        let i0 = mesh.indices[0] as usize;
        let i1 = mesh.indices[1] as usize;
        let i2 = mesh.indices[2] as usize;
        let tri_n = (mesh.positions[i1] - mesh.positions[i0])
            .cross(mesh.positions[i2] - mesh.positions[i0])
            .normalize();
        assert!(tri_n.dot(Vec3::Y) > 0.999);
    }

    #[test]
    fn parallel_transport_frames_stay_stable_through_vertical_bend() {
        let curve = CubicCurve3D::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 8.0),
            Vec3::new(0.0, 10.0, 8.0),
            Vec3::new(0.0, 10.0, 0.0),
        );
        let frames = compute_parallel_transport_frames(&curve, 32, Vec3::Y, 0.0);
        assert_eq!(frames.len(), 33);
        assert_orthonormal_frames(&frames);

        // Adjacent normals must vary smoothly without sudden 180-degree flips.
        for pair in frames.windows(2) {
            assert!(
                pair[0].normal.dot(pair[1].normal) > 0.85,
                "frame normal flipped unexpectedly"
            );
        }
    }

    #[test]
    fn rail_chain_extrusion_is_continuous() {
        let c1 = CubicCurve3D::from_catmull_rom(
            Vec3::new(-5.0, 0.0, -5.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(5.0, 0.0, 20.0),
        );
        let c2 = CubicCurve3D::from_catmull_rom(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(5.0, 0.0, 20.0),
            Vec3::new(15.0, 0.0, 25.0),
        );
        let profile = Profile2D::rail(0.3, 0.4);
        let opts = ExtrudeOptions {
            segments: 8,
            cap_ends: true,
            ..Default::default()
        };

        let frames = compute_chain_frames(&[c1, c2], opts.segments, opts.initial_up, 0.0);
        assert_eq!(frames.len(), 2 * 8 + 1);
        assert_orthonormal_frames(&frames);

        let mesh = extrude_chain(&[c1, c2], &profile, &opts);
        assert!(mesh.validate());
        assert_eq!(
            mesh.triangle_count(),
            16 * profile.segment_count() * 2 + profile.vertices.len() * 2
        );
    }

    #[test]
    fn taper_and_twist_transform_end_ring() {
        let curve = CubicCurve3D::line(Vec3::ZERO, Vec3::new(0.0, 0.0, 10.0));
        let profile = Profile2D::ribbon(2.0);
        let opts = ExtrudeOptions {
            segments: 10,
            scale_start: Vec2::ONE,
            scale_end: Vec2::splat(2.0),
            twist_radians: FRAC_PI_2,
            ..Default::default()
        };

        let mesh = extrude_profile(&curve, &profile, &opts);
        assert!(mesh.validate());

        // Last ring should be rotated 90 degrees around +Z and scaled to width 4.0.
        let last_start = mesh.vertex_count() - 2;
        let width = mesh.positions[last_start].distance(mesh.positions[last_start + 1]);
        assert!(
            (width - 4.0).abs() < 1e-3,
            "expected tapered width 4.0, got {width}"
        );
        assert!(
            mesh.normals[last_start].dot(Vec3::Y).abs() < 0.05,
            "expected twisted normal perpendicular to +Y, got {:?}",
            mesh.normals[last_start]
        );
    }

    #[test]
    fn degenerate_inputs_return_empty_mesh() {
        let curve = CubicCurve3D::line(Vec3::ZERO, Vec3::new(0.0, 0.0, 5.0));
        let zero_curve = CubicCurve3D::line(Vec3::ONE, Vec3::ONE);
        let empty_profile = Profile2D::from_points(&[], false);
        let single_point = Profile2D::from_points(&[Vec2::ZERO], true);
        let pipe = Profile2D::pipe(1.0, 8);
        let opts = ExtrudeOptions::default();

        assert!(extrude_profile(&curve, &empty_profile, &opts).is_empty());
        assert!(extrude_profile(&curve, &single_point, &opts).is_empty());
        assert!(extrude_profile(&zero_curve, &pipe, &opts).is_empty());
        assert!(extrude_chain(&[], &pipe, &opts).is_empty());
    }

    #[test]
    fn serde_round_trip() {
        let curve = CubicCurve3D::line(Vec3::ZERO, Vec3::new(2.0, 1.0, 5.0));
        let profile = Profile2D::pipe(0.5, 6);
        let opts = ExtrudeOptions::default();
        let mesh = extrude_profile(&curve, &profile, &opts);

        let json = serde_json::to_string(&mesh).expect("serialize mesh");
        let decoded: SplineMeshData = serde_json::from_str(&json).expect("deserialize mesh");
        assert_eq!(mesh, decoded);
    }
}
